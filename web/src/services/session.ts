import { getPublicKey, type Event } from 'nostr-tools';
import type { NostrService } from '../lib/nostr';
import type { EscrowBackend } from '../lib/escrow';
import type { DiscoveryOptions } from '../lib/discovery';
import {
    buildAction,
    isTerminal,
    stateLabel,
    validateBundle,
    type Action,
    type Bundle,
    type Evidence,
    type Phase,
    type Report,
} from '../lib/pontmore';

export type RoleName = 'customer' | 'agent';

/** Everything a flow needs. Flows take a session and report through `log`. */
export interface Session {
    role: RoleName;
    nostr: NostrService;
    secretKey: Uint8Array;
    wallet: EscrowBackend;
    options: DiscoveryOptions;
    log: (message: string) => void;
}

export const nowSecs = () => Math.floor(Date.now() / 1000);
export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
export const pubkeyOf = (s: Session) => getPublicKey(s.secretKey);

export const sats = (msat: number) => (msat % 1000 === 0 ? `${msat / 1000} sat` : `${(msat / 1000).toFixed(3)} sat`);

/** The chain as the relay holds it, replayed. */
export async function chainReport(s: Session, rootId: string): Promise<{ bundle: Bundle; report: Report }> {
    const bundle = await s.nostr.chain(rootId);
    return { bundle, report: validateBundle(bundle) };
}

/** Polls until the chain reaches `phase` (undisputed), up to `secs`. */
export async function waitPhase(s: Session, rootId: string, phase: Phase, secs: number): Promise<Report> {
    const deadline = nowSecs() + secs;
    for (;;) {
        const { report } = await chainReport(s, rootId);
        if (report.state.phase === phase && !report.state.disputed) return report;
        if (report.forked || isTerminal(report.state) || nowSecs() >= deadline) {
            throw new Error(`waited for the chain to be ${phase}, but it is ${stateLabel(report.state)}${report.forked ? ' (forked)' : ''}`);
        }
        await sleep(1000);
    }
}

/** Posts one action after `tip`. */
export async function post(s: Session, rootId: string, tip: string, action: Action, evidence: Evidence[] = []): Promise<Event> {
    const event = buildAction(s.secretKey, rootId, tip, action, evidence, nowSecs());
    await s.nostr.publish(event);
    s.log(`posted ${action.name} (${event.id.slice(0, 8)})`);
    return event;
}

/** Waits for a wall-clock time, logging a countdown every ten seconds. */
export async function waitWall(s: Session, label: string, target: number): Promise<void> {
    let last = Infinity;
    while (nowSecs() < target) {
        const left = target - nowSecs();
        if (last === Infinity || last >= left + 10) {
            s.log(`waiting ${left}s for ${label}`);
            last = left;
        }
        await sleep(1000);
    }
}

/** The escrow a coordination was secured with, read from `core/secure`. */
export function securedEscrow(report: Report): { federationId: string; escrowId: string } | undefined {
    for (const e of report.state.secureEvidence) {
        const [scheme, federationId, escrowId, extra] = e.value.split(':');
        if (scheme === 'fedimint' && federationId && escrowId && extra === undefined) return { federationId, escrowId };
    }
    return undefined;
}

/** Waits until the contract is final on the federation, then claims this
 * wallet's claim-pool entry, if there is one. */
export async function claimPayout(s: Session, escrowId: string, waitSecs: number): Promise<void> {
    const deadline = nowSecs() + waitSecs;
    for (;;) {
        const c = await s.wallet.contract(escrowId);
        if (c && ['released', 'refunded', 'split'].includes(c.status)) break;
        if (nowSecs() >= deadline) throw new Error(`the contract did not reach a ruling in ${waitSecs}s`);
        await sleep(2000);
    }
    const mine = await s.wallet.escrowPubkey();
    const entry = (await s.wallet.claimPool(escrowId)).find(([k]) => k === mine);
    if (!entry) {
        s.log('nothing to claim: no claim-pool entry for this wallet');
        return;
    }
    s.log(`claim pool entry: ${sats(entry[1])} (the arbiter fee is already deducted)`);
    const got = await s.wallet.claim(escrowId);
    s.log(`claimed ${sats(got)}`);
}
