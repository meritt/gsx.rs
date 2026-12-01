#!/usr/bin/env bash

fetch_verified() {
  local url=$1 digest=$2 dest=$3
  curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
    --retry 2 --connect-timeout 15 --max-time 120 --output "$dest" "$url"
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

sha256_of() {
  local digest
  digest=$(sha256sum "$1") || return
  printf '%s\n' "${digest%% *}"
}

package_upload_name() {
  if [[ $# != 1 || ! -f "$1" ]]; then
    echo 'Expected one package archive' >&2
    return 1
  fi
  printf 'name=%s\n' "${1##*/}" >> "$GITHUB_OUTPUT"
}
