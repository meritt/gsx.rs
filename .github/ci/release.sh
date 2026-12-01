#!/usr/bin/env bash
set -euo pipefail

repo=meritt/gsx.rs

fail() {
  echo "::error::$1" >&2
  exit 1
}

check_tag() {
  local object target status
  object=$(gh api "repos/$repo/git/ref/tags/$tag" --jq '.object | select(.type == "tag") | .sha')
  [[ -n "$object" ]] || fail "$tag is not an annotated tag"
  target=$(gh api "repos/$repo/git/tags/$object" --jq .object.sha)
  [[ "$target" == "$source" ]] || fail "$tag points at $target, expected $source"
  status=$(gh api "repos/$repo/compare/$source...main" --jq .status)
  [[ "$status" == ahead || "$status" == identical ]] || fail "$source is outside main"
}

download_set() {
  local run
  run=$(gh api --method GET "repos/$repo/actions/workflows/ci.yml/runs" \
    -f branch=main -f event=push -f head_sha="$source" -f status=success --jq '.workflow_runs[0].id // empty')
  [[ -n "$run" ]] || fail "CI has not succeeded on main for $source"
  echo "Release set from CI run $run"
  gh run download "$run" --repo "$repo" --name release-set --dir "$directory"
  python3 xtask/release.py verify "$directory" "${tag#v}" "$source"
}

download_release() {
  gh release download "$tag" --repo "$repo" --dir "$directory" \
    --pattern 'gsx-*' --pattern SHA256SUMS --pattern release-manifest.json
  python3 xtask/release.py verify "$directory" "${tag#v}" "$source"
}

check_assets() {
  local expected actual
  expected=$(cd "$directory" && sha256sum -- * | sed 's/^\([0-9a-f]*\)  /sha256:\1 /' | sort)
  actual=$(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[] | "\(.digest) \(.name)"' | sort)
  if [[ "$actual" != "$expected" ]]; then
    diff <(echo "$expected") <(echo "$actual") || true
    fail "$tag assets differ from the release set"
  fi
}

verify_release() {
  local attempt file
  for attempt in {1..30}; do
    if gh release verify "$tag" --repo "$repo"; then
      break
    fi
    [[ "$attempt" != 30 ]] || fail "GitHub has no valid attestation for $tag. Rerun the failed job."
    sleep 2
  done
  for file in "$directory"/*; do
    gh release verify-asset "$tag" "$file" --repo "$repo"
  done
}

publish() {
  check_tag
  download_set
  if ! gh release view "$tag" --repo "$repo" --json tagName > /dev/null 2>&1; then
    gh release create "$tag" --repo "$repo" --verify-tag --target "$source" --draft --title "$tag" --notes ''
  fi
  if [[ "$(gh release view "$tag" --repo "$repo" --json isDraft --jq .isDraft)" == true ]]; then
    gh release upload "$tag" --repo "$repo" --clobber "$directory"/*
    check_assets
    check_tag
    gh release edit "$tag" --repo "$repo" --draft=false --latest
  fi
  check_assets
  verify_release
}

ship() {
  download_release
  verify_release
  python3 xtask/publish.py ship "$directory" "${tag#v}"
}

tag=${GITHUB_REF#refs/tags/}
source=$GITHUB_SHA
directory=$2
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$tag is not a release tag"

case "$1" in
  publish) publish ;;
  ship) ship ;;
  *) exit 2 ;;
esac
