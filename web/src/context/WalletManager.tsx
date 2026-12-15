import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { SdkEscrowBackend, type EscrowBackend } from '../lib/escrow';
import { getSdk, type SdkWallet } from '../lib/sdk';
import logger from '../utils/Logger';
import type { RoleName } from '../services/session';

interface WalletManagerContextType {
    backend: EscrowBackend;
    balanceMsat: number;
    refreshBalance: () => Promise<void>;
}

const WalletManagerContext = createContext<WalletManagerContextType | undefined>(undefined);

// Global state to track initialization, so React strict mode does not start the SDK twice
const globalWalletState: { initialized: boolean; initializationPromise: Promise<void> | null } = {
    initialized: false,
    initializationPromise: null,
};

async function initializeSdk(): Promise<void> {
    const sdk = getSdk();
    if (globalWalletState.initialized || sdk.isInitialized()) {
        globalWalletState.initialized = true;
        return;
    }
    if (!globalWalletState.initializationPromise) {
        globalWalletState.initializationPromise = sdk.initialize().then(() => {
            globalWalletState.initialized = true;
        });
    }
    await globalWalletState.initializationPromise;
}

/** Opens this role's wallet, or joins the federation on first use. */
async function openRoleWallet(role: RoleName, inviteCode: string): Promise<SdkWallet> {
    const sdk = getSdk();
    await initializeSdk();
    const storageKey = `pontfed:${role}:walletId`;
    const walletId = localStorage.getItem(storageKey);
    if (walletId && sdk.hasWallet(walletId)) {
        logger.log(`Opening ${role} wallet ${walletId}`);
        return sdk.openWallet(walletId);
    }
    logger.log(`Joining federation for ${role}`);
    const wallet = await sdk.joinFederation(inviteCode);
    localStorage.setItem(storageKey, wallet.id);
    return wallet;
}

export const WalletManagerProvider: React.FC<{ role: RoleName; inviteCode: string; children: ReactNode }> = ({ role, inviteCode, children }) => {
    const [backend, setBackend] = useState<EscrowBackend | null>(null);
    const [balanceMsat, setBalanceMsat] = useState(0);
    const [error, setError] = useState<string | null>(null);
    const started = useRef(false);

    useEffect(() => {
        if (started.current) return;
        started.current = true;
        openRoleWallet(role, inviteCode)
            .then((wallet) => setBackend(new SdkEscrowBackend(wallet)))
            .catch((e: Error) => {
                logger.error('Failed to open wallet:', e);
                setError(e.message);
            });
    }, [role, inviteCode]);

    const refreshBalance = useCallback(async () => {
        if (backend) setBalanceMsat(await backend.balanceMsat());
    }, [backend]);

    useEffect(() => {
        void refreshBalance();
        const timer = setInterval(() => void refreshBalance(), 5000);
        return () => clearInterval(timer);
    }, [refreshBalance]);

    if (error) {
        return (
            <div className="mx-auto mt-16 max-w-xl rounded-lg border border-red-300 bg-red-50 p-6 text-red-800">
                <p className="font-semibold">Could not open the wallet</p>
                <p className="mt-2 text-sm">{error}</p>
            </div>
        );
    }
    if (!backend) {
        return <p className="mt-24 text-center text-slate-500">Opening your wallet…</p>;
    }
    return <WalletManagerContext.Provider value={{ backend, balanceMsat, refreshBalance }}>{children}</WalletManagerContext.Provider>;
};

export const useWallet = () => {
    const context = useContext(WalletManagerContext);
    if (!context) {
        throw new Error('useWallet must be used within WalletManagerProvider');
    }
    return context;
};

export default WalletManagerContext;
