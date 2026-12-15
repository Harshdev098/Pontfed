#!/usr/bin/env bash
# Interop: the TypeScript customer against the Rust federation, relay, operator
# and agent. EXPERIMENTAL, test federation only. Needs `npm install` in web/.
set -euo pipefail
cd "$(dirname "$0")/.."
DATA="${PONTFED_DATA:-.pontfed}"
BIN=target/debug
cargo build -q -p devnet -p pontfed
rm -rf "$DATA" /tmp/pontfed-interop.json && mkdir -p "$DATA"
PIDS=()
trap 'kill "${PIDS[@]}" 2>/dev/null || true' EXIT
$BIN/pontfed-devnet --data "$DATA" > "$DATA/devnet.log" 2>&1 & PIDS+=($!)
for _ in $(seq 1 120); do [ -s "$DATA/invite.txt" ] && break; sleep 1; done
[ -s "$DATA/invite.txt" ] || { echo "devnet did not start"; exit 1; }
P="$BIN/pontfed --data $DATA --allow-local-schema"
$P operator run > "$DATA/operator.log" 2>&1 & PIDS+=($!)
for _ in $(seq 1 60); do curl -sf http://127.0.0.1:7878/v1/info >/dev/null && break; sleep 1; done
curl -sf http://127.0.0.1:7878/v1/info >/dev/null || { echo "operator did not start"; tail "$DATA/operator.log"; exit 1; }
$P agent publish
$P faucet agent --sats 100000
AGENT=$($P id agent)
export PONTFED_CUSTOMER_KEY=$(python3 -c "import secrets;print(secrets.token_hex(32))")
export PONTFED_INTEROP=1 PONTFED_OPERATOR=http://127.0.0.1:7878 PONTFED_RELAY="$(cat $DATA/relay.txt)" PONTFED_AGENT="$AGENT"
echo "--- stage 1: TypeScript customer proposes"
(cd web && PONTFED_STAGE=1 npx vitest run tests/interop.test.ts 2>&1 | grep -vE "^$|RUN|Duration|Start at")
ROOT=$(python3 -c "import json;print(json.load(open('/tmp/pontfed-interop.json'))['rootId'])")
echo "--- Rust agent verifies and accepts the TypeScript proposal"
$P agent accept "$ROOT"
echo "--- Rust agent locks bitcoin; operator checks it against the TypeScript-made private terms"
$P agent fund "$ROOT"
echo "--- stage 2: TypeScript replays the chain and opens the Rust agent's gift wrap"
(cd web && PONTFED_STAGE=2 npx vitest run tests/interop.test.ts 2>&1 | grep -vE "^$|RUN|Duration|Start at")
echo "--- Rust chain viewer, for comparison"
$P chain "$ROOT"
