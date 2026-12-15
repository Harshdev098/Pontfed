/** The customer: sends simulated fiat, receives bitcoin as ecash. */
import { bytesToHex, randomBytes } from '@noble/hashes/utils';
import { discoverAgent } from '../lib/discovery';
import { mismatches, type Expected } from '../lib/escrow';
import { bytesToBase64, verifyQuote } from '../lib/operator';
import { envelope, receivePrivate, sendPrivate, type PrivateTerms } from '../lib/private';
import {
    COMMITMENT_ALGORITHM,
    KIND,
    PRIVATE_TERMS,
    PROFILE,
    QUOTE,
    amountSats,
    buildRoot,
    bytesOf,
    commitmentOver,
    parseDescriptor,
    stateLabel,
    type RootContent,
} from '../lib/pontmore';
import { chainReport, claimPayout, nowSecs, post, pubkeyOf, sats, securedEscrow, sleep, waitPhase, waitWall, type Session } from './session';
import { loadState, saveState } from './store';

const TIMEOUT_MAX_AFTER_CONFIRM_SECS = 3600;
const RESOLUTION_MIN_SECS = 600;
const RESOLUTION_MAX_SECS = 86400;

/** Discover the agent's escrow service (PIP-00, PIP-01) and get a signed quote. */
export async function quote(s: Session, agentPubkey: string, amountSatsWanted: number): Promise<void> {
    s.log("discovering the agent's escrow service (PIP-00, PIP-01)");
    const d = await discoverAgent(s.nostr, agentPubkey, s.options);
    s.log(`descriptor ok: fedimint_escrow, schema validated, operator at ${d.operatorUrl}`);
    s.log(`operator escrow key = descriptor publisher = ${d.info.escrow_pubkey.slice(0, 8)}`);

    const response = await d.operator.quote(amountSatsWanted);
    const { quote: q } = verifyQuote(d.descriptor.publisher, response.quote_b64, response.signature);
    s.log('quote signature verifies over the exact bytes');
    if (q.amount_msat !== amountSatsWanted * 1000) throw new Error('the quote is for another amount');
    if (q.federation_id !== d.info.federation_id || q.arbiter_key !== d.info.arbiter_key) throw new Error('the quote disagrees with /v1/info');
    if (q.valid_until < nowSecs() + 60) throw new Error('the quote is about to expire');
    if (s.wallet.federationId !== q.federation_id) {
        throw new Error('this wallet joined a different federation than the quote names: join the federation of the invite code in the quote');
    }
    s.log(`quote: ${sats(q.amount_msat)} locked, arbiter fee ${sats(q.arbiter_fee_msat)} (taken from the amount only if the arbiter rules), valid ${q.valid_until - nowSecs()}s`);

    const state = loadState('customer');
    state.quote = {
        agent: agentPubkey,
        operatorUrl: d.operatorUrl,
        quoteB64: response.quote_b64,
        signature: response.signature,
        info: d.info,
        descriptor: d.descriptorEvent,
    };
    saveState('customer', state);
}

export interface ProposeOptions {
    acceptSecs: number;
    paySecs: number;
    confirmSecs: number;
    fiat: string;
    currency: string;
}

