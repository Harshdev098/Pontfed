import type { Event } from 'nostr-tools';
import {
    ESCROW_TYPE,
    type Action,
    type Bundle,
    type ChainState,
    type Descriptor,
    type Effect,
    type ParsedAction,
    type Phase,
    type Report,
    type Root,
    type Rules,
    type Step,
    type Verdict,
} from './types';
import { ensure, Invalid } from './errors';
import { bytesOf, verifyCommitment } from './events';
import { parseDescriptor } from './descriptor';
import { acceptorOf, checkDescriptor, fiatReceiver, fiatSender, parseRoot, roleOf } from './root';
import { parseAction } from './action';

/** Replays a coordination: PIP-02 linkage and kernel invariants plus the
 * `pontmore/swap@1` gates. Order comes only from `prev` links, never from the
 * order events arrive in. Event timestamps are only compared with the
 * deadlines in the root, as the profile requires. */

/** What `openapi/fedimint-escrow-v1.0.0.yaml` declares. */
export const DEFAULT_EFFECTS: Effect[] = ['authorize_settlement', 'authorize_refund'];

const TERMINAL: Phase[] = ['declined', 'cancelled', 'expired', 'settled', 'refunded'];

export function isTerminal(state: ChainState): boolean {
    return TERMINAL.includes(state.phase);
}

export function stateLabel(state: ChainState): string {
    return state.disputed ? `disputed (over ${state.phase})` : state.phase;
}

function initialState(): ChainState {
    return { phase: 'proposed', disputed: false, secured: false, applied: [], secureEvidence: [] };
}

export function validateBundle(bundle: Bundle): Report {
    return validate(bundle.root, bundle.descriptor, bundle.actions, {
        supportedEffects: DEFAULT_EFFECTS,
        committed: bundle.committed ?? {},
    });
}

/** Throws only if the root itself cannot be trusted. Bad actions are reported
 * per step and leave the state untouched. */
export function validate(rootEvent: Event, descriptorEvent: Event, actions: Event[], rules: Rules): Report {
    const root = parseRoot(rootEvent);
    const descriptor = parseDescriptor(descriptorEvent);
    checkDescriptor(root, descriptor);
    for (const [key, text] of Object.entries(rules.committed)) {
        const commitment = root.content.commitments?.[key];
        if (commitment) {
            try {
                verifyCommitment(commitment, bytesOf(text));
            } catch (e) {
                throw new Invalid(`${key}: ${(e as Error).message}`);
            }
        }
    }

    const rejected: Step[] = [];
    let pending: { ev: Event; parsed: ParsedAction }[] = [];
    const seen = new Set<string>();
    for (const ev of actions) {
        if (seen.has(ev.id)) {
            rejected.push(step(root, ev, '?', { kind: 'rejected', why: 'duplicate event id' }));
            continue;
        }
        seen.add(ev.id);
        try {
            const parsed = parseAction(ev);
            if (parsed.root !== root.id) {
                rejected.push(step(root, ev, parsed.action.name, { kind: 'rejected', why: 'references another root' }));
            } else {
                pending.push({ ev, parsed });
            }
        } catch (e) {
            rejected.push(step(root, ev, '?', { kind: 'rejected', why: (e as Error).message }));
        }
    }
    // Output order for unrelated events must not depend on the relay.
    pending.sort((a, b) => (a.ev.id < b.ev.id ? -1 : 1));

    let state = initialState();
    let tip = root.id;
    let forked = false;
    const chain: Step[] = [];
    for (;;) {
        const candidates = pending.filter((p) => p.parsed.prev === tip);
        pending = pending.filter((p) => p.parsed.prev !== tip);
        if (candidates.length === 0) break;
        const valid: { ev: Event; parsed: ParsedAction; next: ChainState }[] = [];
        for (const { ev, parsed } of candidates) {
            try {
                valid.push({ ev, parsed, next: apply(root, descriptor, rules, state, ev, parsed) });
            } catch (e) {
                if (!(e instanceof Invalid)) throw e;
                rejected.push(step(root, ev, parsed.action.name, { kind: 'rejected', why: e.message }));
            }
        }
        if (valid.length === 0) break;
        if (valid.length === 1) {
            const { ev, parsed, next } = valid[0];
            chain.push(step(root, ev, parsed.action.name, { kind: 'accepted', state: stateLabel(next) }));
            state = next;
            tip = ev.id;
            continue;
        }
        forked = true;
        for (const { ev, parsed } of valid) chain.push(step(root, ev, parsed.action.name, { kind: 'fork' }));
        break;
    }
    for (const { ev, parsed } of pending) {
        const why = forked ? 'follows a fork; the chain is frozen' : 'wrong prev: does not extend the chain tip';
        rejected.push(step(root, ev, parsed.action.name, { kind: 'rejected', why }));
    }
    return { root, steps: [...chain, ...rejected], state, forked, tip };
}

export function rejections(report: Report): string[] {
    return report.steps.flatMap((s) => (s.verdict.kind === 'rejected' ? [s.verdict.why] : []));
}

