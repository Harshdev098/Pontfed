import type { Event } from 'nostr-tools';
import {
    ESCROW_TYPE,
    KIND,
    PROFILE,
    ROLES,
    type Descriptor,
    type Participants,
    type Role,
    type Root,
    type RootContent,
} from './types';
import { ensure, exactKeys, Invalid, isRecord } from './errors';
import { checkCommitmentFormat, sign, tagsNamed, verifyKind } from './events';
import { coordinateOf, ensureSelectable } from './descriptor';

export const PRIVATE_TERMS = 'private_terms';
export const QUOTE = 'quote';

const ROLE_KEY: Record<Role, keyof Participants> = {
    'swap/agent': 'agent',
    'swap/customer': 'customer',
    'core/escrow': 'escrow',
    'core/resolver': 'resolver',
};

export function roleOf(p: Participants, pubkey: string): Role | undefined {
    return ROLES.find((r) => p[ROLE_KEY[r]] === pubkey);
}

export function buildRoot(
    secretKey: Uint8Array,
    participants: Participants,
    content: RootContent,
    descriptor: Descriptor,
    createdAt: number
): Event {
    const tags = [
        ...ROLES.map((r) => ['p', participants[ROLE_KEY[r]], '', r]),
        ['e', descriptor.id, '', 'escrow-version'],
        ['a', coordinateOf(descriptor), '', 'escrow'],
    ];
    return sign(secretKey, KIND.root, JSON.stringify(content), tags, createdAt);
}

export function parseRoot(event: Event): Root {
    verifyKind(event, KIND.root);
    let content: RootContent;
    try {
        content = JSON.parse(event.content);
    } catch {
        throw new Invalid('root content is not JSON');
    }
    ensure(isRecord(content), 'root content must be an object');
    exactKeys(content as unknown as Record<string, unknown>, ['version', 'profile', 'terms', 'expires_at', 'commitments'], 'root');
    const participants = parseParticipants(event);
    ensure(event.pubkey === participants.agent || event.pubkey === participants.customer, 'the root signer must be the agent or the customer');
    checkContent(content);

    const e = tagsNamed(event, 'e');
    ensure(e.length === 1 && e[0][3] === 'escrow-version', 'root needs exactly one e tag, marked escrow-version');
    const a = tagsNamed(event, 'a');
    ensure(a.length === 1 && a[0][3] === 'escrow', 'root needs exactly one a tag, marked escrow');
    ensure(a[0][1].startsWith(`${KIND.descriptor}:`), 'escrow reference is not a kind 30361 coordinate');

    return {
        id: event.id,
        proposer: event.pubkey,
        createdAt: event.created_at,
        participants,
        content,
        descriptorId: e[0][1],
        descriptorCoordinate: a[0][1],
    };
}

function parseParticipants(event: Event): Participants {
    const found = new Map<Role, string>();
    for (const tag of tagsNamed(event, 'p')) {
        ensure(tag[1] !== undefined && tag[3] !== undefined, 'every root p tag needs a pubkey and a role');
        const role = ROLES.find((r) => r === tag[3]);
        ensure(role !== undefined, `unknown role ${tag[3]}`);
        ensure(!found.has(role), `role ${role} is bound twice`);
        found.set(role, tag[1]);
    }
    const get = (r: Role): string => {
        const v = found.get(r);
        ensure(v !== undefined, `role ${r} is not bound`);
        return v;
    };
    const p: Participants = { agent: get('swap/agent'), customer: get('swap/customer'), escrow: get('core/escrow'), resolver: get('core/resolver') };
    // swap@1 never says one key may hold two roles, so it may not.
    ensure(new Set(Object.values(p)).size === 4, 'each role needs its own pubkey');
    return p;
}

function checkContent(c: RootContent): void {
    ensure(c.version === 2, `unsupported PIP-02 version ${c.version}`);
    ensure(c.profile === PROFILE, `unsupported profile ${c.profile}`);
    const t = c.terms;
    ensure(isRecord(t), 'terms missing');
    exactKeys(t as unknown as Record<string, unknown>, ['direction', 'fiat', 'bitcoin', 'payment_channel', 'deadlines'], 'terms');
    ensure(t.direction === 'fiat_to_btc' || t.direction === 'btc_to_fiat', 'unknown direction');
    ensure(/^[A-Z]{3}$/.test(t.fiat?.currency ?? ''), 'fiat currency must be an ISO 4217 code');
    ensure(isPositiveDecimal(t.fiat.amount), 'bad fiat amount');
    ensure(/^[0-9]+$/.test(t.bitcoin?.amount ?? '') && Number(t.bitcoin.amount) > 0, 'amount must be a positive base-10 integer string');
    ensure(t.bitcoin.unit === 'sat', 'bitcoin unit must be sat');
    ensure(/^.+@[0-9]+$/.test(t.payment_channel ?? ''), 'payment_channel must be versioned, like name@1');
    const d = t.deadlines;
    ensure(typeof d?.fiat_pay_by === 'number' && typeof d?.fiat_confirm_by === 'number' && typeof c.expires_at === 'number', 'deadlines missing');
    ensure(c.expires_at < d.fiat_pay_by && d.fiat_pay_by < d.fiat_confirm_by, 'need expires_at < fiat_pay_by < fiat_confirm_by');
    for (const [key, commitment] of Object.entries(c.commitments ?? {})) {
        ensure(key === PRIVATE_TERMS || key === QUOTE, `swap@1 does not define commitment ${key}`);
        exactKeys(commitment as unknown as Record<string, unknown>, ['algorithm', 'digest'], 'commitment');
        checkCommitmentFormat(commitment);
    }
}

function isPositiveDecimal(s: unknown): boolean {
    return typeof s === 'string' && /^[0-9]+(\.[0-9]+)?$/.test(s) && /[1-9]/.test(s);
}

export function amountSats(root: Root): number {
    return Number(root.content.terms.bitcoin.amount);
}

/** Checks that `descriptor` is the revision the root pins and was selectable
 * when the root was made. */
export function checkDescriptor(root: Root, descriptor: Descriptor): void {
    ensure(descriptor.id === root.descriptorId, 'not the descriptor revision the root pins');
    ensure(coordinateOf(descriptor) === root.descriptorCoordinate, "the root's e and a tags name different descriptors");
    ensure(descriptor.createdAt <= root.createdAt, 'descriptor is newer than the root');
    ensureSelectable(descriptor, root.createdAt, ESCROW_TYPE, root.content.terms.bitcoin.network);
}

export function proposerIsAgent(root: Root): boolean {
    return root.proposer === root.participants.agent;
}

/** The application participant who did not propose. */
export function acceptorOf(root: Root): string {
    return proposerIsAgent(root) ? root.participants.customer : root.participants.agent;
}

export function fiatSender(root: Root): string {
    return root.content.terms.direction === 'fiat_to_btc' ? root.participants.customer : root.participants.agent;
}

/** Also the bitcoin provider: in both directions one party takes fiat and gives bitcoin. */
export function fiatReceiver(root: Root): string {
    return root.content.terms.direction === 'fiat_to_btc' ? root.participants.agent : root.participants.customer;
}
