# How pontfed fits together (EXPERIMENTAL)

## The people in a swap

* **Customer**: wants bitcoin, pays fiat. Fiat is simulated here.
* **Agent**: has bitcoin and takes fiat (think of a mobile-money agent). Not an AI agent:
  in Pontmore "agent" is any identity that offers a service.
* **Operator**: the escrow service. Third party, run by someone who earns the arbiter
  fee. It never holds user funds. It holds three keys: a Nostr *escrow* key (posts
  `core/secure`, `core/settle`, `core/refund`, signs quotes), a different Nostr
  *resolver* key (posts `core/resolve_dispute`), and a Fedimint *arbiter* key (settles
  disputes) plus a fee key.
* **Guardians**: run the federation. They only enforce the escrow module's contract
  rules and verify signatures. They are not arbiters and do not know about swaps.

## What runs where

| Thing | Who runs it | Needs a server? |
| --- | --- | --- |
| Federation with the escrow module | federation guardians | yes (Fedimint server software) |
| Nostr relay | anyone | yes, but any public relay works |
| **Operator** (`pontfed-operator`) | an escrow operator | yes: HTTP API + watcher |
| Web client (`web/`) | each customer and agent, in a browser | no: static files, GitHub Pages is fine |
| OpenAPI schema file | operator, or anyone | no: a pinned https URL, GitHub Pages is fine |

## Crates

| Crate | What it is | Who needs it |
| --- | --- | --- |
| `pontmore-core` | Pontmore only: build and parse the events, replay a chain, say what is valid. No network, no Fedimint. | everything; the web client has a TypeScript port |
| `nostr-io` | Talking to a relay: publish, fetch, the encrypted gift-wrap channel, key files. | operator, CLI |
| `escrow-adapter` | The only code that calls the Fedimint escrow client. Everything else sees plain strings and numbers. Also holds the check "does this contract match the agreement". | operator, CLI |
| `operator` | The escrow service as a library: HTTP API (quotes, register escrow), the watcher that mirrors the federation into the chain, the placeholder arbiter. Also builds the `pontfed-operator` binary. | **an operator runs only this binary** |
| `cli` (`pontfed`) | Reference customer and agent clients, the chain viewer, a smoke test. For developers and for the demo scripts. | developers; operators do not need it |
| `devnet` (`pontfed-devnet`) | A throwaway local federation (four guardians in one process) and relay. Test scaffolding only. | developers; never deployed |

Why `escrow-adapter` exists: Fedimint is pinned by git revision until v0.14.0 is
published. Keeping every call to its API in one crate makes that upgrade a one-crate
change and keeps the rest readable.

## Flow (happy path)

1. Operator publishes its descriptor (kind 30361) and serves the OpenAPI schema. Agent
   publishes its definition (kind 30360) pointing at that descriptor.
2. Customer finds the agent, checks the descriptor and schema, asks the operator for a
   signed quote, and posts the swap root (kind 7300). The exact private terms go to the
   agent and the operator in encrypted gift wraps; the root commits to their hashes.
3. Agent verifies everything and posts `core/accept`, then creates the escrow contract on
   the federation and registers it with the operator.
4. Operator checks the contract against the agreement and posts `core/secure`.
5. Customer checks the contract itself, sends fiat, posts `swap/fiat_sent`.
6. Agent posts `swap/fiat_confirmed` and `core/authorize_settlement`, then privately
   sends the release signature. Customer submits it to the federation and receives the
   ecash. Operator sees Released and posts `core/settle`.

Money moves only on the federation. The chain is a public mirror of it.

## Scripts

| Script | What it does |
| --- | --- |
| `scripts/smoke.sh` | Starts devnet, creates one contract and releases it with the module client alone. Proves the federation and the module work. |
| `scripts/demo.sh A\|B\|C` | Starts devnet and the operator, then runs one scenario with the reference clients: A happy path, B nobody pays, C dispute. |
| `scripts/interop.sh` | Runs the TypeScript customer against the Rust stack, to show the two implementations agree. |
| `scripts/record.py` | Records a command as an asciinema cast (real timing). |

## Why the repository is big

Fedimint itself is a large dependency tree, and the Rust crates compile it. Debug builds
are also much larger than release builds. The source you wrote or review is small:
`pontmore-core` (validator), `operator`, and `web/src`.
