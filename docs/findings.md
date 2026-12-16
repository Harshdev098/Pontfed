# Findings (EXPERIMENTAL)

Bugs, ambiguities and disagreements found while building the demo. Nothing in the
module or the PIPs was patched. Each item has the exact quote, the problem, a
proposed fix, and what the demo does meanwhile. Source files: the PIPs and
`profiles/swap-v1.md` of `pontmore/protocol` (83028e8) and `fedimint/fedimint-escrow`
(e1e7bad).

## A. Specification

### A1. The private payload must name the root, but the root commits to the payload
`profiles/swap-v1.md`, Private Boundary: "The corresponding private payload MUST
identify `pontmore/swap@1`, the coordination root, its intended participants, and its
commitment scheme."

The root id is the hash of the root event, which contains the digest of the private
terms. Bytes that contain the root id cannot be committed to by the root. This cannot
be satisfied.
**Fix:** the committed bytes identify profile, participants and scheme; the
coordination id travels in the envelope around them.
**Demo:** exactly that (`nostr-io/src/private.rs`). The committed terms carry a nonce.

### A2. A pinned descriptor revision can disappear from relays
PIP-02: "one exact-event `e` tag for the accepted escrow descriptor revision". PIP-01:
"The publisher renews or changes a descriptor by republishing the addressable event."

Relays keep only the newest event at an address, so after any republish the revision a
root pins is unfetchable and nobody can replay or validate that coordination.
**Fix:** commit a digest of the descriptor in the root and require it to be carried
privately or archived, or give revisions a non-replaceable kind.
**Demo:** the operator never republishes without need (`descriptor.json` cache), and
`chain` reports a vanished revision explicitly.

### A3. Forks have no recovery action, and can be created after the fact
PIP-02, Fork Handling: "If two otherwise valid actions reference the same predecessor,
the coordination is forked." and "recover only through the bound escrow or resolver
authority under the accepted service and profile rules".

No kernel action expresses recovery. And the rule is retroactive: after `core/settle`,
a participant can sign any action that was valid at an earlier tip with that tip as
`prev`, which makes a settled history forked. Two valid actions racing at one tip
(say `swap/fiat_sent` and `core/open_dispute`) freeze the swap for good.
**Fix:** define `core/recover` by the escrow or resolver naming the surviving branch,
and judge a sibling only if it was published before its successor was accepted, or
say that a terminal state is never forked.
**Demo:** the validator follows the letter (fork test). The operator posts at most one
action per tip and re-sends the same event on relay lag (`operator/src/store.rs`).

### A4. No cooperative refund between `core/secure` and `fiat_pay_by`
`profiles/swap-v1.md`: `core/cancel` is allowed by "Either application participant"
"After acceptance but before `core/secure`". Module docs: "The funder release and the
recipient refund are not limited by time."

Fedimint lets the recipient sign a refund any time before the arbiter is engaged. The
profile has no way to record it: `core/cancel` is closed after `core/secure`, and
`core/refund` needs `core/authorize_refund`, which needs `fiat_pay_by` to have passed.
Also, `core/cancel` after acceptance leaves a funded contract on the federation with a
terminal chain, so the operator can never post `core/refund`.
**Fix:** allow `core/cancel` after `core/secure` when the escrow authority later
confirms a refund, or add a cooperative-refund gate.
**Demo:** no cooperative refund is offered.

### A5. Unilateral refund does not map one to one
`profiles/swap-v1.md`: `core/authorize_refund` by the "Bitcoin provider" when
"Secured; `fiat_pay_by` elapsed with no valid `swap/fiat_sent`". Module docs:
"`timeout` - unix time. Before it only the funder's release works, after it a party can
bring in the arbiter."

The funder alone cannot refund before the contract `timeout`, and a refund by ruling
costs the arbiter fee.
**Demo (scenario B):** `authorize_refund` after `fiat_pay_by`, wait for the timeout,
`engage_arbiter`, the operator rules Refund, the agent claims `amount - arbiter_fee`,
the operator posts `core/refund`. Without a participant-posted `core/open_dispute` the
chain has no `core/resolve_dispute`; the already-authorised refund is what lets the
operator rule.

### A6. When may a dispute be opened?
`profiles/swap-v1.md`: "Either participant may open a dispute after `fiat_confirm_by`".
Authorization table: `core/open_dispute` by "Either application participant" when
"Accepted and no terminal outcome".

Prose and table disagree. **Demo:** follows the table (any time after acceptance).

### A7. A dispute effect can authorise money that was never secured
PIP-02 invariants: "no `core/authorize_settlement` before `core/secure`" and "no
`core/settle` before `core/authorize_settlement` or a valid dispute-resolution effect
of `authorize_settlement`".

A dispute opened right after acceptance and resolved with `authorize_settlement` allows
`core/settle` without `core/secure` ever happening.
**Fix:** a resolution effect that authorises money requires `core/secure`.
**Demo:** stricter, rejected (test `a_dispute_cannot_authorise_money_that_was_never_secured`).

