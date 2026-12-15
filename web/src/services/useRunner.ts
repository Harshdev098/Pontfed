import { useCallback, useMemo, useRef, useState } from 'react';
import { useNostr } from '../context/Nostr';
import { useWallet } from '../context/WalletManager';
import logger from '../utils/Logger';
import type { DiscoveryOptions } from '../lib/discovery';
import type { Session } from './session';

export interface LogLine {
    at: number;
    text: string;
    kind: 'info' | 'error';
}

/** Runs one flow step at a time and collects its log, in the style of the CLI output. */
export function useRunner(options: DiscoveryOptions) {
    const { nostr, role, secretKey } = useNostr();
    const { backend, refreshBalance } = useWallet();
    const [lines, setLines] = useState<LogLine[]>([]);
    const [busy, setBusy] = useState<string | null>(null);
    const optionsRef = useRef(options);
    optionsRef.current = options;

    const push = useCallback((text: string, kind: LogLine['kind'] = 'info') => {
        logger.log(text);
        setLines((l) => [...l, { at: Date.now(), text, kind }]);
    }, []);

    const session = useMemo<Session>(
        () => ({
            role,
            nostr,
            secretKey,
            wallet: backend,
            get options() {
                return optionsRef.current;
            },
            log: (m: string) => push(m),
        }),
        [role, nostr, secretKey, backend, push]
    );

    const run = useCallback(
        async <T,>(label: string, step: (s: Session) => Promise<T>): Promise<T | undefined> => {
            setBusy(label);
            push(`▶ ${label}`);
            try {
                const result = await step(session);
                push(`✔ ${label}`);
                return result;
            } catch (e) {
                push(`✘ ${(e as Error).message}`, 'error');
                return undefined;
            } finally {
                setBusy(null);
                void refreshBalance();
            }
        },
        [session, push, refreshBalance]
    );

    return { run, busy, lines, clear: () => setLines([]) };
}