/** Post the coordination root (swap proposal) and send the private terms. */
export async function propose(s: Session, o: ProposeOptions): Promise<string> {
    const state = loadState('customer');
    const saved = state.quote;
    if (!saved) throw new Error('no quote yet: get a quote first');
    const { bytes: quoteBytes, quote: q } = verifyQuote(saved.descriptor.pubkey, saved.quoteB64, saved.signature);
    const descriptor = parseDescriptor(saved.descriptor);
    const current = await s.nostr.current(KIND.descriptor, descriptor.publisher, descriptor.d);
    if (current?.id !== descriptor.id) throw new Error('the descriptor was replaced since the quote: ask for a new quote');

    const t0 = nowSecs();
    if (q.valid_until <= t0 + o.acceptSecs) throw new Error('the quote expires before the agent can accept: use a shorter accept time');
    if (!(o.acceptSecs < o.paySecs && o.paySecs < o.confirmSecs)) throw new Error('need accept < pay < confirm');

    const me = pubkeyOf(s);
    // the exact bytes the root commits to; no root id inside, see lib/private.ts
    const terms: PrivateTerms = {
        version: 1,
        profile: PROFILE,
        commitment_scheme: COMMITMENT_ALGORITHM,
        customer: me,
        agent: saved.agent,
        fedimint_recipient_key: await s.wallet.escrowPubkey(),
        nonce: bytesToHex(randomBytes(16)),
    };
    const termsBytes = bytesOf(JSON.stringify(terms));
    const content: RootContent = {
        version: 2,
        profile: PROFILE,
        terms: {
            direction: 'fiat_to_btc',
            fiat: { currency: o.currency, amount: o.fiat },
            bitcoin: { amount: String(q.amount_msat / 1000), unit: 'sat', network: 'fedimint' },
            payment_channel: 'simulated-fiat@1',
            deadlines: { fiat_pay_by: t0 + o.paySecs, fiat_confirm_by: t0 + o.confirmSecs },
        },
        expires_at: t0 + o.acceptSecs,
        commitments: { [PRIVATE_TERMS]: commitmentOver(termsBytes), [QUOTE]: commitmentOver(quoteBytes) },
    };
    const participants = { agent: saved.agent, customer: me, escrow: saved.info.escrow_pubkey, resolver: saved.info.resolver_pubkey };
    const root = buildRoot(s.secretKey, participants, content, descriptor, t0);
    await s.nostr.publish(root);

    const env = envelope(root.id, { type: 'terms', terms_b64: bytesToBase64(termsBytes), quote_b64: saved.quoteB64, quote_signature: saved.signature });
    await sendPrivate(s.nostr, s.secretKey, saved.agent, env);
    // the operator needs the customer's Fedimint key too, to check the contract
    await sendPrivate(s.nostr, s.secretKey, saved.info.escrow_pubkey, env);

    state.coords[root.id] = {
        termsB64: bytesToBase64(termsBytes),
        quoteB64: saved.quoteB64,
        quoteSignature: saved.signature,
        recipientKey: terms.fedimint_recipient_key,
        operatorUrl: saved.operatorUrl,
    };
    saveState('customer', state);
    s.log(`proposed ${o.fiat} ${o.currency} for ${q.amount_msat / 1000} sat (SIMULATED fiat)`);
    s.log(`deadlines: accept ${o.acceptSecs}s, fiat_pay_by ${o.paySecs}s, fiat_confirm_by ${o.confirmSecs}s`);
    s.log('private terms sent to the agent and the operator (gift wrap)');
    s.log(`coordination ${root.id}`);
    return root.id;
}

/** Checks the contract the agent made against everything the customer agreed
 * to, then posts `swap/fiat_sent`. Never pays on the operator's word alone. */
