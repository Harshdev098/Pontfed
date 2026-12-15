import { createContext, useContext, useEffect, useMemo, type ReactNode } from 'react';
import { generateSecretKey, getPublicKey } from 'nostr-tools';
import { bytesToHex, hexToBytes } from '@noble/hashes/utils';
import { NostrService } from '../lib/nostr';
import type { RoleName } from '../services/session';

interface NostrContextType {
    nostr: NostrService;
    role: RoleName;
    secretKey: Uint8Array;
    pubkey: string;
}

const NostrContext = createContext<NostrContextType | undefined>(undefined);

/** One Nostr identity per role, kept in this browser's storage. TEST KEYS ONLY. */
function loadSecretKey(role: RoleName): Uint8Array {
    const storageKey = `pontfed:${role}:nsec`;
    const stored = localStorage.getItem(storageKey);
    if (stored) return hexToBytes(stored);
    const fresh = generateSecretKey();
    localStorage.setItem(storageKey, bytesToHex(fresh));
    return fresh;
}

export const NostrProvider: React.FC<{ relayUrl: string; role: RoleName; children: ReactNode }> = ({ relayUrl, role, children }) => {
    const value = useMemo<NostrContextType>(() => {
        const secretKey = loadSecretKey(role);
        return { nostr: new NostrService(relayUrl), role, secretKey, pubkey: getPublicKey(secretKey) };
    }, [relayUrl, role]);

    useEffect(() => () => value.nostr.close(), [value]);

    return <NostrContext.Provider value={value}>{children}</NostrContext.Provider>;
};

export const useNostr = () => {
    const context = useContext(NostrContext);
    if (!context) {
        throw new Error('useNostr must be used within NostrProvider');
    }
    return context;
};

export default NostrContext;
