import json
import os
import re
import sys
from dataclasses import MISSING, fields, is_dataclass
from types import SimpleNamespace
from typing import get_args

import gsx


FACTS = {
    "media": "media",
    "mediaCount": "media_count",
    "placement": "placement",
    "title": "title",
    "targetUrl": "target_url",
    "maxCharacters": "max_characters",
    "charactersReservedPerUrl": "characters_reserved_per_url",
    "captionLimit": "caption_limit",
    "descriptionLimit": "description_limit",
    "hashtagLimit": "hashtag_limit",
    "spoilerText": "spoiler_text",
    "overflow": "overflow",
    "entitiesAllowed": "entities_allowed",
}


def media_rule(case):
    if "mediaRule" in case:
        rule = {
            "mediaIdMaxBytes": gsx.MEDIA_ID_MAX_BYTES,
            "mediaGroupMin": gsx.MEDIA_GROUP_MIN,
            "mediaGroupMax": gsx.MEDIA_GROUP_MAX,
            "mediaIdPattern": gsx.MEDIA_ID_PATTERN,
        }
        return json.dumps(rule, separators=(",", ":"))
    valid = gsx.is_media_id(case["mediaId"])
    if (re.fullmatch(gsx.MEDIA_ID_PATTERN, case["mediaId"]) is not None) != valid:
        raise AssertionError("MEDIA_ID_PATTERN and is_media_id differ for " + repr(case["mediaId"]))
    return json.dumps(valid)


def listing():
    def rule(rule):
        conditions = [{"when": c.when, "class": c.class_, "reason": c.reason} for c in rule.conditions]
        return {"feature": rule.feature, "class": rule.class_, "reason": rule.reason, "conditions": conditions}

    def target(target):
        media = target.media
        return {
            "name": target.name,
            "form": target.form,
            "offsets": target.offsets,
            "digest": target.digest,
            "manifest": target.manifest,
            "codes": target.codes,
            "threads": target.threads,
            "facts": target.facts,
            "fields": [vars(spec) for spec in target.fields],
            "limits": [vars(limit) for limit in target.limits],
            "features": [rule(item) for item in target.features],
            "media": {
                "formats": media.formats,
                "alt": media.alt,
                "spoiler": vars(media.spoiler),
                "inline": media.inline,
                "groups": [vars(group) for group in media.groups],
            },
        }

    return json.dumps({"targets": [target(item) for item in gsx.targets()]}, separators=(",", ":"), ensure_ascii=False)


WIRE_KEYS = {
    "class_": "class",
    "gap_before": "gapBefore",
    "media_id": "mediaId",
    "media_ids": "mediaIds",
    "code_point": "codePoint",
}
OMITTED = {"provenance": "authored", "children": (), "separator": False}


def check_decoded(value, wire, path, key=None):
    if isinstance(wire, dict):
        if not is_dataclass(value):
            raise AssertionError(f"{path} expected a record, got {value!r}")
        if isinstance(value, gsx.Node) and wire["type"] == "datetime" and "format" not in wire:
            raise AssertionError(f"{path}.format missing on datetime")
        remaining = wire.copy()
        for field in fields(value):
            member = WIRE_KEYS.get(field.name, field.name)
            actual = getattr(value, field.name)
            if member in remaining:
                check_decoded(actual, remaining.pop(member), f"{path}.{member}", member)
            elif field.default is MISSING:
                raise AssertionError(f"{path}.{member} missing on wire")
            else:
                expected = OMITTED.get(member)
                if type(actual) is not type(expected) or actual != expected:
                    raise AssertionError(f"{path}.{member} absent on wire, decoded as {actual!r}")
        if remaining:
            raise AssertionError(f"{path} lost {remaining!r}")
    elif isinstance(wire, list):
        if key == "range":
            if not isinstance(value, gsx.Range):
                raise AssertionError(f"{path} expected a gsx.Range, got {value!r}")
            value = (value.start, value.end)
        elif not isinstance(value, tuple):
            raise AssertionError(f"{path} expected a tuple, got {value!r}")
        item_key = "range" if key == "links" else None
        for index, (item, raw) in enumerate(zip(value, wire, strict=True)):
            check_decoded(item, raw, f"{path}[{index}]", item_key)
    elif type(value) is not type(wire) or value != wire:
        raise AssertionError(f"{path} decoded as {value!r}, expected {wire!r}")


def check_error(error, wire):
    if "error" not in wire:
        raise error
    for key in ("code", "range", "details"):
        check_decoded(getattr(error, key), wire["error"][key], f"error.{key}", key)


