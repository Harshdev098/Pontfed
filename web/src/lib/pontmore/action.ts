import type { Event } from 'nostr-tools';
import { KIND, type Action, type ActionName, type Effect, type Evidence, type ParsedAction } from './types';
import { ensure, exactKeys, Invalid, isRecord } from './errors';
import { sign, tagsNamed, verifyKind } from './events';

export const DISPUTE_CLASSES = [
    'fiat_not_received',
    'incorrect_fiat_amount',
    'payment_reference_invalid',
    'escrow_not_secured',
    'bitcoin_not_released',
    'conflicting_confirmation',
    'timeout',
];

const PLAIN: ActionName[] = [
    'core/accept',
    'core/decline',
    'core/secure',
    'core/authorize_settlement',
    'core/settle',
    'core/authorize_refund',
    'core/refund',
    'core/cancel',
    'core/expire',
];
const EFFECTS: Effect[] = ['resume', 'authorize_settlement', 'authorize_refund', 'cancel'];

function dataOf(action: Action, evidence: Evidence[]): Record<string, unknown> {
    const data: Record<string, unknown> = {};
    if (action.name === 'swap/fiat_sent' || action.name === 'swap/fiat_confirmed') {
        data.payment_reference = action.paymentReference;
    }
    if (action.name === 'core/open_dispute' && action.class) data.class = action.class;
    if (action.name === 'core/resolve_dispute') {
        data.policy = action.policy;
        data.effect = action.effect;
    }
    if (evidence.length > 0) data.evidence = evidence;
    return data;
}

export function buildAction(
    secretKey: Uint8Array,
    root: string,
    prev: string,
    action: Action,
    evidence: Evidence[],
    createdAt: number
): Event {
    const data = dataOf(action, evidence);
    const content: Record<string, unknown> = { version: 2, action: action.name };
    if (Object.keys(data).length > 0) content.data = data;
    const tags = [
        ['e', root, '', 'root'],
        ['e', prev, '', 'prev'],
    ];
    return sign(secretKey, KIND.action, JSON.stringify(content), tags, createdAt);
}

/** Checks id, signature, references and the data schema. Authority and state
 * are the chain's job. */
export function parseAction(event: Event): ParsedAction {
    verifyKind(event, KIND.action);
    const e = tagsNamed(event, 'e');
    ensure(e.length === 2, 'an action needs exactly two e tags');
    const marked = (marker: string): string => {
        const tag = e.find((t) => t[3] === marker);
        ensure(tag !== undefined, `missing ${marker} reference`);
        return tag[1];
    };
    const root = marked('root');
    const prev = marked('prev');

    let content: Record<string, unknown>;
    try {
        content = JSON.parse(event.content);
    } catch {
        throw new Invalid('action content is not JSON');
    }
    ensure(isRecord(content), 'action content must be an object');
    exactKeys(content, ['version', 'action', 'data'], 'action content');
    ensure(content.version === 2, 'unsupported action version');
    const data: Record<string, unknown> = isRecord(content.data) ? { ...content.data } : {};
    const evidence = takeEvidence(data);
    const action = parseName(String(content.action), data);
    exactKeys(data, [], `data of ${content.action}`);
    return { root, prev, action, evidence };
}

function takeEvidence(data: Record<string, unknown>): Evidence[] {
    const raw = data.evidence;
    delete data.evidence;
    if (raw === undefined) return [];
    ensure(Array.isArray(raw), 'evidence must be an array');
    return raw.map((item) => {
        ensure(isRecord(item), 'evidence item must be an object');
        exactKeys(item, ['type', 'value'], 'evidence');
        ensure(item.type === 'event' || item.type === 'commitment' || item.type === 'opaque', `unknown evidence type ${String(item.type)}`);
        ensure(typeof item.value === 'string', 'evidence value must be a string');
        return { type: item.type, value: item.value };
    });
}

function take(data: Record<string, unknown>, key: string, required: boolean, name: string): string | undefined {
    const v = data[key];
    delete data[key];
    if (v === undefined) {
        ensure(!required, `${name} needs data.${key}`);
        return undefined;
    }
    ensure(typeof v === 'string', `${key} must be a string`);
    return v;
}

/** A heuristic for "safe opaque identifier": short, no spaces or free text. */
function opaque(reference: string): string {
    ensure(/^[A-Za-z0-9:_.-]{1,128}$/.test(reference), 'payment_reference must be a short opaque identifier');
    return reference;
}

function parseName(name: string, data: Record<string, unknown>): Action {
    if ((PLAIN as string[]).includes(name)) return { name: name as ActionName };
    switch (name) {
        case 'swap/fiat_sent':
        case 'swap/fiat_confirmed':
            return { name, paymentReference: opaque(take(data, 'payment_reference', true, name)!) };
        case 'core/open_dispute': {
            const cls = take(data, 'class', false, name);
            ensure(cls === undefined || DISPUTE_CLASSES.includes(cls), `unknown dispute class ${cls}`);
            return { name, class: cls };
        }
        case 'core/resolve_dispute': {
            const policy = take(data, 'policy', true, name)!;
            ensure(policy !== '', 'empty resolution policy');
            const effect = take(data, 'effect', true, name) as Effect;
            ensure(EFFECTS.includes(effect), 'unknown resolution effect');
            return { name, policy, effect };
        }
        default:
            throw new Invalid(`unsupported action ${name}`);
    }
}
