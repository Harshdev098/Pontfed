/**
 * The only place that imports the Fedimint SDK.
 *
 * The typings below describe the SDK API this app was written against: the
 * `WalletDirector`-based @fedimint/core-web whose `index.ts` exports
 * `initialize`, `joinFederation`, `openWallet`, `hasWallet` and `listClients`,
 * with an escrow-enabled `Wallet` (`wallet.escrow`). The stock 0.1.3 package on
 * npm is older and has neither, so every call is looked up at run time and a
 * missing one fails with a clear message instead of a build error.
 */
import * as sdk from '@fedimint/core-web';
import type { EscrowServiceLike } from './escrow';

export interface SdkWallet {
    id: string;
    federationId: string;
    balance: { getBalance(): Promise<number> };
    /** Present only in the escrow-enabled SDK build. */
    escrow?: EscrowServiceLike;
}

export interface WalletInfo {
    id: string;
    federationId: string;
}

export interface SdkApi {
    initialize(): Promise<void>;
    isInitialized(): boolean;
    joinFederation(inviteCode: string, recover?: boolean, walletId?: string): Promise<SdkWallet>;
    openWallet(walletId: string): Promise<SdkWallet>;
    hasWallet(walletId: string): boolean;
    listClients(): WalletInfo[];
}

const REQUIRED: (keyof SdkApi)[] = ['initialize', 'isInitialized', 'joinFederation', 'openWallet', 'hasWallet', 'listClients'];

export function getSdk(): SdkApi {
    const api = sdk as unknown as Partial<Record<keyof SdkApi, unknown>>;
    const missing = REQUIRED.filter((name) => typeof api[name] !== 'function');
    if (missing.length > 0) {
        throw new Error(
            `the installed @fedimint/core-web lacks ${missing.join(', ')}: install the escrow-enabled SDK build this app targets (see web/README.md)`
        );
    }
    return api as unknown as SdkApi;
}