def main(out, files):
    expected = set(json.loads(os.environ["GSX_REPLAY_WHEN"]))
    actual = set(get_args(gsx.When))
    if actual != expected:
        raise AssertionError(f"When differs from schema: missing {expected - actual}, extra {actual - expected}")
    future = gsx.Condition("future_condition", "omitted", "editor_local")
    assert future.when == "future_condition" and future.reason == "editor_local"
    names = [target.name for target in gsx.targets()]
    if "x-plain" not in names:
        raise AssertionError("targets() lists " + repr(names))
    if gsx.targets() is not gsx.targets():
        raise AssertionError("targets() is not cached")
    hash(gsx.targets())
    if gsx.is_media_id("a" + chr(0xD800)) or gsx.is_media_id(chr(0xD83D) + chr(0xDE00)) or gsx.is_media_id("a" * 100000):
        raise AssertionError("is_media_id accepts invalid ids")
    for bad in (
        lambda: gsx.is_media_id(b"a"),
        lambda: gsx.project_json("a", 123),
        lambda: gsx.project_json("a", "x-plain", gsx.Facts(entities_allowed=1)),
        lambda: gsx.project_json("a", "x-plain", gsx.Facts(title=123)),
        lambda: gsx.Facts(None, 0),
    ):
        try:
            bad()
            raise AssertionError("accepted invalid type")
        except TypeError:
            pass
    try:
        items = (gsx.MediaFact('x"/><img src="media:evil', "image"),)
        gsx.project_json("", "telegram-html-rich", gsx.Facts(items=items))
        raise AssertionError("project_json accepts an item ID outside the media ID rule")
    except gsx.InternalError as error:
        if str(error) != "item 0 id is not a media ID":
            raise
    item = gsx.MediaFact("a", "image")
    target = next(target for target in gsx.targets() if target.name == "x-plain")
    rule = next(rule for rule in target.features if rule.feature == "media")
    duplicate = next(c for c in rule.conditions if c.when == "duplicate")
    assert duplicate.class_ == "omitted"
    repeated = gsx.project("Trip", target.name, gsx.Facts(items=[item, item]))
    assert any(
        change.feature == rule.feature and change.class_ == duplicate.class_ and change.reason == duplicate.reason
        for change in repeated.changes
    )

    class OneShot:
        def __init__(self, reported, values):
            self.reported = reported
            self.values = iter(values)

        def __len__(self):
            if self.reported is None:
                raise TypeError("length is unavailable")
            return self.reported

        def __length_hint__(self):
            raise AssertionError("length hint is unavailable")

        def __iter__(self):
            return self

        def __next__(self):
            return next(self.values)

    one = gsx.project_json("", "x-plain", gsx.Facts(items=[item]))

    def mutating_items():
        earlier = SimpleNamespace(**vars(item))
        earlier.id = "bad id"
        yield earlier
        earlier.id = item.id

    def failing_items():
        yield object()
        raise RuntimeError("late iterator failure")

    assert gsx.project_json("", "x-plain", gsx.Facts(items=mutating_items())) == one
    try:
        gsx.project_json("", "x-plain", gsx.Facts(items=failing_items()))
        raise AssertionError("project_json ignored a late iterator failure")
    except RuntimeError as error:
        if str(error) != "late iterator failure":
            raise
    for reported in (None, 1025):
        assert gsx.project_json("", "x-plain", gsx.Facts(items=OneShot(reported, [item]))) == one
    long = [item] * 1026 + [gsx.MediaFact("bad id", "image")]
    mutable = [item] * 1023 + [gsx.MediaFact("a", "unknown")]

    class SurrogateEscape(str):
        def encode(self, encoding):
            return super().encode(encoding, "surrogateescape")

    bad_alt = gsx.MediaFact("a", "image", SurrogateEscape("\0" + chr(0xDC80)))
    bad_id = gsx.MediaFact(SurrogateEscape(chr(0xDC80)), "image")
    almost_full = [item] * 1023

    class MutatingItem:
        format = "image"
        alt = None
        spoiler = inline = False

        @property
        def id(self):
            mutable.clear()
            return "a"

    mutable.insert(0, MutatingItem())
    for target, given, kind, message in (
        ("x-plain", mutable, ValueError, "facts.items format must be 'image', 'gif', 'video' or 'audio'"),
        ("x-plain", (item for _ in range(1025)), gsx.InternalError, "items has 1025 entries, over 1024"),
        ("x-plain", OneShot(1, long), gsx.InternalError, "items has 1027 entries, over 1024"),
        ("missing", iter(long), gsx.InternalError, 'unknown target "missing"'),
        ("missing", long + [gsx.MediaFact("a", "unknown")], ValueError,
         "facts.items format must be 'image', 'gif', 'video' or 'audio'"),
        ("missing", long + [gsx.MediaFact("a", "image", chr(0xD800))], TypeError,
         "facts.items.alt must be a well-formed str"),
        ("x-plain", almost_full + [bad_alt], gsx.InternalError, "item alt must be UTF-8"),
        ("x-plain", almost_full + [bad_alt, bad_id], gsx.InternalError, "item alt must be UTF-8"),
        ("x-plain", OneShot(1, almost_full + [bad_id, bad_alt]), gsx.InternalError, "item id must be UTF-8"),
        ("missing", almost_full + [item, bad_alt], gsx.InternalError, 'unknown target "missing"'),
        ("x-plain", almost_full + [bad_alt, gsx.MediaFact("a", "unknown")], ValueError,
         "facts.items format must be 'image', 'gif', 'video' or 'audio'"),
    ):
        try:
            gsx.project_json(chr(0xD800), target, gsx.Facts(items=given))
            raise AssertionError("accepted invalid items")
        except kind as error:
            if str(error) != message:
                raise
    assert mutable == []
    assert gsx.project_json("", "x-plain", gsx.Facts(items=[item])) == one
    media = [gsx.Media("a")]
    text = '::media{id="a"}'
    empty_selection = gsx.Facts(items=[])
    empty = gsx.project_json(text, "x-plain", empty_selection, media)
    assert empty == gsx.project_json(text, "x-plain", gsx.Facts(items=iter(())), media)
    assert empty != gsx.project_json(text, "x-plain", gsx.Facts(), media)
    selected = [item]
    listed = gsx.Facts(items=selected)
    generated = gsx.Facts(items=(entry for entry in selected))
    selected.insert(0, gsx.MediaFact("b", "image"))
    paired = gsx.Facts(items=tuple(selected))
    expected = gsx.project(text, "x-plain", paired, media)
    assert expected.items and [entry.reference for entry in expected.items] == ["media:b", "media:a"]
    assert gsx.project(text, "x-plain", listed, media) == expected
    assert gsx.project(text, "x-plain", generated, media) == expected
    assert gsx.project(text, "x-plain", generated, media) == gsx.project(text, "x-plain", empty_selection, media)
    assert gsx.project(text, "x-plain", paired, media) == expected
    assert gsx.project(text, "x-plain", listed, media) == expected
    with open(out, "w", encoding="utf-8") as handle:
        for row in replay(files):
            print(row, file=handle)


