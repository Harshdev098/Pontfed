#!/usr/bin/env bash
# M0: boots the local test federation and relay, then runs `pontfed smoke`.
# EXPERIMENTAL. Test federation only.
set -euo pipefail
cd "$(dirname "$0")/.."
DATA="${PONTFED_DATA:-.pontfed}"
cargo build -q -p devnet -p pontfed
BIN=target/debug
rm -rf "$DATA" && mkdir -p "$DATA"
$BIN/pontfed-devnet --data "$DATA" > "$DATA/devnet.log" 2>&1 &
DEVNET=$!
trap 'kill $DEVNET 2>/dev/null || true' EXIT
for _ in $(seq 1 120); do [ -s "$DATA/invite.txt" ] && break; sleep 1; done
[ -s "$DATA/invite.txt" ] || { echo "devnet did not start, see $DATA/devnet.log"; exit 1; }
$BIN/pontfed --data "$DATA" smoke
