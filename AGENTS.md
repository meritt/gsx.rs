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
| `xtask/` | Builds, corpus generation, replay, release sets and benchmarks |
| `schema/` | Wire JSON Schema |
| `testdata/corpus/` | Generated acceptance results |
| `testdata/bench/` | Benchmark inputs and recorded measurements |
| `tools/` | Unicode generators and benchmark reports |
| `fuzz/` | Fuzz targets, seeds, dictionary and separate lockfile |

## Setup

Use rustup and the versions in [`rust-toolchain.toml`](rust-toolchain.toml), [`.nvmrc`](.nvmrc) and the npm manifest's [`devEngines`](packages/npm/package.json). Ensure Homebrew Rust does not shadow rustup. macOS package builds require Xcode; Wasm builds require Binaryen 133 (`wasm-opt`).

```bash
bindgen_version="$(cargo pkgid --locked -p wasm-bindgen | cut -d@ -f2)"
cargo install wasm-bindgen-cli --version "=$bindgen_version" --locked --root target/tools

rustup toolchain install nightly-2026-11-10 --profile minimal --component miri,rust-src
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
cargo +nightly-2026-11-10 miri test -p gsx-ffi --lib --locked
```

[CI](.github/workflows/ci.yml) checks the PR merge tree or the integrated main commit. Retargeting a PR to main checks the new merge tree. Metadata-only edits have a separate concurrency group and skip the check jobs. `Verdict` requires the workspace, policy and selected package checks to succeed. An unavailable comparison base or an unknown change selects all consumers. C ABI changes select Miri. A failed or unexpectedly skipped selected job fails Verdict. Changes to Python package metadata select Python and npm because the npm inventory reads the shared license expression. The Cargo cache holds registry downloads scoped to the runner, targets, toolchain and lockfiles. Dependency policy fetches one advisory snapshot for both audits.

