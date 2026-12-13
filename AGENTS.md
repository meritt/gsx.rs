# AGENTS.md

Repository workflow for `gsx/1`. [Architecture](docs/architecture.md) defines module boundaries; [contracts](docs/decisions/readme.md) define current behavior.

## Rules

- Format rules live in `gsx-core`; bindings translate types and errors only.
- Keep dependencies aligned with the [pipeline](docs/architecture.md#pipeline).
- Derive target rendering, declarations and capabilities from one rule table.
- Source ranges use UTF-16 units of the original input; output ranges follow the [wire contract](docs/decisions/bindings.md#wire-format).
- Tests cover library behavior and performance. The corpus is the acceptance test.
- Code comments are limited to required `SAFETY:` notes and `# Safety` sections; constraints belong in `docs/`.
- Repository text is English. Commit messages are one capitalized line.
- Write reference documentation in the present tense, without development history or duplicated contracts. Preserve constraints and decision rationale when condensing. Keep prose paragraphs on one line; format code examples for readability.

## Layout

| Path | Contents |
| --- | --- |
| `crates/`, `packages/`, `Package.swift` | [Core and bindings](docs/architecture.md) |
| `xtask/` | Builds, corpus generation, replay and benchmarks |
| `schema/` | Wire JSON Schema |
| `testdata/corpus/` | Generated acceptance results |
| `testdata/bench/` | Benchmark inputs and recorded measurements |
| `tools/` | Unicode generators and benchmark reports |
| `fuzz/` | Fuzz targets, seeds, dictionary and separate lockfile |

## Setup

Use rustup and the versions in [`rust-toolchain.toml`](rust-toolchain.toml), [`.nvmrc`](.nvmrc) and the npm manifest's [`devEngines`](packages/npm/package.json). Ensure Homebrew Rust does not shadow rustup. macOS package builds require Xcode; Wasm builds require Binaryen 134 (`wasm-opt`).

```bash
bindgen_version="$(cargo pkgid --locked -p wasm-bindgen | cut -d@ -f2)"
cargo install wasm-bindgen-cli --version "=$bindgen_version" --locked --root target/tools

rustup toolchain install nightly-2026-11-20 --profile minimal --component miri,rust-src
```

`xtask` finds wasm-bindgen in `target/tools/bin`; `WASM_BINDGEN` and `WASM_OPT` override executable paths. CI installation steps are in [ci.yml](.github/workflows/ci.yml).

## Checks

```bash
cargo fmt --all --check
CARGO_BUILD_WARNINGS=deny cargo clippy --workspace --all-targets --locked
CARGO_BUILD_WARNINGS=deny cargo clippy -p gsx-core -p gsx-wasm --locked --target wasm32-unknown-unknown
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo xtask header --check
cargo deny --locked check
cargo deny --locked --manifest-path fuzz/Cargo.toml check
cargo test --workspace --locked
cargo package -p gsx-core --locked
cargo +nightly-2026-11-20 miri test -p gsx-ffi --lib --locked
actionlint
zizmor --offline .github/workflows
shellcheck .github/ci/*.sh
```

[CI](.github/workflows/ci.yml) runs on each PR and on each main push that changes more than `docs/` and Markdown files. Only main pushes upload packages and run `Assemble`. A job blocks only when the commit alone determines its result. Checks that depend on time or chance, fuzzing and the advisory audit, run in [Weekly](.github/workflows/weekly.yml).

Keep CI within 10 minutes, including queues. Job timeouts stop hung jobs and are not the budget.

## Corpus

```bash
cargo xtask corpus
```

Regenerate expected results after a behavior change, review `git diff -- testdata/corpus`, and include the diff with the change. Never edit generated expectations by hand. Record new contract rules in `docs/decisions/`. Provider fixtures in `crates/gsx-core/tests/project/` are frozen; Unicode fixtures have dedicated [generators](docs/decisions/measure.md#unicode).

| File | Coverage |
| --- | --- |
| `syntax.jsonl` | Tokens and marker ranges |
| `document.jsonl` | Document trees |
| `diagnostics.jsonl` | Invalid input and diagnostic ranges |
| `editor.jsonl` | Incomplete input |
| `targets/*.jsonl` | Fields, measurements and changes |

`cargo test` compares corpus results exactly. Each case's `sources` identifies its syntax, publication or boundary requirement. Property checks cover panics, valid ranges, serializer idempotence, fitting within limits and determinism.

## Replay and performance

```bash
cargo xtask replay
cargo xtask replay npm
cargo xtask replay node
cargo xtask replay swift
cargo xtask replay python
```

Replay builds and installs packages as consumers, then compares raw parse, serialize and projection JSON with Rust byte for byte. Projection inputs run against every target with empty facts and a populated fact set covering placement, media, limits and threads. Replay also includes each target corpus call with its effective facts. A missing or null facts field inherits the header, and an explicit object replaces it. The installed TypeScript and Python consumers compare their `When` members with the wire schema. Generated size cases at and just over the `documentUnits` limit, including surrogate pairs and lone surrogates at the boundary, plus a lone surrogate well inside it, run parse, serialize and an `x-plain` projection, with empty facts and with a refused item ID. Generated limit cases set each limit fact, and all of them together, to 0, 1 and 4294967295 on every target with truncation, threads and story placement, so 32-bit Wasm arithmetic is compared with 64-bit Rust. Generated ceiling cases set each fact ceiling, at and one past its value, on every target and compare each binding's refusal message with Rust's. Media ID samples compare each binding's predicate answers and rule constants with Rust, and each consumer checks the media ID pattern against the predicate with its own regular expression engine. The full replay and Swift replay require macOS; npm and Python can run individually on Linux. `replay node` is `replay npm` without the browser check; with cached dependencies and `CARGO_NET_OFFLINE=true` it runs offline. A mismatch prints the case, target, result categories and first differing byte, not the payload. `GSX_PYTHON` selects Python. npm replay enforces the 376000-byte `gzip -9` budget declared in [`xtask`](xtask/src/main.rs).

```bash
cargo xtask bench
cargo xtask bench --wasm
cargo test-scaling
cargo bench -p gsx-core --bench instructions
mkdir -p fuzz/corpus/parse fuzz/corpus/project
cargo +nightly-2026-11-20 fuzz run parse fuzz/corpus/parse fuzz/seeds/parse -- -dict=fuzz/gsx.dict -max_len=4096
cargo +nightly-2026-11-20 fuzz run project fuzz/corpus/project fuzz/seeds/project -- -dict=fuzz/gsx.dict -max_total_time=60
```

Benchmarks write JSON and Markdown under `testdata/bench/baseline/`, identified by commit and runtime. Instruction counts need Valgrind and a `gungraun-runner` matching `Cargo.lock`. Weekly fuzzing runs each target for 15 minutes with `fuzz/Cargo.lock` locked. New inputs go to the ignored `fuzz/corpus/`. The tracked seeds in `fuzz/seeds/` and the dictionary `fuzz/gsx.dict` start the fuzzers on `::time` formats, math, media figures and groups, thread facts, long paragraphs, blank line runs and nested containers. Each project seed is a fact header in the `arbitrary` layout of the target's `Input` followed by a parse seed. Run `node fuzz/seeds.mjs` after changing `fuzz/seeds/parse/` or `Input`.

## Build

```bash
cargo xtask header
cargo xtask wasm
cargo xtask xcframework
cargo xtask wheel
cargo xtask pin
cargo xtask pin --check
```

`cargo xtask package <crate|npm|swift|python> <directory> [--replay]` builds one archive and checks that it contains every license and notice of the code it includes. `--replay` also runs the installed binding consumer on those bytes. Notices need Python 3.10 or newer (`GSX_PYTHON` overrides `python3`) and the pinned `rust-src` component.

Setting `GSX_REPLAY_PYTHON` to a second interpreter runs installed wheel replay on both interpreters against the same archive. CI uses Python 3.14 on Linux and the image's default Python on macOS, and also replays with Python 3.10 on every wheel.

npm replay uses an installed Google Chrome (`GSX_CHROME` overrides its executable) and serves only the smoke page and the installed ESM and Wasm on a temporary `127.0.0.1` port. Chrome runs with the system temporary directory because its singleton socket path has a platform length limit.

Replay refreshes `target/staging/replay/<binding>/` for each selected binding, and one replay runs at a time. Builds, packaging, replay and `pin` lock their product under `target/staging/`, and a competing command stops instead of waiting. `replay swift` builds and tests the preliminary ZIP. `pin [--check] [<swift-zip-or-dir>]` writes or checks the Swift binary URL, the SHA-256 of the actual ZIP and the version in [PackageVersion.swift](packages/swift/Sources/GSX/PackageVersion.swift). It selects the workspace version's ZIP in the given directory. It defaults to `target/staging/replay/swift/`.

Reproducible archives use fixed entry order, times and modes. Builds remap the workspace, Cargo home and Rust sources to `/gsx`, `/cargo` and `/rustc/<commit>` so the XCFramework checksum is independent of checkout paths. The Wasm profile uses `opt-level = "s"` for workspace code and `"z"` for dependencies. Binaryen runs `-Os --one-caller-inline-max-function-size=120` to convergence and orders Wasm functions by name before stripping names to improve gzip compression. `wasm-opt` runs with `--low-memory-unused`, which assumes no load or store reaches the first KiB of linear memory. The stack occupies the first MiB below the data, and the depth limits keep it far above that range.

### Release set

`Assemble` collects the eight archives that the package jobs built and replayed, and adds `SHA256SUMS`. GitHub retains the `release-set` artifact for 31 days.

## Release

Align the workspace, npm and Python manifests and both Cargo lockfiles. Update the fuzz lockfile with `cargo update -p gsx-core --manifest-path fuzz/Cargo.toml`. Pin the Swift binary in the same change:

```bash
cargo xtask replay swift
cargo xtask pin target/staging/replay/swift
```

Merge to `main`. After main CI succeeds, push an annotated tag on that commit. A commit that changes only `docs/` and Markdown files has no `release-set` and cannot be released:

```bash
git tag -a vX.Y.Z -m "vX.Y.Z"
git push origin vX.Y.Z
```

The [Release workflow](.github/workflows/release.yml) publishes the `release-set` built by main CI, verifies the immutable GitHub release and ships the npm package to GitHub Packages. It stops before publication if CI has not succeeded on main for the commit, or if the version, the checksums or the Swift pin differ. After a failure, use **Re-run failed jobs**. Before publication an administrator can move the tag to a corrected commit after deleting the draft release. Publication fixes the tag permanently.

After the workflow succeeds, publish to npm, PyPI and crates.io. Continue only if every checksum matches:

```bash
gh release download vX.Y.Z --repo meritt/gsx.rs --dir /tmp/gsx-vX.Y.Z
(cd /tmp/gsx-vX.Y.Z && shasum -a 256 --check --strict SHA256SUMS)

pnpm publish /tmp/gsx-vX.Y.Z/gsx-vX.Y.Z-npm.tgz --access public --no-git-checks
uv publish /tmp/gsx-vX.Y.Z/*.whl

git checkout vX.Y.Z
cargo publish -p gsx-core --locked
git switch main
```
