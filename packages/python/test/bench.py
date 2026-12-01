import ctypes
import gc
import hashlib
import json
import os
import resource
import sys
import tracemalloc
from pathlib import Path
from time import perf_counter_ns

import gsx


def call(row, typed):
    method = getattr(gsx, row["operation"] + ("" if typed else "_json"))
    if row["operation"] == "project":
        given = row["facts"]
        facts = gsx.Facts(max_characters=given.get("maxCharacters"), overflow=given.get("overflow"))
        return lambda: method(row["markdown"], row["target"], facts, ())
    return lambda: method(row["markdown"], ())


def sample(run, heavy=False):
    start = perf_counter_ns()
    warmup = 0
    while perf_counter_ns() - start < (500 if heavy else 200) * 10**6:
        run()
        warmup += 1
    warmup_ns = perf_counter_ns() - start
    samples = []
    for _ in range(50 if heavy else 128):
        start = perf_counter_ns()
        run()
        samples.append(perf_counter_ns() - start)
    return [{"warmupCalls": warmup, "warmupNs": warmup_ns, "samplesNs": samples}]


def identity(text):
    raw = text.encode()
    return {"bytes": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}


def selection_call(selection, count, form, observe=None):
    items = [gsx.MediaFact(id=f"m{index:04}", format="image", alt=selection["alt"]) for index in range(count)]
    media = tuple(gsx.Media(**item) for item in selection["media"])

    def values():
        for item in items:
            if observe is not None:
                observe.append(item.id)
            yield item

    def run():
        facts = gsx.Facts(items=values() if form == "iterable" else items)
        try:
            output = gsx.project_json(selection["markdown"], selection["target"], facts, media)
        except gsx.InternalError as error:
            assert count == 1025 and str(error) == f"items has {count} entries, over 1024", str(error)
            return str(error)
        assert count == 1024, "expected item-count refusal"
        return output

    return run


def contract(selection):
    markdown, target = selection["markdown"], selection["target"]
    media = tuple(gsx.Media(**item) for item in selection["media"])
    checks = {
        label: identity(gsx.project_json(markdown, target, gsx.Facts(items=items), media))
        for label, items in (("absent", None), ("empty", []), ("emptyIterable", iter(())))
    }
    items = [gsx.MediaFact(id="m0000", format="image")] * 1024
    for key, last in (("badId", gsx.MediaFact(id="bad id", format="image")),
                      ("badFormat", gsx.MediaFact(id="m0000", format="bad"))):
        for name in (target, "unknown"):
            try:
                gsx.project_json(markdown, name, gsx.Facts(items=[*items, last]), media)
            except (gsx.InternalError, ValueError) as error:
                checks[f"{key}:{name}"] = str(error)
            else:
                raise AssertionError(f"expected refusal for {key}:{name}")
    return checks


def profile(inputs):
    rows = []
    for row in inputs["rows"]:
        raw = call(row, False)
        output = raw()
        heavy = row["id"].startswith("references")
        rows.append({
            "id": row["id"], "input": identity(row["markdown"]), "output": identity(output),
            "inputConversion": sample(lambda: gsx._text(row["markdown"])),
            "raw": sample(raw, heavy), "typed": sample(call(row, True), heavy),
            "decode": sample(lambda: json.loads(output), heavy),
        })
    selection = {}
    for count in (1024, 1025):
        for form in ("list", "iterable"):
            observed = [] if form == "iterable" else None
            output = selection_call(inputs["selection"], count, form, observed)()
            if observed is not None:
                assert len(observed) == count
            selection[f"items-{count}-{form}"] = {
                "samples": sample(selection_call(inputs["selection"], count, form)),
                "output": identity(output), "yielded": len(observed) if observed is not None else None,
            }
    return {"rows": rows, "selection": selection, "contract": contract(inputs["selection"])}


def resident_reader():
    assert sys.platform == "darwin"
    class RusageInfo(ctypes.Structure):
        _fields_ = [("uuid", ctypes.c_uint8 * 16), *((name, ctypes.c_uint64) for name in (
            "user_time", "system_time", "pkg_idle_wkups", "interrupt_wkups", "pageins", "wired_size",
            "resident_size", "phys_footprint", "proc_start_abstime", "proc_exit_abstime",
        ))]

    usage = RusageInfo()
    read = ctypes.CDLL(None).proc_pid_rusage
    read.argtypes = (ctypes.c_int, ctypes.c_int, ctypes.c_void_p)
    read.restype = ctypes.c_int
    pid = os.getpid()
    pointer = ctypes.byref(usage)

    def resident():
        if read(pid, 0, pointer) != 0:
            raise OSError("proc_pid_rusage failed")
        return usage.resident_size

    return resident


def memory(inputs, mode, traced):
    counters = {"encodedTextBytes": 0, "outputCopiedBytes": 0}
    facade = {}
    if traced:
        encode, copy = gsx._text, ctypes.string_at

        def encoded_text(text):
            value = encode(text)
            counters["encodedTextBytes"] += len(value)
            return value

        def copy_bytes(pointer, length=-1):
            value = copy(pointer, length)
            counters["outputCopiedBytes"] += len(value)
            return value

        gsx._text = encoded_text
        ctypes.string_at = copy_bytes

    retention = mode.startswith("retention")
    if retention:
        calls = [call(row, mode.endswith("typed")) for row in inputs["retention"]]
    else:
        _, count, form = mode.split("-")
        calls = [selection_call(inputs["selection"], int(count), form)]
        if traced:
            original = gsx._facts

            def inspect_facts(facts):
                baseline, _ = tracemalloc.get_traced_memory()
                tracemalloc.reset_peak()
                native = original(facts)
                current, peak = tracemalloc.get_traced_memory()
                facade.update({
                    "factsLiveBytes": current - baseline, "factsPeakBytes": peak - baseline,
                    "cItemArrayBytes": ctypes.sizeof(gsx._MediaFact) * native.items_len if native.items else 0,
                })
                return native

            gsx._facts = inspect_facts

    resident = resident_reader()

    def checkpoint():
        stats = {"rssBytes": resident(), "maxRssBytes": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss}
        if traced:
            current, peak = tracemalloc.get_traced_memory()
            stats.update(pythonTracedBytes=current, pythonTracedPeakBytes=peak, **counters)
        return stats

    gc.collect()
    if traced:
        tracemalloc.start(1)
    before = checkpoint()
    result = calls[0]()
    after_large = checkpoint()
    del result
    after_large_drop = checkpoint()
    if retention:
        for _ in range(64):
            calls[1]()
    after_small_drops = checkpoint()
    gc.collect()
    return {
        "before": before, "afterLarge": after_large, "afterLargeDrop": after_large_drop,
        "afterSmallDrops": after_small_drops, "afterGC": checkpoint(), "facade": facade,
    }


inputs = json.loads(Path(sys.argv[1]).read_bytes())
report = profile(inputs) if len(sys.argv) == 2 else memory(inputs, sys.argv[2], "--trace" in sys.argv)
print(json.dumps(report, separators=(",", ":")))
