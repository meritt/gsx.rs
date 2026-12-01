#!/usr/bin/env bash

fetch_verified() {
  local url=$1 digest=$2 dest=$3 attempt
  for attempt in 1 2 3 4 5; do
    if curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
      --connect-timeout 15 --max-time 60 --output "$dest" "$url"; then
      break
    fi
    if [[ "$attempt" == 5 ]]; then
      return 1
    fi
    sleep "$((attempt * 2))"
  done
  echo "$digest  $dest" | sha256sum -c -
}

setup_rust() {
  local channel
  channel=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
  [[ "$channel" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
  rustup toolchain install "$channel" --no-self-update --profile minimal "$@"
  export RUSTUP_TOOLCHAIN="$channel"
  [[ "$(rustc --version)" == "rustc $channel "* ]]
  if [[ -n "${GITHUB_ENV:-}" ]]; then
    printf 'RUSTUP_TOOLCHAIN=%s\n' "$channel" >> "$GITHUB_ENV"
  fi
}

wait_for_builds() {
  local pid status=0
  for pid in "$@"; do
    wait "$pid" || status=1
  done
  return "$status"
}

bench_binary() {
  local root=$1 target=$2 bench=$3
  (
    cd "$root" &&
      CARGO_TARGET_DIR="$target" cargo bench -p gsx-core --bench "$bench" --locked --no-run --message-format=json
  ) | jq -ser --arg bench "$bench" '
    [.[] | select(.reason == "compiler-artifact" and .target.name == $bench) | .executable | strings]
    | if length == 1 then .[0] else error("missing \($bench) benchmark binary") end'
}

package_upload_name() {
  if [[ $# != 1 || ! -f "$1" ]]; then
    echo 'Expected one package archive' >&2
    return 1
  fi
  printf 'name=%s\n' "${1##*/}" >> "$GITHUB_OUTPUT"
}
