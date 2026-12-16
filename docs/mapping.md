# Fedimint <-> Pontmore mapping (EXPERIMENTAL)

The federation is the source of truth for money. The chain is a public mirror.

| Fedimint event | Pontmore action | Posted by |
| --- | --- | --- |
| Contract Active and conforming | `core/secure`, evidence `fedimint:<federation_id>:<escrow_id>` | operator (escrow key) |
| Funder release signature (private) | `core/authorize_settlement` (before the signature is sent) | agent |
| Contract Released | `core/settle` | operator |
| Funder authorises refund (no fiat sent) | `core/authorize_refund` | agent |
| Contract Refunded | `core/refund` | operator |
| Customer engages the arbiter | `core/open_dispute` (before engaging) | customer |
| Arbiter rules Release or Refund | `core/resolve_dispute`, effect `authorize_settlement` / `authorize_refund` | operator (resolver key) |

Three keys at the operator: a Nostr escrow key, a different Nostr resolver key, and the
Fedimint arbiter key (plus an arbiter fee key).

## Chain state next to contract status (what `pontfed chain` prints)

| Chain | Contract | Meaning |
| --- | --- | --- |
| secured, fiat_sent, fiat_confirmed, settlement_authorized, refund_authorized | Active | money locked, in sync |
| refund_authorized, or disputed | Disputed | arbiter engaged, ruling pending |
| settled | Released | final, in sync |
| refunded | Refunded | final, in sync |
| anything non-final | Released / Refunded | chain behind: the operator mirrors it next |
| settled / refunded | not final | MISMATCH |

## Scenario chains

A: `core/accept, core/secure, swap/fiat_sent, swap/fiat_confirmed, core/authorize_settlement, core/settle`
B: `core/accept, core/secure, core/authorize_refund, core/refund` (contract: Active, Disputed, Refunded)
C: `core/accept, core/secure, swap/fiat_sent, core/open_dispute, core/resolve_dispute, core/settle`

## Timing

Wall-clock deadlines in the root (`expires_at < fiat_pay_by < fiat_confirm_by`) are
compared with event times. The contract `timeout` is `fiat_confirm_by` + a margin on the
federation clock, which moves in one-minute steps and lags wall time.
