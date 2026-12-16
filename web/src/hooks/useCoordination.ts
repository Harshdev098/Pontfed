import { useCallback, useEffect, useState } from 'react';
import { useNostr } from '../context/Nostr';
import { useWallet } from '../context/WalletManager';
import type { ContractView } from '../lib/escrow';
import { validateBundle, type Report } from '../lib/pontmore';
import { securedEscrow } from '../services/session';

export const isRootId = (s: string) => /^[0-9a-f]{64}$/.test(s);

/** Polls one coordination: the replayed chain and, once secured, the contract beside it. */
export function useCoordination(rootId: string) {
    const { nostr } = useNostr();
    const { backend } = useWallet();
    const [report, setReport] = useState<Report | null>(null);
    const [contract, setContract] = useState<ContractView | null>(null);
    const [error, setError] = useState<string | null>(null);

    const load = useCallback(async () => {
        if (!isRootId(rootId)) {
            setReport(null);
            setContract(null);
            setError(null);
            return;
        }
        try {
            const next = validateBundle(await nostr.chain(rootId));
            setReport(next);
            const escrowId = securedEscrow(next)?.escrowId;
            setContract(escrowId ? await backend.contract(escrowId) : null);
            setError(null);
        } catch (e) {
            setReport(null);
            setError((e as Error).message);
        }
    }, [nostr, backend, rootId]);

    useEffect(() => {
        void load();
        const timer = setInterval(() => void load(), 3000);
        return () => clearInterval(timer);
    }, [load]);

    return { report, contract, error, reload: load };
}

/** Seconds since epoch, ticking once a second. */
export function useNow(): number {
    const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
    useEffect(() => {
        const timer = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000);
        return () => clearInterval(timer);
    }, []);
    return now;
}