function step(root: Root, ev: Event, action: string, verdict: Verdict): Step {
    return {
        id: ev.id,
        signer: ev.pubkey,
        actor: roleOf(root.participants, ev.pubkey),
        action,
        createdAt: ev.created_at,
        verdict,
    };
}

/** One transition: authority, then preconditions, then the new state. */
function apply(root: Root, descriptor: Descriptor, rules: Rules, state: ChainState, ev: Event, parsed: ParsedAction): ChainState {
    const by = ev.pubkey;
    const at = ev.created_at;
    const action = parsed.action;
    ensure(!isTerminal(state), `action after terminal state ${state.phase}`);

    const p = root.participants;
    const party = by === p.agent || by === p.customer;
    ensure(isAuthorised(root, state, action, by, party), `unauthorised signer for ${action.name}`);
    if (state.disputed) ensure(action.name === 'core/resolve_dispute', 'frozen: the coordination is disputed');

    const dl = root.content.terms.deadlines;
    const need = (phase: Phase): void => {
        ensure(!state.applied.includes(action.name), `replayed action: ${action.name} was already applied`);
        ensure(state.phase === phase, `${action.name} needs state ${phase}, but it is ${state.phase}`);
    };
    const next: ChainState = { ...state, applied: [...state.applied], secureEvidence: [...state.secureEvidence] };
    switch (action.name) {
        case 'core/accept':
            need('proposed');
            ensure(at < root.content.expires_at, 'the proposal expired before this accept');
            ensure(at < descriptor.content.expires_at, 'the escrow descriptor expired before this accept');
            next.phase = 'accepted';
            break;
        case 'core/decline':
            need('proposed');
            next.phase = 'declined';
            break;
        case 'core/cancel':
            ensure(state.phase === 'proposed' || state.phase === 'accepted', 'cannot cancel once secured');
            next.phase = 'cancelled';
            break;
        case 'core/expire':
            need('proposed');
            ensure(at >= root.content.expires_at, 'the proposal has not expired yet');
            next.phase = 'expired';
            break;
        case 'core/secure':
            need('accepted');
            next.secured = true;
            next.secureEvidence = parsed.evidence;
            next.phase = 'secured';
            break;
        case 'swap/fiat_sent':
            need('secured');
            ensure(at < dl.fiat_pay_by, 'after fiat_pay_by');
            next.paymentReference = action.paymentReference;
            next.phase = 'fiat_sent';
            break;
        case 'swap/fiat_confirmed':
            need('fiat_sent');
            ensure(at < dl.fiat_confirm_by, 'after fiat_confirm_by');
            ensure(state.paymentReference === action.paymentReference, 'payment_reference does not match swap/fiat_sent');
            next.phase = 'fiat_confirmed';
            break;
        case 'core/authorize_settlement':
            need('fiat_confirmed');
            next.phase = 'settlement_authorized';
            break;
        case 'core/settle':
            need('settlement_authorized');
            next.phase = 'settled';
            break;
        case 'core/authorize_refund':
            need('secured');
            ensure(at >= dl.fiat_pay_by, 'fiat_pay_by has not passed yet');
            next.phase = 'refund_authorized';
            break;
        case 'core/refund':
            need('refund_authorized');
            next.phase = 'refunded';
            break;
        case 'core/open_dispute':
            ensure(state.phase !== 'proposed', 'nothing accepted to dispute yet');
            next.disputed = true;
            break;
        case 'core/resolve_dispute':
            ensure(state.disputed, 'there is no open dispute');
            resolve(next, rules, action.effect!);
            break;
    }
    if (action.name !== 'core/open_dispute' && action.name !== 'core/resolve_dispute') next.applied.push(action.name);
    return next;
}

function isAuthorised(root: Root, state: ChainState, action: Action, by: string, party: boolean): boolean {
    const p = root.participants;
    switch (action.name) {
        case 'core/accept':
        case 'core/decline':
            return by === acceptorOf(root);
        case 'core/secure':
        case 'core/settle':
        case 'core/refund':
            return by === p.escrow;
        case 'core/resolve_dispute':
            return by === p.resolver;
        case 'swap/fiat_sent':
            return by === fiatSender(root);
        // the bitcoin provider is the fiat receiver
        case 'swap/fiat_confirmed':
        case 'core/authorize_settlement':
        case 'core/authorize_refund':
            return by === fiatReceiver(root);
        case 'core/cancel':
            return state.phase === 'proposed' ? by === root.proposer : party;
        default:
            return party;
    }
}

function resolve(next: ChainState, rules: Rules, effect: Effect): void {
    ensure(rules.supportedEffects.includes(effect), 'the escrow service does not support this effect');
    next.disputed = false;
    if ((effect === 'authorize_settlement' || effect === 'authorize_refund') && !next.secured) {
        // Stricter than the letter of PIP-02, see docs/findings.md.
        throw new Invalid('cannot authorise money that was never secured');
    }
    if (effect === 'authorize_settlement') next.phase = 'settlement_authorized';
    if (effect === 'authorize_refund') next.phase = 'refund_authorized';
    if (effect === 'cancel') next.phase = 'cancelled';
}

export { ESCROW_TYPE };
