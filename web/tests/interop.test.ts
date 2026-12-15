/**
 * Interop with the Rust stack (federation, relay, operator, agent CLI).
 * Skipped unless PONTFED_INTEROP is set; driven by scripts/interop.sh, which
 * runs the Rust steps between the two stages.
 *
 * Stage 1: the TypeScript customer discovers the agent, verifies the quote and
 * posts a root plus gift-wrapped private terms. The Rust agent must accept it.
 * Stage 2: the TypeScript viewer replays the chain the Rust agent and operator
 * built on top, and reads the Rust agent's gift-wrapped escrow id.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { bytesToHex } from '@noble/hashes/utils';
import { generateSecretKey, getPublicKey } from 'nostr-tools';
import { secp256k1 } from '@noble/curves/secp256k1';
import { beforeAll, describe, expect, it } from 'vitest';
import { NostrService } from '../src/lib/nostr';
import { OperatorClient } from '../src/lib/operator';
import { receivePrivate } from '../src/lib/private';
import { stateLabel, validateBundle } from '../src/lib/pontmore';
import type { EscrowBackend } from '../src/lib/escrow';
import { quote, propose } from '../src/services/customer';
import { securedEscrow, type Session } from '../src/services/session';

const env = process.env;
const run = env.PONTFED_INTEROP ? describe : describe.skip;

// minimal in-memory localStorage for the Node run
const memory = new Map<string, string>();
Object.assign(globalThis, {
    localStorage: {
        getItem: (k: string) => memory.get(k) ?? null,
        setItem: (k: string, v: string) => void memory.set(k, v),
        removeItem: (k: string) => void memory.delete(k),
    },
});

// the same customer key in both stages, so stage 2 can open what the agent sent
const secretKey = env.PONTFED_CUSTOMER_KEY ? Uint8Array.from(Buffer.from(env.PONTFED_CUSTOMER_KEY, 'hex')) : generateSecretKey();
const state = env.PONTFED_STATE ?? '/tmp/pontfed-interop.json';

run('TypeScript client against the Rust stack', () => {
    let session: Session;
    const logs: string[] = [];
    const nostr = new NostrService(env.PONTFED_RELAY ?? 'ws://127.0.0.1:17777');

    beforeAll(async () => {
        const info = await new OperatorClient(env.PONTFED_OPERATOR!).info();
        // a valid compressed Fedimint key; no wallet is needed for stages 1 and 2
        const recipient = bytesToHex(secp256k1.getPublicKey(generateSecretKey(), true));
        const backend = { federationId: info.federation_id, escrowPubkey: async () => recipient } as unknown as EscrowBackend;
        session = { role: 'customer', nostr, secretKey, wallet: backend, options: { allowLocalSchema: true, operatorUrl: env.PONTFED_OPERATOR }, log: (m) => logs.push(m) };
    });

    it.runIf(env.PONTFED_STAGE === '1')('discovers the agent, gets a verified quote, proposes', async () => {
        await quote(session, env.PONTFED_AGENT!, 60000);
        const rootId = await propose(session, { acceptSecs: 150, paySecs: 240, confirmSecs: 330, fiat: '1000', currency: 'KES' });
        writeFileSync(state, JSON.stringify({ rootId, customer: getPublicKey(secretKey) }));
        console.log(logs.join('\n'));
        expect(rootId).toMatch(/^[0-9a-f]{64}$/);
    });

    it.runIf(env.PONTFED_STAGE === '2')('replays the chain the Rust side built and reads its private message', async () => {
        const { rootId } = JSON.parse(readFileSync(state, 'utf8'));
        const bundle = await nostr.chain(rootId);
        const report = validateBundle(bundle);
        console.log(report.steps.map((s) => `${s.action} ${s.verdict.kind}`).join(' -> '), '| state:', stateLabel(report.state));
        expect(report.state.phase).toBe('secured');
        expect(report.steps.every((s) => s.verdict.kind === 'accepted')).toBe(true);
        expect(report.steps.map((s) => s.action)).toEqual(['core/accept', 'core/secure']);
        const escrow = securedEscrow(report);
        expect(escrow?.escrowId).toMatch(/^[0-9a-f]{64}$/);
        // the Rust agent's gift wrap, opened by the TypeScript code
        const msgs = await receivePrivate(nostr, secretKey, rootId);
        const sent = msgs.find((m) => m.env.type === 'escrow');
        expect(sent?.sender).toBe(report.root.participants.agent);
        expect(sent?.env.type === 'escrow' && sent.env.escrow_id).toBe(escrow?.escrowId);
    });
});
