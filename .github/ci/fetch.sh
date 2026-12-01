#!/usr/bin/env bash
set -euo pipefail

url=$1 digest=$2 dest=$3

for attempt in 1 2 3 4 5; do
  if curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
    --connect-timeout 15 --max-time 60 --output "$dest" "$url"; then
    echo "$digest  $dest" | sha256sum -c -
    exit
  fi
  sleep "$((attempt * 2))"
done
exit 1