Core changes and uncertain comparisons select `Native` for `cargo test-scaling` on PRs and main. When a change selects the Swift or Python consumer, its package job also exercises that benchmark driver against the built archive with short inputs. Candidates run the full checks, including comparative profiles and scaling, without change selection. Verify the 600-second CI budget with successful cold- and warm-cache PR, main and candidate runs, including dispatch, queues and the later of workflow completion and the last required check.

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
cargo xtask replay swift
cargo xtask replay python
```

Replay builds and installs packages as consumers, then compares raw parse, serialize and projection JSON with Rust byte for byte. Projection inputs run against every target with empty facts and a populated fact set covering placement, media, limits and threads. Generated size cases at and just over the `documentUnits` limit, including surrogate pairs and lone surrogates at the boundary, plus a lone surrogate well inside it, run parse, serialize and an `x-plain` projection, with empty facts and with a refused item ID. Generated limit cases set each limit fact, and all of them together, to 0, 1 and 4294967295 on every target with truncation, threads and story placement, so 32-bit Wasm arithmetic is compared with 64-bit Rust. Generated ceiling cases set each fact ceiling, at and one past its value, on every target and compare each binding's refusal message with Rust's. Media ID samples compare each binding's predicate answers and rule constants with Rust, and each consumer checks the media ID pattern against the predicate with its own regular expression engine. The full replay and Swift replay require macOS; npm and Python can run individually on Linux. `GSX_PYTHON` selects Python. npm replay enforces the 375000-byte `gzip -9` budget declared in [`xtask`](xtask/src/main.rs).

```bash
cargo xtask bench
cargo xtask bench --wasm
cargo test-scaling
cargo bench -p gsx-core --bench instructions
mkdir -p fuzz/corpus/parse fuzz/corpus/project
cargo +nightly-2026-11-10 fuzz run parse fuzz/corpus/parse fuzz/seeds/parse -- -dict=fuzz/gsx.dict -max_len=4096
cargo +nightly-2026-11-10 fuzz run project fuzz/corpus/project fuzz/seeds/project -- -dict=fuzz/gsx.dict -max_total_time=60
```

Benchmarks write JSON and Markdown under `testdata/bench/baseline/`, identified by commit and runtime. Candidate CI compares instruction counts with the frozen baseline using Valgrind and a `gungraun-runner` matching `Cargo.lock`. Growth above 1% appears as a warning in the job summary. Tool errors fail the job. Candidate fuzz jobs run each target for 60 seconds with `fuzz/Cargo.lock` locked. New inputs go to the ignored `fuzz/corpus/`. The tracked seeds in `fuzz/seeds/` and the dictionary `fuzz/gsx.dict` start the fuzzers on `::time` formats, math, media figures and groups, thread facts, long paragraphs, blank line runs and nested containers. Each project seed is a fact header in the `arbitrary` layout of the target's `Input` followed by a parse seed. Run `node fuzz/seeds.mjs` after changing `fuzz/seeds/parse/` or `Input`.

## Build

```bash
cargo xtask header
cargo xtask wasm
cargo xtask xcframework
cargo xtask wheel
cargo xtask dist
cargo xtask pin
cargo xtask pin --check
```

`cargo xtask package <crate|npm|swift|python> <directory> [--replay]` builds and inspects one archive. `--replay` also runs the installed binding consumer on those bytes. `cargo xtask verify-package <product> <archive>` inspects an existing archive and runs an isolated installed consumer. Package inspection uses Python 3.10 or newer (`GSX_PYTHON` overrides `python3`), the pinned `rust-src` component for binary notices, Xcode tools for macOS binaries, and `readelf` for Linux wheel verification on Linux. Crate verification uses Cargo's local dependency cache and requires Cargo's clean Git source metadata to match the checkout commit and crate path.

Setting `GSX_REPLAY_PYTHON` to a second interpreter runs installed wheel replay on both interpreters against the same archive. CI uses Python 3.14 on Linux and the image's default Python on macOS, and also replays with Python 3.10 on every wheel.

npm replay uses an installed Google Chrome (`GSX_CHROME` overrides its executable) and serves only the smoke page and the installed ESM and Wasm on a temporary `127.0.0.1` port.

Replay refreshes `target/staging/replay/<binding>/` for each selected binding. `replay swift` builds and tests the preliminary ZIP. `pin [--check] [<swift-zip-or-dir>]` writes or checks the Swift binary URL and the SHA-256 of the actual ZIP. It selects the workspace version's ZIP in the given directory. By default it uses `dist/v<version>/` when the ZIP is present, then `target/staging/replay/swift/`. A candidate Swift job passes its verified ZIP to `pin --check`.

`cargo xtask dist [<directory>] [--wheels <directory>]` packages and replays the native distribution and writes its archives, manifest and checksums to an empty directory. It defaults to `dist/v<version>`. Supply the four checked Linux wheels with `--wheels` to include them. Ordinary main CI assembles all eight checked producer archives as the preliminary `release-set`.

Reproducible archives use fixed entry order, times and modes. Builds remap the workspace, Cargo home and Rust sources to `/gsx`, `/cargo` and `/rustc/<commit>` so the XCFramework checksum is independent of checkout paths. The Wasm profile uses `opt-level = "s"` for workspace code and `"z"` for dependencies. Binaryen runs `-Os --one-caller-inline-max-function-size=120` to convergence and orders Wasm functions by name before stripping names to improve gzip compression. `wasm-opt` runs with `--low-memory-unused`, which assumes no load or store reaches the first KiB of linear memory. The stack occupies the first MiB below the data, and the depth limits keep it far above that range.

### Candidate handoff

[Release](.github/workflows/release.yml) runs [CI](.github/workflows/ci.yml) from the protected main definition for the annotated tag's source. Each successful package job uploads the archive it checked as a single immutable Actions artifact. On a retry, `upload-artifact` uses its `name` input to delete an existing artifact, then uses the file basename for the unarchived upload. Assembly downloads the eight artifacts by ID in the same run, matches their names and SHA-256 values to the producers, and rejects missing, duplicate or unexpected members. Each of the four native Linux wheel jobs supplies one platform.

The macOS wheel comparison requires an independent build from a clean path with the same identified image and toolchain. Bindings compares the builds before installing the canonical wheel for replay and profiling. Candidate measurements compare the two revisions on the same runner with separate compiler outputs. Review timing warnings before accepting the candidate.

Assembly uploads the closed set and its manifest. The protected Sign job verifies that artifact and its eight files, then attests the manifest. The attestation binds the source, build and signer invocations, and recorded tag. The tag run retains the set and signature for 31 days.

The Assemble and Sign scope checks require `job.workflow_ref` to identify `meritt/gsx.rs/.github/workflows/ci.yml@refs/heads/main` and `job.workflow_sha` to supply its checkout commit. Missing or invalid fields fail the scope check. For release acceptance, retain both `definition` values from the actual run and match them to the certificate's `buildSignerDigest`. Match `buildConfigDigest` to the reviewed tag commit. GitHub documents both fields. The run supplies evidence for their actual values and certificate claims. [GitHub job context](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#job-context)

## Release

1. Align the workspace, npm and Python manifests and both Cargo lockfiles. Update the fuzz lockfile with `cargo update -p gsx-core --manifest-path fuzz/Cargo.toml`.
2. Download the `release-set` artifact from a successful main CI run, use its Swift ZIP to update the pin, and merge the pin to `main`.
3. On the reviewed main commit, push the annotated tag. The [Release workflow](.github/workflows/release.yml) builds and signs the eight archives in this run, delivers them in an immutable GitHub release, and then ships the verified npm tarball to GitHub Packages.

Replace `RUN_ID` with the successful main CI run used for the Swift pin.

```bash
pin_dir=$(mktemp -d)
gh run download RUN_ID --repo meritt/gsx.rs --name release-set --dir "$pin_dir"
cargo xtask pin "$pin_dir"
```

After merging the pin, record the annotated tag object and its peeled commit before pushing.

```bash
git tag -a vX.Y.Z -m "vX.Y.Z"
git rev-parse refs/tags/vX.Y.Z 'refs/tags/vX.Y.Z^{commit}'
git push origin vX.Y.Z
```

Ensure tag protection prevents ref updates and deletion before pushing. Match the local object and commit to the `Identity` log, the signed set's recorded tag and the final release attestation. A push payload containing the tag object binds that object directly. With a payload containing only the peeled commit, the workflow's evidence for the object begins at the first live `Identity` observation. Keep the push `after` value and tag protection settings with the release evidence.

Use **Re-run failed jobs** after a transient failure. GitHub retains the outputs of successful jobs in the same run. If `Bindings / Compare` reports different macOS build environments, choose **Re-run all jobs** on the same Release run while the signed set is still pending. This starts fresh macOS wheel builds in `Gates / Wheel` and `Gates / Rebuild`, then reruns their dependent checks, assembly and signing. Check the new attempt's `Bindings / Compare` line for the common environment and matching wheel digest.

If `Sign / Upload` fails after `release-signature` appears in the run's artifacts, choose **Re-run all jobs** on that run. `Identity` finds the existing signature ID, and publication verifies the signature and original set before changing the draft. A full rerun with an immutable release resumes its readback. On a Publish retry, the original signed set supplies the bytes for missing draft assets. Publish checks the draft and recorded tag, reads back the complete set and finalizes that release ID. If GitHub is still preparing its release attestation, rerun Immutability once it is available. Ship retries GitHub Packages from the verified immutable asset. A conflicting file, changed tag or unavailable original set stops publication.

### Owner-run registry shipments

After Immutability succeeds, use Bash, Python 3.10 or newer and a current GitHub CLI from the reviewed main checkout. Set `version` to the release version. The read-only command verifies the immutable release and tag, the GitHub release attestation, the signed manifest and the actual asset bytes. It obtains the manifest digest from the verified attestation and writes the flat package set under `release/`, with the signature alongside it.

```bash
version=X.Y.Z
release_root=$(mktemp -d)
manifest_sha256=$(python3 .github/ci/promotion.py verify-public "$version" "$release_root") &&
  release_dir="$release_root/release"
