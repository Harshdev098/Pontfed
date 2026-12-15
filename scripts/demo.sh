#!/usr/bin/env bash
# Boots the local test federation, relay and operator, then runs one scenario
# with the Rust reference clients. EXPERIMENTAL. Test federation only.
#
#   scripts/demo.sh A    happy path: fiat paid, confirmed, ecash redeemed
#   scripts/demo.sh B    nobody pays: refund through the arbiter
#   scripts/demo.sh C    paid but never confirmed: dispute, arbiter rules Release
#
# Deadlines are flags (env). Defaults are the real ones; B and C need a real wait.
set -euo pipefail
cd "$(dirname "$0")/.."
SCENARIO="${1:-A}"
ACCEPT_SECS="${ACCEPT_SECS:-180}"; PAY_SECS="${PAY_SECS:-300}"; CONFIRM_SECS="${CONFIRM_SECS:-480}"
MARGIN="${TIMEOUT_MARGIN_SECS:-60}"
DATA="${PONTFED_DATA:-.pontfed}"
BIN=target/debug
cargo build -q -p devnet -p pontfed
rm -rf "$DATA" && mkdir -p "$DATA"
PIDS=(); trap 'kill "${PIDS[@]}" 2>/dev/null || true' EXIT
say() { printf '\n=== %s\n' "$*"; }

say "boot: local test federation (4 guardians, mint + escrow modules) and Nostr relay"
$BIN/pontfed-devnet --data "$DATA" > "$DATA/devnet.log" 2>&1 & PIDS+=($!)
for _ in $(seq 1 120); do [ -s "$DATA/invite.txt" ] && break; sleep 1; done
[ -s "$DATA/invite.txt" ] || { echo "devnet did not start"; tail "$DATA/devnet.log"; exit 1; }
P="$BIN/pontfed --data $DATA --allow-local-schema"
$P operator run > "$DATA/operator.log" 2>&1 & PIDS+=($!)
for _ in $(seq 1 60); do curl -sf http://127.0.0.1:7878/v1/info >/dev/null && break; sleep 1; done

say "agent announces pontmore/swap@1 and gets test ecash"
$P agent publish
$P faucet agent --sats 100000
AGENT=$($P id agent)

say "customer discovers the agent, validates the schema, gets a signed quote"
$P customer quote --agent "$AGENT" --sats 60000

say "customer proposes the swap (root event); agent verifies and accepts"
PROPOSED=$($P customer propose --accept-secs "$ACCEPT_SECS" --pay-secs "$PAY_SECS" --confirm-secs "$CONFIRM_SECS")
echo "$PROPOSED"
ROOT=$(echo "$PROPOSED" | awk '/^coordination/{print $2}')
$P agent accept "$ROOT"

say "agent locks the bitcoin in a Fedimint escrow; operator checks it and posts core/secure"
$P agent fund "$ROOT" --timeout-margin-secs "$MARGIN"

case "$SCENARIO" in
  A)
    say "customer checks the contract, sends (simulated) fiat"
    $P customer pay "$ROOT"
    say "agent confirms, authorises settlement, sends the release signature privately"
    $P agent confirm "$ROOT"
    say "customer redeems the ecash"
    $P customer redeem "$ROOT"
    FINAL=settled ;;
  B)
    say "customer never pays. After fiat_pay_by the agent authorises the refund"
    $P agent authorize-refund "$ROOT"
    say "after the contract timeout the agent engages the arbiter; the operator rules Refund"
    $P agent engage "$ROOT"
    say "agent claims the payout (amount minus the arbiter fee)"
    $P agent claim "$ROOT"
    FINAL=refunded ;;
  C)
    say "customer pays; the agent never confirms"
    $P customer pay "$ROOT"
    say "after fiat_confirm_by the customer opens a dispute and engages the arbiter"
    $P customer dispute "$ROOT"
    say "placeholder arbiter policy sees swap/fiat_sent and rules Release; customer claims"
    $P customer claim "$ROOT"
    FINAL=settled ;;
  *) echo "unknown scenario $SCENARIO"; exit 2 ;;
esac

say "the operator mirrors the final federation state into the chain"
$P chain "$ROOT" --wait "$FINAL" --timeout 90
say "balances"
$P balance agent; $P balance customer
sleep 8   # let the operator claim its arbiter fee
say "operator log"; grep '^\[operator\]' "$DATA/operator.log" || true
