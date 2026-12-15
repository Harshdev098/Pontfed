/**
 * The only file that knows how the Fedimint SDK's escrow service looks.
 *
 * `EscrowServiceLike` mirrors the `EscrowService` class of the escrow-enabled
 * @fedimint/core-web build (the published 0.1.3 package does NOT include it).
 * Everything else in the app talks to `EscrowBackend`, so a change of SDK shape
 * is a change in this file.
 *
 * Wire formats follow the Rust serde types of the module: amounts are msats as
 * numbers, durations are `{ secs, nanos }`, outcomes and fallbacks are the bare
 * variant names, keys are 33-byte compressed hex.
 */
import type { SdkWallet } from './sdk';
import logger from '../utils/Logger';

export type ContractStatus = 'active' | 'disputed' | 'released' | 'refunded' | 'split';

/** What the federation says about one contract, normalised from the SDK JSON. */
export interface ContractView {
    escrowId: string;
    federationId: string;
    funderKey: string;
    recipientKey: string;
    arbiterKey: string;
    feeKeys: string[];
    amountMsat: number;
    arbiterFeeMsat: number;
    timeout: number;
    resolutionPeriod: number;
    fallback: 'refund' | 'split' | 'swap_arbiter';
    status: ContractStatus;
    resolveBy?: number;
}

export interface NewEscrow {
    recipientKey: string;
    arbiterKey: string;
    arbiterFeeMsat: number;
    feeKeys: string[];
    amountMsat: number;
    /** Seconds from now (federation clock) until the contract timeout. */
    timeoutSecs: number;
    resolutionPeriodSecs: number;
}

export interface Expected {
    federationId: string;
    recipientKey: string;
    arbiterKey: string;
    arbiterFeeMsat: number;
    feeKeys: string[];
    amountMsat: number;
    timeoutMin: number;
    timeoutMax: number;
    resolutionMin: number;
    resolutionMax: number;
}

/** Every way `c` differs from `e`. Empty means it conforms. The same checks the
 * operator makes before `core/secure`, and the customer makes before paying. */
export function mismatches(c: ContractView, e: Expected): string[] {
    const bad: string[] = [];
    const check = (ok: boolean, what: string) => ok || bad.push(what);
    check(c.status === 'active', 'contract is not Active');
    check(c.federationId === e.federationId, 'federation id differs');
    check(c.recipientKey === e.recipientKey, "recipient key is not the customer's");
    check(c.arbiterKey === e.arbiterKey, 'arbiter key is not the quoted one');
    check(c.arbiterFeeMsat === e.arbiterFeeMsat, 'arbiter fee differs from the quote');
    check(JSON.stringify(c.feeKeys) === JSON.stringify(e.feeKeys), 'fee keys differ from the quote');
    check(c.amountMsat === e.amountMsat, 'amount differs from the root bitcoin amount');
    check(c.fallback === 'refund', 'fallback is not Refund');
    check(c.timeout >= e.timeoutMin && c.timeout <= e.timeoutMax, 'timeout is outside the schema limits');
    check(c.resolutionPeriod >= e.resolutionMin && c.resolutionPeriod <= e.resolutionMax, 'resolution period is outside the schema limits');
    return bad;
}

/** The slice of the SDK's `EscrowService` this app calls. */
export interface EscrowServiceLike {
    getEscrowPubkey(): Promise<string>;
    getArbiterFeePubkey(): Promise<string>;
    createContract(p: {
        recipientKey: string;
        arbiterKey: string;
        arbiterFee: number;
        amountMsats: number;
        timeout: unknown;
        arbiterFeeKeys: string[];
        resolutionPeriod: unknown;
        defaultFallback: unknown;
    }): Promise<{ operation_id: string; escrow_id: string; contract_hash: string; timeout: number }>;
    getContract(escrowId: string): Promise<unknown | null>;
    getClaimPool(escrowId: string): Promise<{ claimer: [string, number][] } | null>;
    resolveEscrow(escrowId: string, signature: string): Promise<string>;
    engageArbiter(escrowId: string): Promise<string>;
    triggerFallback(escrowId: string): Promise<string>;
    claimPayout(escrowId: string): Promise<string>;
    signResolutionMessage(escrowId: string, outcome: unknown): Promise<string>;
    subscribeEscrowCreation(operationId: string, onSuccess: (s: unknown) => void, onError: (e: string) => void): Promise<unknown>;
    subscribeEscrowResolution(operationId: string, onSuccess: (s: unknown) => void, onError: (e: string) => void): Promise<unknown>;
    subscribeClaimPayout(operationId: string, onSuccess: (s: unknown) => void, onError: (e: string) => void): Promise<unknown>;
}

