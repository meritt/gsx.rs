import json
import os
import re
import sys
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


def time_formats(nodes):
    found = []
    for node in nodes:
        if isinstance(node, dict):
            if node["type"] == "datetime":
                found.append(node["format"])
            found += time_formats(node.get("children", []))
        else:
            if node.type == "datetime":
                found.append(node.format)
            found += time_formats(node.children)
    return found


def entity_formats(fields):
    return [
        entity.get("format") if isinstance(entity, dict) else entity.format
        for field in fields
        for entity in (field["entities"] if isinstance(field, dict) else field.entities)
    ]


def main(out, files):
    expected = set(json.loads(os.environ["GSX_REPLAY_WHEN"]))
    actual = set(get_args(gsx.When))
    if actual != expected:
        raise AssertionError(f"When differs from schema: missing {expected - actual}, extra {actual - expected}")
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
    empty = gsx.project_json(text, "x-plain", gsx.Facts(items=[]), media)
    assert empty == gsx.project_json(text, "x-plain", gsx.Facts(items=iter(())), media)
    assert empty != gsx.project_json(text, "x-plain", gsx.Facts(), media)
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
                if "projection" not in wire:
                    raise AssertionError("project returned a projection for " + raw)
                if projection.diagnostics != gsx.parse(markdown, media).diagnostics:
                    raise AssertionError("project diagnostics differ from parse for " + raw)
                if entity_formats(projection.fields) != entity_formats(wire["projection"]["fields"]):
                    raise AssertionError("entity formats differ for " + raw)
            else:
                document = gsx.parse(markdown, media)
                if "document" not in wire:
                    raise AssertionError("parse returned a document for " + raw)
                if time_formats(document.children) != time_formats(wire["document"]["children"]):
                    raise AssertionError("datetime formats differ for " + raw)
        except gsx.ParseError as error:
            if error.code != wire.get("error", {}).get("code"):
                raise
        yield raw
        if not target:
            raw = gsx.serialize_json(markdown, media)
            wire = json.loads(raw)
            try:
                if gsx.serialize(markdown, media) != wire.get("serialized"):
                    raise AssertionError("serialize differs for " + raw)
            except gsx.ParseError as error:
                if error.code != wire.get("error", {}).get("code"):
                    raise
            yield raw


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit("usage: replay.py <out.jsonl> <corpus.jsonl>...")
    main(sys.argv[1], sys.argv[2:])