### A8. Deadlines are judged on a clock the signer chooses
PIP-02: "Its signer identifies the actor. Its event `created_at` is the action time."
Profile: "`fiat_pay_by`: Unix timestamp by which `swap/fiat_sent` may be recorded".

A customer can back-date `swap/fiat_sent`; an agent can back-date `swap/fiat_confirmed`.
Combined with A3, a back-dated sibling at the same `prev` freezes the swap.
**Fix:** let the escrow authority (or relays) attest first-seen time, or enforce
deadlines through the escrow service.
**Demo:** follows the spec. The placeholder arbiter does not repair this.

### A9. A ruling cannot be recorded if nobody opened a dispute
Fedimint lets either party engage the arbiter without any Pontmore action. If the chain
is, say, `fiat_sent`, a ruling of Release has no gate that lets `core/settle` follow.
**Fix:** let the resolver record a ruling for a federation-side dispute, or require
`core/open_dispute` before an escrow service may accept `engage_arbiter`.
**Demo:** the operator waits and posts nothing ("waiting for core/open_dispute").

### A10. A dispute can be reopened after the money moved
`core/open_dispute` is allowed in any non-terminal state, so a party can freeze mirroring
after the federation already released. **Demo:** the operator closes it with the
matching effect (`authorize_settlement` for Released) and then posts `core/settle`.

### A11. The quote commitment is ambiguous
`profiles/swap-v1.md`: `quote` "commits to the exact bytes of the signed, expiring
quote". Signed quote could mean the quote bytes or quote plus signature.
**Demo:** the quote bytes (what is signed); the signature travels beside them.

### A12. Prompt versus PIP-01 on network tags
The task says to reject a descriptor whose network tags disagree with `content.networks`.
PIP-01: "Each value in `content.networks` SHOULD also appear as a repeated `t` tag" and
"Clients MUST reject a descriptor when its `pontmore-network:` tags claim values absent
from `content.networks`". **Demo:** follows PIP-01 (extra tag rejected, missing tag
tolerated).

## B. Fedimint escrow module

### B1. The server never checks that a contract names its own federation
`escrow-server/src/lib.rs`, `process_output`: `validate_contract_fields` and
`verify_contract_hash` only use `contract.federation_id` as given. The "A contract is
rejected if" list in the module docs has no federation check. Signatures commit to the
id inside the contract, so the replay protection they are meant to give depends on it.
**Fix:** reject `contract.federation_id != self.federation_id`.
**Demo:** the operator and the customer both check it.

### B2. "Full amount" is before mint fees
Docs: "recipient gets the full amount" and the fee table lists release, refund and claim
as "none". True for the escrow module, but the new notes pay mint fees. Observed in the
smoke test: 60000 sat released, 59994.238 sat in the recipient's wallet; creation cost
2.560 sat in total on top of the amount. **Demo:** prints both.

### B3. `Released` is reported before the notes are spendable
`subscribe_escrow_resolution` yields `Released` when the transaction is accepted
(`escrow-client/src/lib.rs`); the module's own tests call `wait_for_balance` afterwards.
**Demo:** the adapter waits for the balance.

### B4. Small documentation drift
Docs list "the amount is zero"; code uses `MIN_ESCROW_AMOUNT` (1000 msat). The
`AmountBelowCreationFee` check in `process_output` is undocumented.

## C. Task description and tooling

### C1. The operator cannot know the customer's recipient key
The task says the operator checks "Recipient key is the customer's key from the private
terms", but `POST /v1/escrows` carries only `coordination_id` and `escrow_id`.
**Demo:** the customer also gift-wraps the private terms to the operator, which checks
them against `commitments.private_terms`.

### C2. One contract could secure two coordinations
The task's checklist does not stop an agent registering the same Active contract for a
second swap with the same customer key and amount. **Demo:** the operator refuses an
escrow id it already used.

### C3. Registration is unauthenticated
Stated in the OpenAPI file. It cannot move money, but anyone who knows a coordination id
can register a conforming escrow first. The customer therefore checks the contract
itself before paying. **Fix:** require a signature by the agent's Nostr key.

### C4. Contract timeout equal to `fiat_confirm_by` leaves no margin
Module docs: "never rely on it after the timeout". A release sent at the last moment is
already useless. **Demo:** `--timeout-margin-secs`, default 60.

### C5. The `nostr` library drops self-tags
`EventBuilder` silently removes a `p` tag naming the signer unless told otherwise, which
would delete the proposer's role from a root. `allow_self_tagging()` is required.

### C6. The Fedimint web SDK on npm has no escrow, and a different API
`@fedimint/core-web` 0.1.3 contains no escrow module in its WASM and exposes
`WalletDirector.createWallet`, not the `joinFederation` / `openWallet` API of the source
the web client targets. The attached `EscrowService` also omits `federation_unix_time`
and `get_creation_fee_quote`, which `handle_rpc` offers, so a web client cannot show a
fee quote or wait on federation time (it retries `engage_arbiter` instead).
