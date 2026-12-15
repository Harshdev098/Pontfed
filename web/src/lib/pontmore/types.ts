import type { Event } from 'nostr-tools';

export type { Event };

export const KIND = { agent: 30360, descriptor: 30361, root: 7300, action: 7301 } as const;
export const PROFILE = 'pontmore/swap@1';
export const ESCROW_TYPE = 'fedimint_escrow';
export const NETWORK = 'fedimint';
export const COMMITMENT_ALGORITHM = 'sha256-bytes@1';

export type Role = 'swap/agent' | 'swap/customer' | 'core/escrow' | 'core/resolver';
export const ROLES: Role[] = ['swap/agent', 'swap/customer', 'core/escrow', 'core/resolver'];

export type Effect = 'resume' | 'authorize_settlement' | 'authorize_refund' | 'cancel';

export type Phase =
    | 'proposed'
    | 'accepted'
    | 'secured'
    | 'fiat_sent'
    | 'fiat_confirmed'
    | 'settlement_authorized'
    | 'refund_authorized'
    | 'declined'
    | 'cancelled'
    | 'expired'
    | 'settled'
    | 'refunded';

export interface Evidence {
    type: 'event' | 'commitment' | 'opaque';
    value: string;
}

export interface Commitment {
    algorithm: string;
    digest: string;
}

export interface DescriptorContent {
    version: number;
    escrow_type: string;
    networks: string[];
    expires_at: number;
    service?: { schema: { type: string; url: string } };
}

export interface Descriptor {
    id: string;
    publisher: string;
    d: string;
    createdAt: number;
    content: DescriptorContent;
}

export interface Terms {
    direction: 'fiat_to_btc' | 'btc_to_fiat';
    fiat: { currency: string; amount: string };
    bitcoin: { amount: string; unit: string; network: string };
    payment_channel: string;
    deadlines: { fiat_pay_by: number; fiat_confirm_by: number };
}

export interface RootContent {
    version: number;
    profile: string;
    terms: Terms;
    expires_at: number;
    commitments?: Record<string, Commitment>;
}

export interface Participants {
    agent: string;
    customer: string;
    escrow: string;
    resolver: string;
}

export interface Root {
    id: string;
    proposer: string;
    createdAt: number;
    participants: Participants;
    content: RootContent;
    descriptorId: string;
    descriptorCoordinate: string;
}

export type ActionName =
    | 'core/accept'
    | 'core/decline'
    | 'core/secure'
    | 'core/authorize_settlement'
    | 'core/settle'
    | 'core/authorize_refund'
    | 'core/refund'
    | 'core/cancel'
    | 'core/expire'
    | 'core/open_dispute'
    | 'core/resolve_dispute'
    | 'swap/fiat_sent'
    | 'swap/fiat_confirmed';

/** One coordination action. `data` holds only what the action name allows. */
export interface Action {
    name: ActionName;
    paymentReference?: string;
    class?: string;
    policy?: string;
    effect?: Effect;
}

export interface ParsedAction {
    root: string;
    prev: string;
    action: Action;
    evidence: Evidence[];
}

/** Everything a replay needs: one JSON file, same shape as the Rust `Bundle`. */
export interface Bundle {
    descriptor: Event;
    root: Event;
    actions: Event[];
    committed?: Record<string, string>;
}

export interface ChainState {
    phase: Phase;
    disputed: boolean;
    secured: boolean;
    applied: string[];
    paymentReference?: string;
    secureEvidence: Evidence[];
}

export type Verdict =
    | { kind: 'accepted'; state: string }
    | { kind: 'rejected'; why: string }
    | { kind: 'fork' };

export interface Step {
    id: string;
    signer: string;
    actor?: Role;
    action: string;
    createdAt: number;
    verdict: Verdict;
}

export interface Report {
    root: Root;
    steps: Step[];
    state: ChainState;
    forked: boolean;
    tip: string;
}

export interface Rules {
    supportedEffects: Effect[];
    committed: Record<string, string>;
}
