#!/usr/bin/env bash
set -euo pipefail

source .github/ci/tools.sh

sudo apt-get update -qq
sudo apt-get install --yes --no-install-recommends 'valgrind=1:3.26.0-0ubuntu1'
valgrind --version

tools="$RUNNER_TEMP/instructions"
mkdir "$tools"
version=$(cargo pkgid --locked -p gungraun)
version=${version##*@}
if [[ "$version" != 0.20.0 ]]; then
  echo "::error::Verify and pin the gungraun-runner $version release archive"
  exit 1
fi
fetch_verified 'https://github.com/gungraun/gungraun/releases/download/v0.20.0/gungraun-runner-v0.20.0-x86_64-unknown-linux-gnu.tar.gz' \
  b3b39d4243e43597512a1f79016a1f38cbf90e5869c0c2535fe4097c69ed91aa "$tools/gungraun.tar.gz"
tar -xzf "$tools/gungraun.tar.gz" -C "$tools"
GUNGRAUN_RUNNER=$(find "$tools" -type f -name gungraun-runner)
[[ -x "$GUNGRAUN_RUNNER" ]]
export GUNGRAUN_RUNNER GUNGRAUN_HOME="$tools/results" NO_COLOR=1

baseline=$(cd baseline && pwd)
source_sha=$(git rev-parse HEAD)
[[ "$source_sha" == "$GITHUB_SHA" ]]
baseline_sha=$(git -C "$baseline" rev-parse HEAD)
[[ "$baseline_sha" == "$PERFORMANCE_BASELINE" ]]
printf 'Instruction baseline %s, candidate %s\n' "$baseline_sha" "$source_sha"
bench_binary "$baseline" "$tools/compiled-base" instructions > "$tools/base-binary" &
base_pid=$!
bench_binary "$PWD" "$tools/compiled-candidate" instructions > "$tools/candidate-binary" &
wait_for_builds "$base_pid" "$!"
base_binary=$(< "$tools/base-binary")
candidate_binary=$(< "$tools/candidate-binary")
"$base_binary" --bench --workspace-root="$baseline" --save-baseline=base
"$candidate_binary" --bench --workspace-root="$PWD" --save-baseline=candidate
status=0
"$candidate_binary" --bench --workspace-root="$PWD" --load-baseline=candidate --baseline=base \
  --callgrind-limits=ir=1% > "$tools/compare.log" 2>&1 || status=$?
cat "$tools/compare.log"
if [[ "$status" != 0 && "$status" != 3 ]]; then
  exit "$status"
fi
if [[ "$status" == 3 ]]; then
  grep -Eq '^Gungraun result: Regressed\. [0-9]+ without regressions; [1-9][0-9]* regressed; [0-9]+ filtered; [1-9][0-9]* benchmarks finished' "$tools/compare.log"
  grep -q '^Regressions:' "$tools/compare.log"
  {
    printf '### Instruction growth above 1%%\n\n'
    printf '%s\n' '```text'
    sed -n '/^Regressions:/,/^Gungraun result:/p' "$tools/compare.log"
    printf '%s\n' '```'
  } >> "$GITHUB_STEP_SUMMARY"
  echo "::warning title=Instructions::Instruction count growth above 1%"
else
  grep -Eq '^Gungraun result: Ok\. [1-9][0-9]* without regressions; 0 regressed; [0-9]+ filtered; [1-9][0-9]* benchmarks finished' "$tools/compare.log"
fi
