# pontfed web client (EXPERIMENTAL)

React + Tailwind client for the Pontmore + Fedimint escrow demo. Test federations only,
fiat is simulated. It is the TypeScript counterpart of the Rust reference clients: a
customer panel, an agent panel, and a live chain viewer that shows every event with its
validation result beside the Fedimint contract.

```sh
npm install
npm test          # TypeScript validator against the 11 fixtures signed by the Rust library
npm run build     # typecheck + production build
npm run dev
```

**Look around without a federation:** open `/?preview=customer&step=3` or `/?preview=agent&step=4` (steps 0 to 6). This renders the real UI on canned data (real signed events from the test fixtures); nothing is sent anywhere.

## What it needs

1. **The services**, which are not browser code: the local test federation, relay and
   operator. Start them with `scripts/demo.sh` (leave it running), or run
   `pontfed-devnet` and `pontfed operator run --allow-local-schema` from the repo root.
   The operator allows cross-origin calls from any origin (test service).
2. **An escrow-enabled Fedimint web SDK.** The client targets the SDK API of your
   source tree (`initialize`, `joinFederation(invite, recover?, walletId?)`, `openWallet`,
   `hasWallet`, `listClients`, `wallet.balance.getBalance()`, and `wallet.escrow`, an
   `EscrowService`). The stock `@fedimint/core-web` 0.1.3 on npm has none of that, so
   install your build in its place (`npm link`, a `file:` dependency, or your registry).
   `src/lib/sdk.ts` is the only file that imports the SDK; `src/lib/escrow.ts` is the
   only file that knows the escrow service's shape.
3. **One role per browser profile.** The SDK keeps one wallet seed per browser storage,
   so run the customer and the agent in separate profiles (or private windows). Each
   role also has its own Nostr key in local storage (test keys only).

## Flow

Agent: *Publish* → (give the customer the printed public key) → customer: *Discover and
quote* → *Propose* → agent: *Verify and accept* → *Lock bitcoin* → customer: *Check
contract and pay* → agent: *Confirm fiat and release* → customer: *Redeem ecash*.
Failure paths: *Authorise refund*, *Engage arbiter*, *Dispute*, *Claim payout*.

## Verified, and not

Verified: the validator (same fixtures as Rust), discovery with schema validation,
quote signature checking, root and commitment construction, gift wraps in both
directions, all against the live Rust stack (`scripts/interop.sh`); typecheck and build.

**Not verified:** the React UI in a browser, and every call through the Fedimint SDK.
The adapter was written from the `EscrowService` source and the module's serde types
(amounts are msat numbers, durations `{secs, nanos}`, outcomes bare variant names).
Check these first if something misbehaves: the `createContract` parameter types
(`timeout`, `resolutionPeriod`), the shape of the `subscribe*` callbacks and what
`rpcStream` returns, and whether `wallet.escrow` is the accessor.

Not included: a test faucet (the dummy module is not in the SDK; fund the agent wallet
with ecash) and fee quotes (`get_creation_fee_quote` is not exposed by `EscrowService`).