export async function pay(s: Session, rootId: string): Promise<void> {
    const state = loadState('customer');
    const c = state.coords[rootId];
    if (!c) throw new Error("this coordination is not in the customer's state");
    const report = await waitPhase(s, rootId, 'secured', 60);
    const root = report.root;

    const fromAgent = await receivePrivate(s.nostr, s.secretKey, rootId);
    const sent = fromAgent.find((m) => m.sender === root.participants.agent && m.env.type === 'escrow');
    if (!sent || sent.env.type !== 'escrow') throw new Error('the agent has not sent the escrow id yet');
    const escrowId = sent.env.escrow_id;
    const secured = securedEscrow(report);
    if (!secured) throw new Error('core/secure carries no fedimint reference');
    if (secured.escrowId !== escrowId) throw new Error('core/secure names a different escrow than the agent sent');

    const { quote: q } = verifyQuote(root.participants.escrow, c.quoteB64, c.quoteSignature);
    const confirmBy = root.content.terms.deadlines.fiat_confirm_by;
    const expected: Expected = {
        federationId: s.wallet.federationId,
        recipientKey: await s.wallet.escrowPubkey(),
        arbiterKey: q.arbiter_key,
        arbiterFeeMsat: q.arbiter_fee_msat,
        feeKeys: q.fee_keys,
        amountMsat: amountSats(root) * 1000,
        timeoutMin: confirmBy,
        timeoutMax: confirmBy + TIMEOUT_MAX_AFTER_CONFIRM_SECS,
        resolutionMin: RESOLUTION_MIN_SECS,
        resolutionMax: RESOLUTION_MAX_SECS,
    };
    if (secured.federationId !== expected.federationId) throw new Error('core/secure names another federation');
    const contract = await s.wallet.contract(escrowId);
    if (!contract) throw new Error('the federation has no such contract');
    const bad = mismatches(contract, expected);
    if (bad.length > 0) throw new Error(`NOT paying: the contract does not match the agreement:\n  - ${bad.join('\n  - ')}`);
    s.log(`contract checked against the agreement: Active, ${sats(contract.amountMsat)} locked, recipient is my key`);
    s.log('arbiter key and fee match the quote, fallback Refund, timeout within the limits');

    if (nowSecs() >= root.content.terms.deadlines.fiat_pay_by) throw new Error('fiat_pay_by has passed; swap/fiat_sent would be invalid');
    // simulated: nothing is actually sent anywhere
    const reference = `sim-${bytesToHex(randomBytes(6))}`;
    s.log(`[SIMULATED] fiat sent to the agent, opaque payment reference ${reference}`);
    await post(s, rootId, report.tip, { name: 'swap/fiat_sent', paymentReference: reference });
    state.coords[rootId].escrowId = escrowId;
    saveState('customer', state);
}

/** Takes the agent's release signature and redeems the ecash. */
export async function redeem(s: Session, rootId: string): Promise<void> {
    const c = loadState('customer').coords[rootId];
    if (!c) throw new Error('unknown coordination');
    const { report } = await chainReport(s, rootId);
    const escrowId = c.escrowId ?? securedEscrow(report)?.escrowId;
    if (!escrowId) throw new Error('no escrow id known');

    let signature: string | undefined;
    for (let i = 0; i < 60 && !signature; i++) {
        const msgs = await receivePrivate(s.nostr, s.secretKey, rootId);
        for (const m of msgs) {
            if (m.sender === report.root.participants.agent && m.env.type === 'release' && m.env.escrow_id === escrowId) signature = m.env.signature;
        }
        if (!signature) await sleep(1000);
    }
    if (!signature) throw new Error('the agent has not sent a release signature');
    s.log('release signature received privately; submitting it now (it is a bearer authorisation)');
    const got = await s.wallet.release(escrowId, signature);
    s.log(`redeemed: +${sats(got)} (mint fees took the rest of the amount)`);
}

/** The agent never confirmed: open a dispute and bring in the arbiter. */
export async function dispute(s: Session, rootId: string): Promise<void> {
    const first = (await chainReport(s, rootId)).report;
    await waitWall(s, 'fiat_confirm_by', first.root.content.terms.deadlines.fiat_confirm_by);
    const { report } = await chainReport(s, rootId);
    if (report.state.phase !== 'fiat_sent' || report.state.disputed) throw new Error(`nothing to dispute: the chain is ${stateLabel(report.state)}`);
    s.log('the agent did not confirm by fiat_confirm_by: opening a dispute');
    await post(s, rootId, report.tip, { name: 'core/open_dispute', class: 'fiat_not_received' });
    const escrowId = securedEscrow(report)?.escrowId;
    if (!escrowId) throw new Error('no escrow reference');
    await s.wallet.engageArbiter(escrowId, s.log);
    s.log('arbiter engaged on the federation; the operator now rules');
}

export async function claim(s: Session, rootId: string, waitSecs = 240): Promise<void> {
    const { report } = await chainReport(s, rootId);
    const escrowId = securedEscrow(report)?.escrowId;
    if (!escrowId) throw new Error('no escrow reference');
    await claimPayout(s, escrowId, waitSecs);
}
