import type { OperatorInfo } from '../lib/operator';
import type { Event } from 'nostr-tools';
import type { RoleName } from './session';

export interface SavedQuote {
    agent: string;
    operatorUrl: string;
    quoteB64: string;
    signature: string;
    info: OperatorInfo;
    descriptor: Event;
}

export interface CoordLocal {
    termsB64: string;
    quoteB64: string;
    quoteSignature: string;
    recipientKey: string;
    operatorUrl: string;
    escrowId?: string;
}

export interface LocalState {
    quote?: SavedQuote;
    coords: Record<string, CoordLocal>;
}

const key = (role: RoleName) => `pontfed:${role}:state`;

/** What a role must remember between steps. Browser storage, test demo only. */
export function loadState(role: RoleName): LocalState {
    try {
        return { coords: {}, ...JSON.parse(localStorage.getItem(key(role)) ?? '{}') };
    } catch {
        return { coords: {} };
    }
}

export function saveState(role: RoleName, state: LocalState): void {
    localStorage.setItem(key(role), JSON.stringify(state));
}
