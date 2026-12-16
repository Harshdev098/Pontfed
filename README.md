# pontfed

**EXPERIMENTAL. Test federations only. Fiat is simulated. No real money, no mainnet.**

A small, working demo of a fiat-for-bitcoin swap between two people, where the bitcoin
is ecash locked in a [Fedimint escrow](https://github.com/fedimint/fedimint-escrow)
contract and the swap is coordinated in public Nostr events
([Pontmore](https://github.com/pontmore/protocol)). It runs end to end on a local test
federation and shows three scenarios: happy path, no payment, dispute.

## What Pontmore is

A Nostr-native protocol family for agent identity, capability discovery, escrow
declaration, and reconstructing a bounded economic coordination (here, a swap) from
signed event chains. It **never holds money**. Its specs are PIPs; all are Draft or
experimental.

* **PIP-00** agent definition (kind 30360): "I support `pontmore/swap@1`", pointing at an escrow descriptor.
* **PIP-01** escrow descriptor (kind 30361): a compatibility label (`fedimint_escrow`, network `fedimint`, expiry, link to an OpenAPI schema). Not the contract.
* **PIP-02** coordination chains (kinds 7300 root, 7301 actions): one immutable root, then actions linked by `prev`. State is a replay; relay order and timestamps never decide order.
* **`pontmore/swap@1`** swap terms, two actions (`swap/fiat_sent`, `swap/fiat_confirmed`) and who may sign what.

A signed event proves authorship only: not availability, solvency or performance.

## What the escrow module is

Two parties lock ecash in a contract held by a federation. The federation checks only
the contract rules and BIP-340 signatures: it cannot judge a deal. The funder signs a
release and the recipient redeems it; or after a timeout either party can bring in an
arbiter, whose signed ruling writes a claim pool each key then claims; a silent arbiter
means a Refund fallback.

## How they connect

The federation is the source of truth for money. The Pontmore chain is a public mirror.
An **operator** publishes the escrow offer, checks contracts before posting
`core/secure`, watches the federation, mirrors final states into the chain, and acts as
arbiter. Mapping and consistency table: [docs/mapping.md](docs/mapping.md).

| Fedimint event | Pontmore action |
| --- | --- |
| Contract Active and conforming | `core/secure` (operator) |
| Funder release signature, sent privately | `core/authorize_settlement` (agent) |
| Contract Released | `core/settle` (operator) |
| Funder authorises refund, no fiat sent | `core/authorize_refund` (agent) |
| Contract Refunded | `core/refund` (operator) |
| Customer engages the arbiter | `core/open_dispute` (customer) |
| Arbiter rules Release or Refund | `core/resolve_dispute` (operator resolver key) |

Keys, signatures and payment details never appear in public events: they travel in
NIP-59 gift wraps.

See [docs/architecture.md](docs/architecture.md) for who the parties are and what each crate and script does.

## Layout

```
crates/pontmore-core   events, parsers, PIP-02 v2 + swap@1 chain validator (+ fixture tests)
crates/escrow-adapter  the only crate that touches the Fedimint escrow client API
crates/nostr-io        relay client, gift-wrapped private channel, key files
crates/operator        escrow service library + the `pontfed-operator` binary (the one thing an operator runs)
crates/cli             `pontfed`: customer, agent, operator, chain viewer, smoke test
crates/devnet          `pontfed-devnet`: 4 real guardians + a Nostr relay in one process
web/                   React + Tailwind client (TypeScript port of the validator and flows)
openapi/               fedimint-escrow-v1.0.0.yaml (hand-written, linted)
docs/                  PLAN.md, mapping.md, findings.md
scripts/               smoke.sh, demo.sh, interop.sh
```

Two crates beyond the requested four (`nostr-io`, `devnet`) keep server code out of the
client binary and the relay code shared; see PLAN.md.

## Run it

Needs Rust stable (>= 1.89), `protoc`, `clang`, `cmake`, `pkg-config`, `libssl-dev`.
The first build compiles Fedimint and takes a while.

```sh
scripts/smoke.sh      # M0: one contract, released with the module client alone
scripts/demo.sh A     # happy path (about a minute)
scripts/demo.sh B     # nobody pays: refund through the arbiter
scripts/demo.sh C     # paid, never confirmed: dispute, arbiter rules Release
```

B and C need a real wait for the contract timeout. Deadlines are flags (environment
variables), for a quick run:

```sh
ACCEPT_SECS=50 PAY_SECS=80 CONFIRM_SECS=100 TIMEOUT_MARGIN_SECS=0 scripts/demo.sh C
```

Defaults: root expires in 3 minutes, `fiat_pay_by` at 5, `fiat_confirm_by` at 8, contract
timeout `fiat_confirm_by` + 60 s, resolution period 600 s (the module minimum).

Look at any coordination with the chain viewer, which prints each event with its
validation result and the derived state beside the Fedimint contract status:

```sh
pontfed chain <coordination_id>
pontfed chain --file crates/pontmore-core/tests/fixtures/fork.json   # replay a saved chain
```

The local demo serves its schema over http and passes `--allow-local-schema`. PIP-01
requires an `https://` schema and forbids loopback fetches, so this is **non-conformant**
and says so loudly. For a public demo host the OpenAPI file at a pinned, versioned https
URL (for example a tagged raw GitHub URL) and pass `--schema-url`.

## What is simulated

Fiat: nothing is paid anywhere; `swap/fiat_sent` is a claim. Ecash comes from a test
faucet (the `dummy` module) and is then held as real mint notes. The arbiter policy is a
**labelled placeholder**: Release if the chain holds a valid `swap/fiat_sent`, else
Refund. A dishonest customer can always claim to have paid. It is not arbitration.

## What is still experimental

* All PIPs are Draft/Experimental; the demo is one implementation (two with the web client), with the specs' own caveat of no shared vectors yet. [docs/findings.md](docs/findings.md) lists 22 bugs, gaps and disagreements with exact quotes.
* The "federation" is four real `fedimint-server` guardians in one in-memory process with a stub Bitcoin backend, not devimint with bitcoind. It exercises the real consensus and the real escrow module.
* Fedimint is pinned by git revision (`Cargo.toml` `[workspace.dependencies]`; switching to v0.14.0 is one edit of that block). The module is pinned at `fedimint-escrow` e1e7bad.
* **Privacy:** v1 uses the default Fedimint client keys for the parties. The federation indexes contracts by key, so one key reused across escrows links them. A real client should use a fresh key per escrow (the module supports external keys via delegation).
* Registration with the operator is unauthenticated (see the OpenAPI file and findings C3).
* The Rust reference clients wait in-process for deadlines; nothing is persisted if you kill them mid-wait (the Fedimint client state is, in `.pontfed/`).

## Tested

* `cargo fmt`, `cargo clippy -D warnings`, `cargo test` (validator: 24 tests including the 11 fixtures; contract conformance check; quote signing).
* Scenarios A, B and C ran end to end on the local federation, each ending with a validated terminal chain, claim payouts received (B, C), and the chain and contract in sync.
* The TypeScript validator passes the same 11 fixtures (`npm test` in `web/`), and `scripts/interop.sh` runs the TypeScript customer against the live Rust stack: the Rust agent accepted and funded its proposal, the Rust operator secured it from the TS-made private terms, and the TS code replayed the chain and opened the Rust agent's gift wrap.
* **Not tested:** the web UI in a browser, and anything through the Fedimint web SDK (no escrow-enabled build was available). See [web/README.md](web/README.md).

## License

MIT. Guardian launch code follows `fedimint-testing` (MIT).
