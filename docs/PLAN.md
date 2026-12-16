# pontfed: plan (EXPERIMENTAL)

## Understanding

Two systems that never merge:

* **Fedimint escrow module** holds the money. It checks contract rules and BIP-340
  signatures against federation time. It knows nothing about the deal.
* **Pontmore** records who agreed to what, as signed Nostr events. It never holds
  money. State is a replay of the root (kind 7300) and `prev`-linked actions (7301).

`pontfed` connects them. The operator reads the federation and mirrors what it sees
into the chain. **The federation is the source of truth for money; the chain is a
public mirror.**

## Flows

### A. Happy path

```mermaid
sequenceDiagram
    participant C as Customer
    participant A as Agent
    participant O as Operator
    participant F as Federation
    C->>O: POST /v1/quotes
    O-->>C: quote bytes + signature
    C->>A: root 7300 (public)
    C->>A: private terms + quote (gift wrap)
    C->>O: private terms (gift wrap)
    A->>A: verify digests, quote, terms
    A->>C: core/accept
    A->>F: create_escrow
    A->>O: POST /v1/escrows
    O->>F: read contract, check it
    O->>C: core/secure
    A->>C: escrow id (gift wrap)
    C->>F: read contract, check it again
    C->>A: swap/fiat_sent
    A->>C: swap/fiat_confirmed, core/authorize_settlement
    A->>C: release signature (gift wrap)
    C->>F: resolve_escrow
    O->>F: sees Released
    O->>C: core/settle
```

### B. No payment, refund

```mermaid
sequenceDiagram
    participant A as Agent
    participant O as Operator
    participant F as Federation
    Note over A,F: secured, customer never pays
    Note over A: wait for fiat_pay_by
    A->>O: core/authorize_refund
    Note over A: wait for contract timeout
    A->>F: engage_arbiter
    O->>F: sees Disputed, chain has no swap/fiat_sent
    O->>F: submit ruling Refund
    A->>F: claim_payout (amount - arbiter fee)
    O->>F: sees Refunded
    O->>A: core/refund
```

### C. Dispute

```mermaid
sequenceDiagram
    participant C as Customer
    participant O as Operator
    participant F as Federation
    Note over C: paid, agent never confirms, wait for fiat_confirm_by
    C->>O: core/open_dispute
    C->>F: engage_arbiter (after contract timeout)
    O->>F: sees Disputed, chain has swap/fiat_sent (placeholder policy)
    O->>C: core/resolve_dispute authorize_settlement
    O->>F: submit ruling Release
    C->>F: claim_payout (amount - arbiter fee)
    O->>C: core/settle
```

## Assumptions

1. **Local federation.** Four real `fedimint-server` guardians in one process,
   in-memory, with the `mint`, `escrow` and `dummy` modules. No bitcoind: the dummy
   module is the faucet, and the money then lives in real mint ecash notes. This is
   not devimint.
2. **Local relay.** `nostr-relay-builder`, in the same process.
3. **One extra crate**, `devnet`, so server code stays out of the client binary.
4. **Client databases** use `fedimint-cursed-redb` (pure Rust, no RocksDB build).
5. The **descriptor publisher key is the `core/escrow` key**, and the schema says so.
6. The **quote commitment covers the quote bytes** (the bytes that are signed), not
   the signature.
7. The **private terms file cannot contain the root id** (the root commits to its
   digest). It carries a nonce; the gift wrap around it carries the root id.
8. The **customer also sends the private terms to the operator**. Without that the
   operator cannot check the recipient key.
9. **Contract timeout** = `fiat_confirm_by` + 60 s margin (flag).
10. The operator **never accepts one escrow id for two coordinations**.
11. **Action time is `created_at`**, as PIP-02 says, although the signer chooses it.
12. The demo **arbiter policy is a placeholder**: Release if the chain holds a valid
    `swap/fiat_sent`, else Refund.

## Open questions (details and proposed fixes in `findings.md`)

* How does a chain record a cooperative refund between `core/secure` and `fiat_pay_by`?
* How is a fork ever recovered, when no kernel action expresses it?
* How does a third party replay a chain after the descriptor is replaced on relays?
* May a dispute effect authorise settlement of a swap that was never secured?
  The demo says no.

## Milestones

M0 smoke, M1 `pontmore-core`, M2 operator, M3 scenario A, M4 scenarios B and C,
M5 polish. One commit each.

## Addendum: web client

After M3 the plan gained a browser client (`web/`: React, Tailwind, Nostr, the Fedimint
SDK) as the friendlier front end. It is a TypeScript port of the validator and the two
actor flows, checked against the Rust fixtures and against the live Rust stack
(`scripts/interop.sh`). The federation guardians and the operator stay Rust: guardians
are Fedimint server software, and the operator needs an HTTP server plus a Fedimint
client in a long-running process, which the browser SDK cannot be.