export interface EscrowBackend {
    readonly federationId: string;
    balanceMsat(): Promise<number>;
    escrowPubkey(): Promise<string>;
    arbiterFeePubkey(): Promise<string>;
    createEscrow(p: NewEscrow): Promise<{ escrowId: string; timeout: number }>;
    contract(escrowId: string): Promise<ContractView | null>;
    claimPool(escrowId: string): Promise<[string, number][]>;
    /** The funder's release signature: a bearer authorisation, send it privately. */
    signRelease(escrowId: string): Promise<string>;
    /** Recipient submits the release; resolves with msats gained once the ecash arrived. */
    release(escrowId: string, signature: string): Promise<number>;
    /** Retries until the federation clock passes the contract timeout. */
    engageArbiter(escrowId: string, onWait?: (msg: string) => void): Promise<void>;
    triggerFallback(escrowId: string): Promise<void>;
    claim(escrowId: string): Promise<number>;
}

const duration = (secs: number) => ({ secs, nanos: 0 });
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function isFailed(state: unknown): state is { Failed: { reason: string } } {
    return typeof state === 'object' && state !== null && 'Failed' in state;
}

/** Subscribes and resolves on the first state `isFinal` accepts; rejects on `Failed`. */
function awaitFinal(
    subscribe: (onSuccess: (s: unknown) => void, onError: (e: string) => void) => Promise<unknown>,
    isFinal: (s: unknown) => boolean
): Promise<unknown> {
    return new Promise((resolve, reject) => {
        let cancel: unknown;
        let done = false;
        const finish = (fn: () => void) => {
            if (done) return;
            done = true;
            if (typeof cancel === 'function') cancel();
            fn();
        };
        subscribe(
            (state) => {
                logger.log('escrow state', state);
                if (isFailed(state)) finish(() => reject(new Error(`federation refused: ${state.Failed.reason}`)));
                else if (isFinal(state)) finish(() => resolve(state));
            },
            (error) => finish(() => reject(new Error(error)))
        ).then((c) => {
            cancel = c;
            if (done && typeof c === 'function') c();
        }, reject);
    });
}

function normalise(raw: any): ContractView {
    const s = raw.status;
    const key = typeof s === 'string' ? s : Object.keys(s)[0];
    const fb = raw.default_fallback;
    return {
        escrowId: raw.escrow_id,
        federationId: raw.federation_id,
        funderKey: raw.funder_key,
        recipientKey: raw.recipient_key,
        arbiterKey: raw.arbiter_key,
        feeKeys: raw.arbiter_fee_key,
        amountMsat: Number(raw.amount),
        arbiterFeeMsat: Number(raw.arbiter_fee),
        timeout: Number(raw.timeout),
        resolutionPeriod: Number(raw.resolution_period),
        fallback: fb === 'Refund' ? 'refund' : 'Split' in fb ? 'split' : 'swap_arbiter',
        status: key.toLowerCase() as ContractStatus,
        resolveBy: key === 'Disputed' ? Number(s.Disputed.resolve_by) : undefined,
    };
}

export class SdkEscrowBackend implements EscrowBackend {
    private escrow: EscrowServiceLike;
    readonly federationId: string;

