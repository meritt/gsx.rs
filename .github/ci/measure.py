import hashlib
import json
import os
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from statistics import median


def p95(values):
    return sorted(values)[(95 * len(values) + 99) // 100 - 1]


TIMINGS = (("median", median, 0.05), ("p95", p95, 0.15))
NATIVE_HEAP = ("peakLiveBytes", "allocationCalls", "liveAfterBytes")


def number(value, sign=""):
    return format(value, f"{sign},.1f").removesuffix(".0")


def read(file):
    return json.loads(file.read_bytes())


def series(samples):
    return [call for sample in samples for call in sample["samplesNs"]]


def table(lines, name):
    lines.extend([
        f"### {name}", "",
        "| Metric | Baseline | Candidate | Absolute change | Relative change |",
        "| --- | ---: | ---: | ---: | ---: |",
    ])


def paired(metric, values, lines):
    if len(values) == 4:
        base, candidate = [values[0], values[3]], [values[1], values[2]]
    else:
        base, candidate = [values[0]], [values[1]]
    changes = [after - before for before, after in zip(base, candidate, strict=True)]
    percentages = [
        f"{change / abs(before) * 100:+.1f}%" if before else ("0%" if not change else "n/a")
        for before, change in zip(base, changes, strict=True)
    ]
    before = ", ".join(map(number, base))
    after = ", ".join(map(number, candidate))
    delta = ", ".join(number(change, "+") for change in changes)
    lines.append(f"| {metric} | {before} | {after} | {delta} | {', '.join(percentages)} |")
    return base, candidate


def control(metric, values, limit, lines, warnings):
    base, candidate = paired(metric, values, lines)
    if min(candidate) > max(base) * (1 + limit):
        warnings.append(f"{metric} exceeds both baseline observations by more than {limit:.0%}")


def report_timings(metric, samples, lines, warnings=None):
    for label, estimate, limit in TIMINGS:
        name = f"{metric} {label} ns"
        values = [estimate(sample) for sample in samples]
        if warnings is None:
            paired(name, values, lines)
        else:
            control(name, values, limit, lines, warnings)


def indexed(reports, key, label):
    rows = [{key(row): row for row in report["rows"]} for report in reports]
    if any(len(row) != len(report["rows"]) for row, report in zip(rows, reports, strict=True)):
        raise ValueError(f"{label} contains a duplicate workload")
    if any(row.keys() != rows[0].keys() for row in rows):
        raise ValueError(f"{label} reports differ in their workloads")
    return rows


def native(reports, lines, warnings=None):
    rows = indexed([{"rows": report["results"]} for report in reports],
                   lambda row: (row["workload"], row["operation"]), "native")
    for key in rows[0]:
        label = "/".join(key)
        samples = [series(row[key]["series"]) for row in rows]
        report_timings(label, samples, lines, warnings if key[0] == "typical" else None)
        for metric in NATIVE_HEAP:
            paired(f"{label} {metric}", [row[key][metric] for row in rows], lines)

    if warnings is None:
        for label, estimate, _ in TIMINGS:
            values = [
                estimate(series(row["publication", "project-all"]["series"])) /
                estimate(series(row["publication", "project-x"]["series"]))
                for row in rows
            ]
            paired(f"Publication all / single-target {label} ratio", values, lines)
        memory = [report["coldRetention"] for report in reports]
        for phase in ("large", "small"):
            for metric in ("allocationCalls", "peakLiveAboveStartBytes"):
                paired(f"Native retention {phase} {metric}", [item[phase][metric] for item in memory], lines)
        for phase in ("afterLargeDrop", "afterSmallDrops"):
            for metric in ("requestedLiveDeltaBytes", "rssBytes"):
                growth = [item[phase][metric] - item["before"][metric] for item in memory]
                paired(f"Native retention {phase} {metric} growth", growth, lines)
        return True

    reference = [median(series(row["definition-references", "wire-serialize"]["series"])) for row in rows]
    noise = abs(reference[0] - reference[3])
    speed = all(before - after > max(noise, before * 0.05) for before, after in
                ((reference[0], reference[1]), (reference[3], reference[2])))
    fit = [row["url-4000", "project-fit"]["peakLiveBytes"] for row in rows]
    memory = fit[1] < fit[0] and fit[2] < fit[3]
    return speed and memory


def binding_rows(reports, lines, warnings=None):
    rows = indexed(reports, lambda row: row["id"], "binding")
    for key in rows[0]:
        entries = [row[key] for row in rows]
        for metric in ("input", "output", "inputBytes", "inputUnits", "inputSha256", "outputBytes", "outputSha256"):
            if any(entry.get(metric) != entries[0].get(metric) for entry in entries):
                raise ValueError(f"{key} differs in {metric}")
        for mode in ("inputConversion", "raw", "typed", "decode"):
            if mode in entries[0]:
                controls = warnings if key.startswith("typical") and mode in ("raw", "typed") else None
                report_timings(f"{key} {mode}", [series(entry[mode]) for entry in entries], lines, controls)
    contracts = [report["contract"] for report in reports]
    if any(contract != contracts[0] for contract in contracts):
        raise ValueError(f"binding selection semantics or error order differs: {contracts}")
    selections = [report["selection"] for report in reports]
    if any(item.keys() != selections[0].keys() for item in selections):
        raise ValueError("binding reports differ in their selection workloads")
    for key in selections[0]:
        records = [selection[key] for selection in selections]
        for record in records[1:]:
            if any(record.get(metric) != records[0].get(metric)
                   for metric in ("output", "outputSha256", "outputBytes", "yielded")):
                raise ValueError(f"binding selection outcome differs: {key}")
        report_timings(key, [series(record["samples"]) for record in records], lines)


def memory_growth(name, samples, phases, metrics, lines):
    for phase in phases:
        if samples[0].get(phase) is None:
            continue
        for metric in metrics:
            if metric in samples[0][phase]:
                growth = [sample[phase][metric] - sample["before"][metric] for sample in samples]
                paired(f"{name} {phase} {metric} growth", growth, lines)


def wasm(reports, lines, warnings=None):
    binding_rows(reports, lines, warnings)
    if warnings is not None:
        for metric in ("importNs", "loadNs", "firstParseNs", "childElapsedNs"):
            samples = [[sample[metric] for sample in report["cold"]] for report in reports]
            report_timings(f"Wasm cold {metric.removesuffix('Ns')}", samples, lines, warnings)
    for name in reports[0]["memory"]:
        samples = [report["memory"][name] for report in reports]
        memory_growth(name, samples, ("afterLarge", "afterLargeDrop", "afterSmall", "afterGC"),
                      ("linearBytes", "rssBytes", "maxRssBytes", "v8HeapBytes", "externalBytes"), lines)
        memory_growth(name, samples, ("afterLarge", "afterSmall"),
                      ("encodeIntoBytes", "decoderBytes", "maxInputViewBytes", "glueArrayBytes"), lines)


@dataclass(frozen=True)
class MemoryCase:
    product: str
    mode: str
    phases: tuple
    metrics: tuple
    trace: bool = False
    copies: tuple = ()
    facade: tuple = ()

    @property
    def filename(self):
        suffix = "-traced" if self.trace else ""
        return f"{self.product}-{self.mode}{suffix}.json"


def macos_memory_cases():
    rss = ("rssBytes", "maxRssBytes")
    malloc = ("mallocInUseBytes", "mallocInUseBlocks", "mallocArenaBytes")
    traced = ("pythonTracedBytes", "pythonTracedPeakBytes")
    copies = ("encodedTextBytes", "outputCopiedBytes")
    phases = ("afterLarge", "afterLargeDrop", "afterSmallDrops")
    allocation = ("allocationCalls", "requestedBytes")
    facade = ("factsLiveBytes", "factsPeakBytes", "cItemArrayBytes")
    for mode in ("retention-raw", "retention-typed"):
        yield MemoryCase("swift", mode, phases, rss + malloc)
        yield MemoryCase("python", mode, (*phases, "afterGC"), rss)
        yield MemoryCase("python", mode, (*phases, "afterGC"), traced, True, copies)
    for count in (1024, 1025):
        yield MemoryCase("swift", f"items-{count}-array", ("afterDrop",), ("rssBytes", "mallocInUseBytes"), facade=allocation)
        for form in ("list", "iterable"):
            mode = f"items-{count}-{form}"
            yield MemoryCase("python", mode, phases[:2], rss)
            yield MemoryCase("python", mode, phases[:2], traced, True, copies, facade)


def identity(raw):
    return {"bytes": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}


def macos_wire_run(consumer, report_dir, inputs):
    rows = []
    input_file = consumer / "wire-input"
    output_file = consumer / "wire-output"
    for row in inputs["rows"]:
        markdown = row["markdown"].encode("utf-8")
        input_file.write_bytes(markdown)
        facts = row.get("facts", {})
        if row["media"] or row.get("target", "x-plain") != "x-plain" or facts.keys() - {"maxCharacters", "overflow"}:
            raise ValueError(f"unsupported Rust wire fixture {row['id']}")
        samples = subprocess.check_output([
            consumer / "wire-bench", row["operation"], input_file, str(facts.get("maxCharacters", "")),
            facts.get("overflow", "truncate"), "heavy" if row["id"].startswith("references") else "standard", output_file,
        ])
        rows.append({"id": row["id"], "input": identity(markdown), "output": identity(output_file.read_bytes()),
                     "raw": json.loads(samples)})
    (report_dir / "wire-profile.json").write_text(json.dumps({"rows": rows}), encoding="utf-8")


def macos_drivers(stage, consumer, report_dir, products):
    inputs = stage / "inputs.json"
    drivers = {
        "swift": [consumer / "swift-bench", inputs],
        "python": [consumer / "venv/bin/python", "-I", "packages/python/test/bench.py", inputs],
    }
    for product in products:
        with (report_dir / f"{product}-profile.json").open("wb") as stream:
            subprocess.run(drivers[product], stdout=stream, check=True)
    for case in macos_memory_cases():
        if case.product not in products:
            continue
        args = [*drivers[case.product], case.mode]
        if case.trace:
            args.append("--trace")
        env = None
        if case.product == "swift" and case.facade:
            env = {**os.environ, "DYLD_INSERT_LIBRARIES": str(stage / "swift-allocations.dylib")}
        with (report_dir / case.filename).open("wb") as stream:
            subprocess.run(args, env=env, stdout=stream, check=True)


def macos_side(stage, report_dir, side):
    consumer = stage / side
    macos_wire_run(consumer, report_dir, read(stage / "inputs.json"))
    macos_drivers(stage, consumer, report_dir, ("swift", "python"))


def require_metrics(record, metrics, label):
    for metric in metrics:
        if type(record.get(metric)) is not int:
            raise ValueError(f"missing integer metric {label}.{metric}")


def read_memory(path, case):
    if not path.is_file():
        raise ValueError(f"missing macOS measurement {path.parent.name}/{case.filename}")
    result = read(path)
    label = f"{path.parent.name}/{case.filename}"
    for phase in ("before", *case.phases):
        if phase not in result:
            raise ValueError(f"missing macOS measurement phase {label}.{phase}")
        require_metrics(result[phase], case.metrics + case.copies, f"{label}.{phase}")
    if case.facade:
        require_metrics(result.get("facade", {}), case.facade, f"{label}.facade")
    return result


def binding_smoke(product, directory):
    with Path("testdata/bench/typical.jsonl").open(encoding="utf-8") as stream:
        row = {"markdown": json.loads(next(stream))["markdown"], "media": []}
    rows = [{**row, "id": operation, "operation": operation} for operation in ("parse", "serialize", "project")]
    rows[-1].update(target="x-plain", facts={})
    selection = {"markdown": '::media{id="m0000"}', "target": "x-plain", "media": [{"id": "m0000"}], "alt": "Caption é 🙂"}
    inputs = {"rows": rows, "retention": [rows[-1], rows[-1]], "selection": selection}
    (directory / "inputs.json").write_text(json.dumps(inputs), encoding="utf-8")
    macos_drivers(directory, directory, directory, (product,))
    profile = read(directory / f"{product}-profile.json")
    if [row["id"] for row in profile["rows"]] != [row["id"] for row in rows]:
        raise ValueError(f"{product} benchmark profile rows differ from the smoke input")
    for case in macos_memory_cases():
        if case.product == product:
            read_memory(directory / case.filename, case)
    print(f"{product} benchmark profile and memory modes passed")


def macos_wire_summary(paths, profiles, lines):
    table(lines, "macOS Rust wire and installed facades")
    wire = indexed([read(path / "wire-profile.json") for path in paths], lambda row: row["id"], "Rust wire")
    for runtime, reports in profiles.items():
        facade = indexed(reports, lambda row: row["id"], runtime)
        for reference, binding in zip(wire, facade, strict=True):
            if not reference or reference.keys() != binding.keys():
                raise ValueError(f"Rust wire and {runtime} workloads differ")
            for name, row in reference.items():
                if any(row[key] != binding[name][key] for key in ("input", "output")):
                    raise ValueError(f"Rust wire and {runtime} input or output bytes differ for {name}")
        for name in wire[0]:
            for label, estimate, _ in TIMINGS:
                overhead = [estimate(series(binding[name]["raw"])) - estimate(series(reference[name]["raw"]))
                            for reference, binding in zip(wire, facade, strict=True)]
                paired(f"{name} {runtime} raw minus Rust wire {label} ns", overhead, lines)
    for name in wire[0]:
        report_timings(f"{name} Rust wire", [series(rows[name]["raw"]) for rows in wire], lines)
    lines.append("")


def macos(directory, sources, lines):
    paths = [directory / side for side in ("base", "candidate")]
    cases = [(case, [read_memory(path / case.filename, case) for path in paths]) for case in macos_memory_cases()]
    profiles = {}
    for product in ("swift", "python"):
        table(lines, f"{product.title()} installed pair")
        for path, source in zip(paths, sources, strict=True):
            if read(path / f"{product}.json")["sourceCommit"] != source:
                raise ValueError(f"{product} measurement source differs from its input")
        profiles[product] = [read(path / f"{product}-profile.json") for path in paths]
        binding_rows(profiles[product], lines)
        for case, samples in cases:
            if case.product != product:
                continue
            name = case.filename.removeprefix(f"{product}-").removesuffix(".json")
            memory_growth(name, samples, case.phases, case.metrics, lines)
            if case.copies:
                copy_phases = ("afterLarge", "afterSmallDrops") if not case.facade else ("afterLarge",)
                memory_growth(name, samples, copy_phases, case.copies, lines)
            for metric in case.facade:
                paired(f"{name} {metric}", [sample["facade"][metric] for sample in samples], lines)
        lines.append("")
    macos_wire_summary(paths, profiles, lines)

def verify(reports, kind, sources):
    identities = [report.get("artifact", report)["sourceCommit"] for report in reports]
    if identities != sources:
        raise ValueError(f"{kind} measurement source identities differ from the input revisions")
    if kind == "wasm":
        drivers = [report["driver"] for report in reports]
        if any(driver != drivers[0] for driver in drivers) or drivers[0]["checkoutCommit"] != sources[1]:
            raise ValueError("Wasm measurement driver or fixtures differ")
        artifacts = {}
        for report in reports:
            artifact = report["artifact"]
            recorded = artifacts.setdefault(artifact["sourceCommit"], artifact)
            if recorded != artifact:
                raise ValueError("Wasm measurement artifacts differ between repetitions")


def main():
    if sys.argv[1] == "binding-smoke":
        _, _, product, directory = sys.argv
        binding_smoke(product, Path(directory))
        return
    kind, directory, base, candidate = sys.argv[1:]
    if kind == "macos-side":
        macos_side(Path(directory), Path(base), candidate)
        return
    directory = Path(directory)
    lines = []
    warnings = []
    passes = True
    if kind == "macos":
        macos(directory, (base, candidate), lines)
    else:
        runs = ("1-base", "2-candidate", "3-candidate", "4-base")
        reports = [read(directory / f"{run}.json") for run in runs]
        extra = [read(directory / f"extra-{side}.json") for side in ("base", "candidate")]
        verify(reports, kind, [base, candidate, candidate, base])
        verify(extra, kind, [base, candidate])
        table(lines, f"{kind.title()} ABBA measurements")
        if kind == "native":
            passes = native(reports, lines, warnings)
            cold = [[json.loads(line)["firstParseNs"] for line in
                     (directory / f"{run}.cold.jsonl").read_text().splitlines()] for run in runs]
            report_timings("Native cold first parse", cold, lines, warnings)
            lines.append("")
            table(lines, "Native supplemental pair")
            native(extra, lines)
        else:
            for key in ("artifact", "driver", "environment"):
                if [report[key] for report in extra] != [report[key] for report in reports[:2]]:
                    raise ValueError(f"Wasm ABBA and supplemental {key} differ")
            wasm(reports, lines, warnings)
            lines.append("")
            table(lines, "Wasm supplemental pair")
            wasm(extra, lines)
    if not passes:
        warnings.append("Native reference serialization speed or URL fit heap gain did not repeat on both pairs")
    summary = "\n".join(lines + ["", *(f"- Review {warning}." for warning in warnings), ""])
    (directory / "summary.md").write_text(summary, encoding="utf-8")
    if path := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(path, "a", encoding="utf-8") as stream:
            stream.write(summary)
    print(summary)
    for warning in warnings:
        print(f"::warning title=Measurements::{warning}")
    if not passes:
        sys.exit(warnings[-1])


if __name__ == "__main__":
    main()