```

Proceed once verification succeeds. Use the existing credentials for each registry and retain the verified directory and digest. Preflight compares existing registry metadata and bytes, then prepares a private snapshot for any missing files. After an upload attempt, readback determines the result. If the registry takes time to expose an accepted upload, repeat `python3 xtask/publish.py readback CHANNEL "$release_dir" "$version" "$manifest_sha256"` with `npm`, `pypi` or `crate`. If a transient failure leaves files missing, rerun only that channel with the same verified directory and digest. Resolve conflicts before retrying.

#### npmjs

Publish the selected `@meritt/gsx-wasm` tarball with npm. Readback compares the version's `dist.integrity` and the downloaded tarball with the verified archive.

```bash
(
  snapshot=$(mktemp -d) || exit
  trap 'rm -rf -- "$snapshot"' EXIT
  pending=$(python3 xtask/publish.py preflight npm "$release_dir" "$version" \
    "$manifest_sha256" --snapshot "$snapshot") || exit
  if [ -n "$pending" ]; then
    command -v npm >/dev/null || exit
    npm publish "$snapshot/$pending" --access public --ignore-scripts --fetch-retries=0 \
      --registry=https://registry.npmjs.org --@meritt:registry=https://registry.npmjs.org || :
    python3 xtask/publish.py readback npm "$snapshot" "$version" "$manifest_sha256"
  fi
)
```

#### PyPI

Publish only the missing `gsx` wheels, even when the version already exists. Readback requires the five [release wheel platforms](xtask/wheel-platforms.txt), their registry SHA-256 values and the bytes served by PyPI. A different file at the same name or an extra distribution blocks the shipment.

```bash
(
  snapshot=$(mktemp -d) || exit
  trap 'rm -rf -- "$snapshot"' EXIT
  pending=$(python3 xtask/publish.py preflight pypi "$release_dir" "$version" \
    "$manifest_sha256" --snapshot "$snapshot") || exit
  if [ -n "$pending" ]; then
    command -v uv >/dev/null || exit
    wheels=()
    while IFS= read -r name; do
      wheels+=("$snapshot/$name")
    done <<< "$pending"
    uv publish --no-config --publish-url https://upload.pypi.org/legacy/ \
      --check-url https://pypi.org/simple/ "${wheels[@]}" || :
    python3 xtask/publish.py readback pypi "$snapshot" "$version" "$manifest_sha256"
  fi
)
```

#### crates.io

Build produces and verifies `gsx-core` with `cargo package -p gsx-core --locked`. The pinned Cargo CLI packages again during `cargo publish`. Use the [Cargo Registry Web API](https://doc.rust-lang.org/cargo/reference/registry-web-api.html#publish) to send the selected archive. The offline encoder checks the archived Cargo name and version, then appends the original `.crate` bytes to the metadata frame. The upload prompts for the existing crates.io publish token. Readback checks the exact version's sparse-index `cksum` and downloads the `.crate` from the registry CDN for byte comparison.

```bash
(
  snapshot=$(mktemp -d) || exit
  trap 'rm -rf -- "$snapshot"' EXIT
  pending=$(python3 xtask/publish.py preflight crate "$release_dir" "$version" \
    "$manifest_sha256" --snapshot "$snapshot") || exit
  if [ -n "$pending" ]; then
    command -v curl >/dev/null || exit
    set +x
    IFS= read -rs -p 'crates.io publish token: ' crate_token || exit
    printf '\n' >&2
    printf 'Authorization: %s\n' "$crate_token" |
      curl --disable --fail-with-body --silent --show-error --max-time 120 \
        --request PUT --user-agent 'gsx-release (https://github.com/meritt/gsx.rs)' \
        --header @- --header 'Content-Type: application/octet-stream' \
        --header 'Accept: application/json' --data-binary "@$snapshot/crate-request" \
        https://crates.io/api/v1/crates/new || :
    python3 xtask/publish.py readback crate "$snapshot" "$version" "$manifest_sha256"
  fi
)
```