    constructor(private wallet: SdkWallet) {
        const escrow = wallet.escrow;
        if (!escrow) {
            throw new Error('this @fedimint/core-web build has no escrow service: use the escrow-enabled SDK (the published 0.1.3 has none)');
        }
        this.escrow = escrow;
        this.federationId = wallet.federationId;
    }

    async balanceMsat(): Promise<number> {
        return Number(await this.wallet.balance.getBalance());
    }

    escrowPubkey = () => this.escrow.getEscrowPubkey();
    arbiterFeePubkey = () => this.escrow.getArbiterFeePubkey();

    async createEscrow(p: NewEscrow): Promise<{ escrowId: string; timeout: number }> {
        const created = await this.escrow.createContract({
            recipientKey: p.recipientKey,
            arbiterKey: p.arbiterKey,
            arbiterFee: p.arbiterFeeMsat,
            amountMsats: p.amountMsat,
            timeout: duration(p.timeoutSecs),
            arbiterFeeKeys: p.feeKeys,
            resolutionPeriod: duration(p.resolutionPeriodSecs),
            defaultFallback: 'Refund',
        });
        await awaitFinal(
            (ok, err) => this.escrow.subscribeEscrowCreation(created.operation_id, ok, err),
            (s) => s === 'Active'
        );
        return { escrowId: created.escrow_id, timeout: created.timeout };
    }

    async contract(escrowId: string): Promise<ContractView | null> {
        const raw = await this.escrow.getContract(escrowId);
        return raw ? normalise(raw) : null;
    }

    async claimPool(escrowId: string): Promise<[string, number][]> {
        const pool = await this.escrow.getClaimPool(escrowId);
        return (pool?.claimer ?? []).map(([k, a]) => [k, Number(a)]);
    }

    signRelease = (escrowId: string) => this.escrow.signResolutionMessage(escrowId, 'Release');

    async release(escrowId: string, signature: string): Promise<number> {
        const before = await this.balanceMsat();
        const op = await this.escrow.resolveEscrow(escrowId, signature);
        await awaitFinal(
            (ok, err) => this.escrow.subscribeEscrowResolution(op, ok, err),
            (s) => s === 'Released'
        );
        // the stream says Released when the transaction is accepted, before the notes are spendable
        return this.waitBalanceAbove(before);
    }

    async engageArbiter(escrowId: string, onWait: (msg: string) => void = () => {}): Promise<void> {
        for (let attempt = 0; ; attempt++) {
            try {
                const op = await this.escrow.engageArbiter(escrowId);
                await awaitFinal(
                    (ok, err) => this.escrow.subscribeEscrowResolution(op, ok, err),
                    (s) => s === 'Disputed'
                );
                return;
            } catch (e) {
                // the client checks the rules first; the federation clock moves in minute steps
                if (!String((e as Error).message ?? e).includes('Timeout not reached') || attempt > 120) throw e;
                if (attempt % 6 === 0) onWait('the federation clock has not reached the contract timeout yet');
                await sleep(5000);
            }
        }
    }

    async triggerFallback(escrowId: string): Promise<void> {
        const op = await this.escrow.triggerFallback(escrowId);
        await awaitFinal(
            (ok, err) => this.escrow.subscribeEscrowResolution(op, ok, err),
            (s) => s === 'Refunded' || s === 'Split' || s === 'Disputed'
        );
    }

    async claim(escrowId: string): Promise<number> {
        const before = await this.balanceMsat();
        const op = await this.escrow.claimPayout(escrowId);
        await awaitFinal(
            (ok, err) => this.escrow.subscribeClaimPayout(op, ok, err),
            (s) => s === 'Claimed'
        );
        return Math.max(0, (await this.balanceMsat()) - before);
    }

    private async waitBalanceAbove(before: number): Promise<number> {
        for (let i = 0; i < 120; i++) {
            const now = await this.balanceMsat();
            if (now > before) return now - before;
            await sleep(500);
        }
        throw new Error('the ecash did not arrive in the wallet');
    }
}
