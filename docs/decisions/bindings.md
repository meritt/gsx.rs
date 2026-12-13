# Bindings

Bindings pass text and explicit facts into `gsx-core` and decode its JSON. They own encoding, memory and error translation; all format behavior remains in Rust.

## Boundary decisions

| Choice | Reason |
| --- | --- |
| JSON across bindings | One inspectable contract without a second binary encoding or binding-owned document handles; a binary editor buffer requires evidence that JSON dominates keystroke latency |
| UTF-8 input, UTF-16 source ranges | Native Rust input with offsets directly usable by JavaScript and Foundation string APIs |
| Shared C ABI for Swift and Python | `ctypes` reuses the native library without a Python extension ABI or a separate implementation |
| Reused Wasm input buffer | `TextEncoder.encodeInto` writes directly into linear memory, avoiding a per-call allocation and intermediate copy; the buffer starts at one byte per unit and grows by three bytes per unit left only when the encoded text does not fit |
| Source text on every call, no document references | Repeated parsing costs milliseconds per publication, small next to platform network calls; [document references](#document-references) would add handles, release errors and a ceiling to four bindings and exceed the Wasm budget |

### Document references

Bindings do not keep a parsed document between calls. The measurements compare a reference scheme (parse once, then project the kept document once per call, each call naming its own target and facts, with explicit release) with the current API, using the call pattern of a client publishing to 14 destinations: about two `project` calls per destination (text and media alt, three for Discord, four for Slack), one more before publication and one separate `parse`, which is 28 to 35 `project` calls. The acceptance threshold is a saving of at least 20% of total time and at least 5 ms at 4000 UTF-16 units and 14 targets, decided by the typical post.

| Text, 4000 units, 14 destinations | Calls | Text per call, ms | Parse once, project by reference, ms | Saving, ms | Saving |
| --- | ---: | ---: | ---: | ---: | ---: |
| Typical post: prose with links | 28 | 13.59 | 7.07 | 6.5 | 48% |
| Typical post: prose with links | 35 | 16.93 | 8.70 | 8.2 | 49% |
| Lower bound: plain filler prose | 28 | 6.56 | 3.70 | 2.9 | 44% |
| Lower bound: plain filler prose | 35 | 8.44 | 4.84 | 3.6 | 43% |

Parsing costs 0.22 ms per call on the typical post and a projection costs about as much, so parsing is about 45% of the time at every call count; markup-dense text saves 29 to 37 ms (62 to 64%). Over three runs the saving share varies by at most 4 points, while milliseconds vary up to threefold under machine load and only upward; the table is the run on an idle machine.

The typical post passes both halves of the threshold, with a margin of 1.5 ms at 28 calls, and plain prose fails the 5 ms half. The scheme is rejected regardless: about 7 ms per 14-destination publication is negligible next to the network calls to the platforms, while references need handles, defined errors for use after release, double release and a reference outliving Wasm trap recovery, and a ceiling on live references in npm, Python, Swift and C. The minimal Wasm exports alone add 2349 bytes `gzip -9`, more than the headroom left under the [npm size ceiling](../../AGENTS.md#replay-and-performance).

Method: Wasm built by `cargo xtask wasm`, run in Node.js 26.13 on an Intel i9-10910 under macOS 15. A prototype keeping one document in the Wasm instance returns the same projection bytes as `project` for every call, and its per-call path matches an unmodified build within 1%. Texts are exactly 300, 2000 and 4000 units: paragraphs of the `rich.long-article` benchmark post for the typical post, the `rich.boundary.text-*` posts for the lower bound, and the `section` block of `testdata/bench/cases.json` for dense markup. Variants alternate in one process with rotating order after warm-up; each cell reports the median of 30 to 100 rounds.

## API

| Operation | Rust | JavaScript / Swift | Python |
| --- | --- | --- | --- |
| Parse | `document::parse` | `parse` | `parse` |
| Serialize | `serialize::serialize` | `serialize` | `serialize` |
| Project | `project::project_checked`, `project::project` | `project` | `project` |
| Targets | `targets::TARGETS` | `targets()` / `GSX.targets` | `targets()` |
| Media ID rule | `document::{is_media_id, MEDIA_ID_MAX_BYTES, MEDIA_ID_PATTERN, MEDIA_GROUP_MIN, MEDIA_GROUP_MAX}` | `isMediaId`, `MEDIA_ID_MAX_BYTES`, `MEDIA_ID_PATTERN`, `MEDIA_GROUP_MIN`, `MEDIA_GROUP_MAX` / `GSX.isMediaId(_:)`, `GSX.mediaIdMaximumBytes`, `GSX.mediaIdPattern`, `GSX.mediaGroupMinimumCount`, `GSX.mediaGroupMaximumCount` | `is_media_id`, `MEDIA_ID_MAX_BYTES`, `MEDIA_ID_PATTERN`, `MEDIA_GROUP_MIN`, `MEDIA_GROUP_MAX` |
| Raw JSON | `wire::{parse, serialize, project, targets}` | `parseJSON`, `serializeJSON`, `projectJSON` | `parse_json`, `serialize_json`, `project_json` |

Rust serializes and projects an existing document. Other bindings accept source text and optional parse-time media declarations on each call. Typed methods raise a parse error for rejected input; raw methods retain the error object. Document diagnostics are returned without raising, by `parse` in the document and by `project` in the projection.

The npm `targets()` result is deeply frozen, including nested arrays and objects. Its TypeScript type is `readonly Readonly<Target>[]`, so nested arrays have the standard array types. Use `structuredClone` to edit nested data in a copy. Annotate the copy as `Target` to edit its top-level fields as well.

Signatures and types: [TypeScript](../../packages/npm/src/gsx.d.ts), [Swift](../../packages/swift/Sources/GSX/GSX.swift), [Python](../../packages/python/src/gsx/__init__.py).

Swift nests every public type in the `GSX` enum, which shares the module's name: client code writes `GSX.Document`, `GSX.Measurement`, `GSX.Unit` or `GSX.Layout`, and Foundation or SwiftUI types of the same names remain unambiguous. `GSX.targets` is a throwing property: a failed call or decode throws instead of trapping.

The media ID members expose the core's [media ID and group rules](conformance.md#syntax): on the object returned by JavaScript `load()`, on the `GSX` enum and at Python module level. The predicate answers for any string, including one with lone surrogates, which is never a media ID; a non-string argument raises `TypeError` in JavaScript and Python. The pattern states the predicate as an ECMA-262 regular expression for a JSON Schema `pattern` or form validation. It is ASCII-only with the byte limit folded into its quantifier: every character it matches is one byte, one UTF-16 unit and one code point. It compiles without flags, with `u` and with `v`, which HTML `pattern` attributes use. Apply it as a whole-string match: in Python use `re.fullmatch`, because `$` also matches before a trailing newline, and require an `NSRegularExpression` match to cover the whole string for the same reason.

### Stable Rust API

`gsx-core` keeps source compatibility for the Rust entry points in the [API table](#api) outside `wire`, for `targets::target`, `serialize::canonical` and `wire::refused`, for the methods of `Document` and `Projection`, for `Target::{handles, rule, class, digest}`, and for the types they accept or return. Other exports, such as `project::{WINDOW, Writer, Options, project_with}`, remain available, and their changes are announced in advance with migration guidance.

`Target::rule` and `Target::class` panic when the target has no rule for the feature, which is the case for features it always renders natively. Check `Target::handles` first.

## Packages

| Package | Runtime and artifact |
| --- | --- |
| `gsx-core` | Rust 1.100.1+; source crate |
| `@meritt/gsx-wasm` | Browser or Node.js 26.13+; ESM and `gsx.wasm` |
| `GSX` | Swift tools 6.2, macOS 27+; universal arm64/x86_64 static XCFramework |
| `gsx` | Python 3.10+ with `ctypes`; macOS 11+ universal2, manylinux_2_28 or musllinux_1_2 on x86_64/aarch64 |

JavaScript `load()` reads `gsx.wasm` beside the module by default, or accepts a URL, response, response promise, bytes or compiled `WebAssembly.Module`; a response that is not OK raises `TypeError` with its HTTP status. Keep the Wasm asset available when bundling. A version mismatch raises `VersionError`. A Wasm trap or stack overflow is rethrown without retrying the operation, and the next call starts on a new instance with fresh memory. Only a plain `Error`, the binding's own refusal, keeps the instance. The gzip size ceiling is enforced by the [npm replay](../../AGENTS.md#replay-and-performance).

SwiftPM prefers `packages/swift/GSXFFI.xcframework` when present; otherwise it uses the URL and checksum in [`Package.swift`](../../Package.swift). Python wheels include the shared library and require no Python extension ABI.

Swift and Python require `gsx_version()` to equal the package version before they share native data layouts. On a mismatch Swift parsing, serialization, projection and target listing throw `GSX.InternalError`, and importing `gsx` raises `ImportError`. Both errors name the expected and loaded versions. `xtask` writes the version Swift expects to [PackageVersion.swift](../../packages/swift/Sources/GSX/PackageVersion.swift): `xcframework` for local builds and `pin` for a release.

Linux wheels are built in their PyPA images. musl builds disable `crt-static` so the C ABI can be a shared library. CI invokes these images through `docker run`, keeping JavaScript actions on the host, including for musl on Arm.

## Wire format

[`schema/gsx-1.schema.json`](../../schema/gsx-1.schema.json) defines the JSON written by [`wire.rs`](../../crates/gsx-core/src/wire.rs). Results are `{document: ...}`, `{serialized: ...}`, `{projection: ...}`, `{targets: ...}` or `{error: ...}`. Keys use camelCase; ranges are half-open `[start, end)` pairs. A projection always includes `diagnostics`, written by the same writer as `document.diagnostics` and byte-identical to it, so a caller deciding whether to publish needs no separate parse. Rejected input gives the same `{error: ...}` from `project` as from `parse`. Rust `project::project` takes a parsed `Document` and leaves its diagnostics there.

A node carries `type`, `range` and its kind-specific fields, using `null` for absent nullable values, such as a datetime's `format`. An entity carries `style`, `range` and `value`; a Telegram `date` entity adds `format` only when its source has one. `provenance` appears only as `"literal"`, `gapBefore` only when set, and `children` only when non-empty. Exhaustive Rust matches enforce model-to-wire coverage; [schema tests](../../crates/gsx-core/tests/schema.rs) validate the separate schema against corpus results.

| Range | Coordinate system |
| --- | --- |
| Nodes, markers, diagnostics, errors, changes | UTF-16 code units of the original input |
| Field `links` | UTF-16 code units of that field's output text |
| Field `entities` | Output text in `target.offsets`: UTF-8 bytes for Bluesky, UTF-16 for Telegram and Threads |

`targets` includes `name`, `form`, `offsets`, `digest`, `manifest`, `codes`, `threads`, `facts`, `fields`, `limits`, `features` and `media` in target-table order. `codes` lists every code a blocked change can carry; `threads` states whether thread overflow is supported. The remaining capabilities are written from the same target table that drives rendering and the manifest, so they cannot drift from behavior:

| Key | Content |
| --- | --- |
| `facts` | Facts that can change the target's projection, in the order of the facts object and in their wire spelling (`maxCharacters`, not `max_characters`) on every binding |
| `fields` | Text fields in output order: `name`, `required`, and `media` (`any`, `image`, `video`), the media kind the field needs |
| `limits` | `field`, `unit`, `maximum`, `fact`, `placements` and `media` (`any`, `with`, `without` or a media kind) under which the limit applies, and `rendering` (`visible` measures the text a reader sees, `payload` the sent text). A fixed limit has `maximum` and a null `fact`; a fact with a default has both; a fact without a default has `fact` only; an unlimited count has neither. `placements: null` means every placement. A count of `hashtags`, `mentions` or `links` listed for several fields is one count over those fields in output order, with the same maximum and scope on each; a later field's measurement includes the earlier fields' markers |
| `features` | Each declared rule: `feature`, its default `class` and `reason`, and `conditions` of `when`, `class` and `reason`. `when` is a closed snake_case vocabulary. A feature the target always renders natively has no rule and no entry |
| `media` | `formats`, `alt`, `spoiler`, `inline` and `groups`, described below |

At most one limit applies to one field, unit, placement and media kind; a test over the whole table enforces it. The one maximum outside `limits` is the alt of [files attached on `slack-blocks`](projection.md#media). Limits cover text only: media count, size, duration and the number of thread parts are platform claims the caller keeps.

`media` answers how the target treats `items`. `formats` lists the item formats it publishes as media; on a target that reads `inline` (`inline: true`, the blocks targets), only an inline item of these formats is placed, and any other item is published by the target's fallback with a change. `alt` lists the formats whose alt the projection publishes, stated explicitly rather than inferred from the absence of an alt limit; `instagram-plain` publishes alt in post placement only, so that target lists `placement` in `facts`. `spoiler.mode` is `carried` (each item keeps its own spoiler for the listed `spoiler.formats`), `widened` (a marked item hides every item of the post) or `omitted` (no spoiler is published; `formats` is empty); on targets that declare story placement outside the `blocks/1` form, story placement omits every spoiler. `groups` lists the media group layouts the target renders as one group, each with the item `formats` such a group may contain and the smallest and largest group it renders that way, and is empty when the target renders none. On the blocks targets a group's `formats` equal `media.formats`, and items that cannot enter a media block leave the group before it is formed; on other targets a group that contains an item of another format is not rendered as a group.

Use these capabilities directly; `manifest` is readable configuration, not a parsing interface. The digest incorporates the manifest, Unicode version and package version, including form versions and declared rules. It has no manually incremented revision; a package version change changes the digest even if a renderer edit leaves the declarations unchanged.

Invalid UTF-8 and lone surrogates produce `MARKDOWN_INVALID_TEXT` with a one-unit range at the valid prefix's UTF-16 length; the range end saturates at 2³² − 1. The [size limit](conformance.md#limits) takes precedence, so an oversized input is rejected as too complex whatever its encoding. An encoded surrogate includes `details.codePoint`, as rejected controls do. JavaScript applies the size limit and detects lone surrogates without encoding the text, and the core writes both errors (see [Wasm boundary](#wasm-boundary)); a lone surrogate counts as one unit, as U+FFFD would. Python combines valid surrogate pairs and passes lone surrogates to the core with `surrogatepass`. Swift strings cannot represent them.

Facts have ceilings far above every platform limit. `wire::refused` decides them before projection, and every binding raises its message as a binding error, distinct from parse-error JSON, also when the text is oversized or invalid. It refuses more than 1024 `items` (`items has 1025 entries, over 1024`), an item ID outside the media ID rule (`item 0 id is not a media ID`), and an item alt, `title`, `targetUrl` or `spoilerText` longer than 65536 UTF-16 units (`item 0 alt is over 65536 UTF-16 units`, `title is over 65536 UTF-16 units`). It checks the item count, then each item's ID and alt in item order, then `title`, `targetUrl` and `spoilerText`, so every binding reports the same first refusal, named in the wire spelling. No publishable post reaches the ceilings: the longest limits on these facts are the Bluesky alt of 20000 UTF-8 bytes, which is at most 20000 UTF-16 units, and the 50 items of a Telegram rich HTML post. They bound the work a call spends on text outside the document's [size limit](conformance.md#limits), which projection copies, measures and fits per item and per render. In Rust, `project::project_checked` applies the same check and returns the refusal as `Err(String)`; `project::project` skips it, so callers that reuse facts across targets check them once with `wire::refused`.

Python snapshots the yielded items before reading their fields, using one reference per item. `Facts` is annotated for sequences by default; `Facts[Iterable[MediaFact]]` also accepts single-use iterators. For an oversized selection, it validates each item and passes the count to the C ABI. When an item encoder produces malformed bytes, Python passes the first such entry to the C ABI so its target, media and item encoding checks keep their order.

## C ABI

The generated [gsx.h](../../crates/gsx-ffi/include/gsx.h) defines the ABI. `gsx_parse`, `gsx_serialize`, `gsx_project` and `gsx_targets` return an opaque output handle. Read its borrowed bytes with `gsx_output_json`, then release the handle with `gsx_output_free`. A binding failure returns null and an error handle; read `gsx_error_message` and release it with `gsx_error_free`. Parsing failures remain JSON results. Operation dispatch catches Rust panics; pointer validity remains the caller's responsibility. `gsx_is_media_id` applies the core's media ID rule to UTF-8 bytes, and `GSX_MEDIA_ID_MAX_BYTES`, `GSX_MEDIA_GROUP_MIN` and `GSX_MEDIA_GROUP_MAX` mirror the core constants under a compile-time equality check. cbindgen emits no string constants, so `cargo xtask header` writes `GSX_MEDIA_ID_PATTERN` from `document::MEDIA_ID_PATTERN`, and `cargo xtask header --check` rejects a stale value. Callers that cannot read macros, such as `ctypes`, read the same values from `gsx_media_id_max_bytes`, `gsx_media_group_min`, `gsx_media_group_max` and `gsx_media_id_pattern`; like `gsx_version`, each takes no arguments and needs no struct layout shared with the caller, and the pattern is a static NUL-terminated string.

Optional C limits use negative values for absence; `gsx_facts_default` returns a `gsx_facts` value with absent limits and zeroed flags (`uint8_t`, zero for false and non-zero for true). Null string pointers mean absent strings. For `facts.items`, a null pointer with zero length means no selection fact; a non-null pointer with zero length means an explicitly empty selection. A null pointer with a length greater than `gsx_fact_max_items()` requests the count refusal without providing entries. `gsx_fact_max_items()` returns the core ceiling, and callers supply the actual count after their own type and encoding validation. An item ID outside the core's media ID rule is a binding error on every binding, with the message from `wire::refused` like the other [fact ceilings](#wire-format), so every generated `media:` reference matches the grammar consumers rewrite. `gsx_version` identifies the linked build.

## Wasm boundary

The [raw Wasm exports](../../crates/gsx-wasm/src/lib.rs) receive UTF-8 in a reusable buffer and facts as plain values. `input(capacity)` grows the buffer to at least `capacity` bytes and retains its largest size, up to 786432 bytes: three per unit of the `documentUnits` limit, the longest UTF-8 encoding of an accepted document. Any other capacity, including one of 2³² or more that a 32-bit conversion would wrap, raises a binding error and leaves the buffer unchanged. Growth keeps the bytes already written and may move the buffer, so use the pointer only until the next `input` call or memory growth. Pass the number of bytes actually written. Text over the limit never enters the buffer: `documentUnits()` returns the limit, and `oversized(units, codePoint, target)` returns the core's size error from the text's UTF-16 length and the code point that starts at unit `documentUnits() − 1`, because the error's range starts at the character crossing the limit and ends at the total length. `invalidText(offset, unit, target)` reports a lone surrogate the caller found at `offset`. Both resolve `target` when one is passed, so an unknown target stays a binding error ahead of the text's error. `isMediaId(len)` applies the media ID rule to the buffer; `mediaIdMaxBytes`, `mediaIdPattern`, `mediaGroupMin` and `mediaGroupMax` return the constants that `load()` copies onto its object. The JavaScript wrapper copies an ID only within `mediaIdMaxBytes` UTF-16 units; a longer one is more bytes and is answered `false` without a copy.

| Value | Encoding |
| --- | --- |
| Media kind, also C `GSX_MEDIA_*` | 0 absent, 1 image, 2 video, 3 GIF, 4 audio |
| Placement, also C `GSX_PLACEMENT_*` | 0 absent, 1 post, 2 reel, 3 story |
| Overflow, also C `GSX_OVERFLOW_*` | 0 truncate, 1 thread |
| Item format, also C `GSX_FORMAT_*` | 0 image, 1 GIF, 2 video, 3 audio |
| Wasm item flags | Bit 0 spoiler, bit 1 inline; C uses separate `uint8_t` fields |
| Wasm projection flags | Bit 0 explicit item selection, bit 1 validation only |

Item IDs, formats, alts and flags are parallel arrays of equal length. An absent alt is `undefined`. The `project` parameter `projection_flags` is a Wasm `i32`. Its selection bit is clear for an omitted items fact and set for an explicit selection, including an empty selection. Its validation bit checks the target, facts and media arrays and returns an empty string without parsing; the JS facade sets it before reporting oversized text or a lone surrogate. The JS facade validates the iterable in one pass, keeping at most the ceiling's worth of entries. It discards the entries once the count crosses the ceiling and finishes validating and counting the iterable. `refusedItems(count, target)` resolves the target and reports the count refusal before the wrapper copies any text or items to Wasm. Parse-time media IDs and covers also have equal lengths. Unknown targets, invalid facts and mismatched arrays are binding errors, distinct from parse-error JSON.
