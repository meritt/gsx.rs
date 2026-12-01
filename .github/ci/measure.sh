#!/usr/bin/env bash
set -euo pipefail

source .github/ci/tools.sh

compile_native() {
  local tree=$1 side=$2 binary
  binary=$(CARGO_BUILD_JOBS=2 bench_binary "$tree" "$RUNNER_TEMP/native-$side" parse)
  cp "$binary" "$stage/$side/parse"
}

native() {
  rm -rf "$baseline/crates/gsx-core/benches/parse"
  cp -R crates/gsx-core/benches/parse "$baseline/crates/gsx-core/benches/"
  cp crates/gsx-core/benches/parse.rs "$baseline/crates/gsx-core/benches/parse.rs"
  cp crates/gsx-core/tests/support/bench.rs "$baseline/crates/gsx-core/tests/support/bench.rs"
  cp testdata/bench/{cases.json,typical.jsonl} "$baseline/testdata/bench/"
  compile_native "$baseline" base &
  local base_pid=$!
  compile_native "$PWD" candidate &
  wait_for_builds "$base_pid" "$!"
}

record_archive() {
  local source=$1 file=$2 record=$3
  local digest
  digest=$(sha256_of "$file")
  jq -n --arg sourceCommit "$source" --arg archive "${file##*/}" --arg sha256 "$digest" \
    '$ARGS.named' > "$record"
}

install_npm() {
  local side=$1 source=$2 archive=$3
  local dir="$stage/$side"
  record_archive "$source" "$archive" "$out/$side/npm.json"
  jq --arg tarball "$archive" '. + {tarball: $tarball}' "$out/$side/npm.json" > "$dir/artifact.json"
  mkdir "$dir/consumer"
  (
    cd "$dir/consumer"
    printf '%s\n' '{"private":true,"type":"module"}' > package.json
    pnpm add --offline --ignore-scripts "$archive"
  )
}

wasm() {
  local candidate=$1
  (
    cd "$baseline"
    CARGO_TARGET_DIR="$RUNNER_TEMP/wasm-base" cargo xtask wasm
    cd packages/npm/dist
    pnpm pack --pack-destination "$stage/base/npm"
  )
  install_npm base "$baseline_sha" "$stage/base/npm/"*.tgz
  install_npm candidate "$source_sha" "$candidate"
}

install_swift() {
  local tree=$1 zip=$2 dir=$3
  "$GSX_PYTHON" xtask/package.py stage-swift-consumer "$tree" "$zip" "$dir" packages/swift/Replay/Bench.swift
  local swift_build=(build --package-path "$dir/app" --configuration release --jobs "${CARGO_BUILD_JOBS:-2}" -debug-info-format none)
  swift "${swift_build[@]}"
  cp "$(swift "${swift_build[@]}" --show-bin-path)/App" "$dir/swift-bench"
}

install_python() {
  local wheel=$1 dir=$2
  "$GSX_PYTHON" -m venv --without-pip "$dir/venv"
  "$GSX_PYTHON" -m pip --python "$dir/venv/bin/python" install \
    --quiet --no-index --no-deps --no-cache-dir --disable-pip-version-check "$wheel"
}

install_macos() {
  local side=$1 tree=$2 source=$3 zip=$4 wheel=$5
  local dir="$stage/$side"
  local zip_sha wheel_sha
  record_archive "$source" "$zip" "$out/$side/swift.json"
  record_archive "$source" "$wheel" "$out/$side/python.json"
  zip_sha=$(jq -er .sha256 "$out/$side/swift.json")
  wheel_sha=$(jq -er .sha256 "$out/$side/python.json")
  [[ "$(swift package compute-checksum "$zip")" == "$zip_sha" ]]
  install_swift "$tree" "$zip" "$dir"
  [[ "$(sha256_of "$dir/gsx/GSXFFI.xcframework.zip")" == "$zip_sha" ]]
  install_python "$wheel" "$dir"
  [[ "$(sha256_of "$wheel")" == "$wheel_sha" ]]
}