def records(files):
    for path in files:
        with open(path, encoding="utf-8", newline="\n") as handle:
            next(handle, None)
            for line in handle:
                if line.strip():
                    yield json.loads(line)


def replay(files):
    for case in records(files):
        if case.get("targets"):
            yield listing()
            continue
        if "mediaRule" in case or "mediaId" in case:
            yield media_rule(case)
            continue
        markdown = case["markdown"]
        media = [gsx.Media(item["id"], item.get("cover")) for item in case["media"]]
        target = case.get("target")
        given = dict(case.get("facts", {}))
        listed = given.pop("items", None)
        items = None if listed is None else tuple(gsx.MediaFact(**item) for item in listed)
        facts = gsx.Facts(items=items, **{FACTS[key]: value for key, value in given.items()})
        try:
            raw = gsx.project_json(markdown, target, facts, media) if target else gsx.parse_json(markdown, media)
        except gsx.InternalError as error:
            if not target:
                raise
            yield json.dumps({"refused": str(error)}, separators=(",", ":"))
            continue
        wire = json.loads(raw)
        try:
            if target:
                projection = gsx.project(markdown, target, facts, media)
                check_decoded(projection, wire["projection"], "projection")
                if projection.diagnostics != gsx.parse(markdown, media).diagnostics:
                    raise AssertionError("project diagnostics differ from parse for " + raw)
            else:
                document = gsx.parse(markdown, media)
                check_decoded(document, wire["document"], "document")
        except gsx.ParseError as error:
            check_error(error, wire)
        yield raw
        if not target:
            raw = gsx.serialize_json(markdown, media)
            wire = json.loads(raw)
            try:
                if gsx.serialize(markdown, media) != wire["serialized"]:
                    raise AssertionError("serialize differs for " + raw)
            except gsx.ParseError as error:
                check_error(error, wire)
            yield raw


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit("usage: replay.py <out.jsonl> <corpus.jsonl>...")
    main(sys.argv[1], sys.argv[2:])