compile_wire_profile() {
  local compiler=$1 dir=$2 host=$3 build core dependency directories
  build="$compiler/$host/release"
  core=$(find "$build" -name 'libgsx_core-*.rlib')
  if [[ ! -f "$core" ]]; then
    printf 'Expected one release gsx-core rlib under %s\n' "$build" >&2
    return 1
  fi
  local roots=("$build") search=()
  if [[ -d "$compiler/release" ]]; then roots+=("$compiler/release"); fi
  directories=$(find "${roots[@]}" \( -name '*.rlib' -o -name '*.dylib' \) -exec dirname {} \; | sort -u)
  while IFS= read -r dependency; do
    search+=(-L "dependency=$dependency")
  done <<< "$directories"
  rustc --target "$host" --edition 2024 -O -C lto -C codegen-units=1 \
    --extern "gsx_core=$core" "${search[@]}" crates/gsx-core/benches/parse/wire_profile.rs -o "$dir/wire-bench"
}

prepare_macos() {
  local side=$1 tree=$2 source=$3 zip=$4 wheel=$5
  local dir="$stage/$side" compiler="$RUNNER_TEMP/macos-$side" host
  host=$(rustc --print host-tuple)
  if [[ "$side" == base ]]; then
    (
      cd "$tree"
      export CARGO_TARGET_DIR="$compiler"
      mkdir "$dir/swift" "$dir/python"
      (cargo xtask xcframework && cd packages/swift && zip -q -X -r "$dir/swift/baseline-xcframework.zip" GSXFFI.xcframework)
      cargo xtask wheel
      cp packages/python/dist/*.whl "$dir/python/"
    )
    zip="$dir/swift/baseline-xcframework.zip"
    wheel=$(printf '%s\n' "$dir/python/"*.whl)
  else
    CARGO_TARGET_DIR="$compiler" cargo build -p gsx-core --release --locked --target "$host"
  fi
  install_macos "$side" "$tree" "$source" "$zip" "$wheel"
  compile_wire_profile "$compiler" "$dir" "$host"
}

compile_swift_allocations() {
  xcrun clang -Wall -Wextra -Werror -O2 -dynamiclib packages/swift/Replay/allocations.c -o "$1/swift-allocations.dylib"
}

macos() {
  CARGO_BUILD_JOBS=1 prepare_macos base "$baseline" "$baseline_sha" "" "" &
  local base_pid=$!
  CARGO_BUILD_JOBS=2 prepare_macos candidate "$PWD" "$source_sha" "$1" "$2" &
  wait_for_builds "$base_pid" "$!"
  compile_swift_allocations "$stage"
  node packages/npm/test/bench.mjs --binding-inputs > "$stage/inputs.json"
  (cd "$stage" && sha256sum inputs.json) > "$out/inputs.sha256"
}

benchmark() {
  local kind=$1 phase=$2 run=$3 side=$4 source=$5
  local report="$out/$run" dir="$stage/$side"
  local started=$SECONDS
  if [[ "$kind" == native ]]; then
    local rows=typical:wire-parse,typical:wire-serialize,typical:wire-project-x
    rows+=,definition-references:wire-serialize,url-4000:project-uncut,url-4000:project-fit,url-4000:wire-project-fit
    local retention=0
    if [[ "$phase" == extra ]]; then
      retention=1
      rows=typical-batch:parse,typical:parse,typical:serialize,typical:project-x
      rows+=,definition-references:parse,definition-references:serialize
      rows+=,definition-references:wire-parse,definition-references:wire-document-json
      rows+=,publication:project-x,publication:project-all,publication:wire-project-x
      rows+=,url-16:measure-x-full,url-4000:measure-x-full
      rows+=,thread-80-20:project-x,thread-320-2000:project-x,thread-320-80:project-x
      rows+=,thread-320-20:project-x,thread-320-20:wire-project-x
    fi
    GSX_PROFILE_RETENTION="$retention" GSX_PROFILE_ROWS="$rows" "$dir/parse" --profile-operations "$source" "$report.json"
    if [[ "$phase" == repeat ]]; then
      for _ in {1..25}; do
        "$dir/parse" --profile-binding-cold
      done > "$report.cold.jsonl"
    fi
  elif [[ "$kind" == wasm ]]; then
    local options=("--binding-rows=typical-parse,typical-serialize,typical-project,references-serialize,url-fit")
    if [[ "$phase" == extra ]]; then
      options=(--binding-extra "--binding-rows=references-parse,publication,thread-80-parts")
    fi
    node packages/npm/test/bench.mjs \
      "$dir/consumer/node_modules/@meritt/gsx-wasm/gsx.js" "$report.json" \
      --binding-artifact "$dir/artifact.json" --binding-profile "${options[@]}"
  else
    python3 .github/ci/measure.py macos-side "$stage" "$out/$side" "$side"
  fi
  printf '%s\t%s\t%s\n' "$run" "$source" "$((SECONDS - started))" >> "$out/elapsed.tsv"
}

main() {
  local kind=$1
  shift
  local source_sha baseline baseline_sha stage out
  source_sha=$(git rev-parse HEAD)
  baseline=$(cd baseline && pwd)
  baseline_sha=$(git -C "$baseline" rev-parse HEAD)
  [[ "$source_sha" == "$GITHUB_SHA" && "$baseline_sha" == "$PERFORMANCE_BASELINE" ]]
  out="$RUNNER_TEMP/measurements"
  stage="$RUNNER_TEMP/profiling"
  mkdir "$out" "$stage"
  mkdir "$out/base" "$out/candidate" "$stage/base" "$stage/candidate"
  {
    printf 'source=%s\nbaseline=%s\nimage=%s\nimageVersion=%s\n' \
      "$source_sha" "$baseline_sha" "${ImageOS:-local}" "${ImageVersion:-local}"
    uname -srm
    rustc -Vv
    cargo -V
    case "$kind" in
      wasm) node --version; pnpm --version; "$WASM_OPT" --version; "$WASM_BINDGEN" --version ;;
      macos) sw_vers; node -p 'require("node:os").cpus()[0]?.model ?? process.arch'
             xcodebuild -version; swift --version
             xcrun --show-sdk-version; "$GSX_PYTHON" -VV; node --version ;;
    esac
  } > "$out/environment.txt"
  sha256sum testdata/bench/{cases.json,typical.jsonl} > "$out/fixtures.sha256"
  local started=$SECONDS
  "$kind" "$@"
  printf 'prepare\t%s\t%s\n' "$source_sha" "$((SECONDS - started))" >> "$out/elapsed.tsv"

  local index=0 side source
  if [[ "$kind" != macos ]]; then
    for side in base candidate candidate base; do
      index=$((index + 1))
      source=$source_sha
      if [[ "$side" == base ]]; then source=$baseline_sha; fi
      benchmark "$kind" repeat "$index-$side" "$side" "$source"
    done
  fi
  benchmark "$kind" extra extra-base base "$baseline_sha"
  benchmark "$kind" extra extra-candidate candidate "$source_sha"
  python3 .github/ci/measure.py "$kind" "$out" "$baseline_sha" "$source_sha"

  if [[ "$kind" == native ]]; then
    CARGO_TARGET_DIR="$RUNNER_TEMP/native-candidate" cargo test-scaling | tee "$out/scaling.log"
  fi
}

binding_smoke() {
  local product=$1 archive=$2 dir="$RUNNER_TEMP/binding-smoke"
  local GSX_PYTHON=${GSX_PYTHON:-python3}
  mkdir "$dir"
  case "$product" in
    swift) install_swift "$PWD" "$archive" "$dir"; compile_swift_allocations "$dir" ;;
    python) install_python "$archive" "$dir" ;;
    *) return 1 ;;
  esac
  "$GSX_PYTHON" .github/ci/measure.py binding-smoke "$product" "$dir"
}

if [[ "$1" == binding-smoke ]]; then
  shift
  binding_smoke "$@"
else
  main "$@"
fi
