/** The agent: provides bitcoin (as Fedimint funder), receives simulated fiat. */
import { discoverDescriptor } from '../lib/discovery';
import type { NostrService } from '../lib/nostr';
import { base64ToBytes, verifyQuote } from '../lib/operator';
import { OperatorClient, type OperatorInfo } from '../lib/operator';
import { envelope, receivePrivate, sendPrivate, type PrivateTerms } from '../lib/private';
import {
    KIND,
    PRIVATE_TERMS,
    PROFILE,
    QUOTE,
    amountSats,
    coordinateOf,
    parseDescriptor,
    parseRoot,
    sign,
    stateLabel,
    validateBundle,
    type Root,
} from '../lib/pontmore';
import { chainReport, claimPayout, nowSecs, post, pubkeyOf, sats, securedEscrow, waitPhase, waitWall, type Session } from './session';
import { loadState, saveState } from './store';

/** PIP-00: announce `pontmore/swap@1` and point at the operator's descriptor. */
export async function publish(s: Session, operatorUrl: string): Promise<void> {
    const info: OperatorInfo = await new OperatorClient(operatorUrl).info();
    const [, publisher, d] = info.descriptor_coordinate.split(/:(.*?):(.*)/s);
    const descriptorEvent = await s.nostr.current(KIND.descriptor, publisher, d);
    if (!descriptorEvent) throw new Error("the operator's descriptor is not on the relay");
    const found = await discoverDescriptor(descriptorEvent, { ...s.options, operatorUrl });
    const content = JSON.stringify({ version: 1, capabilities: [PROFILE] });
    const tags = [
        ['d', 'agent'],
        ['t', 'agent'],
        ['t', `pontmore-capability:${PROFILE}`],
        ['a', coordinateOf(found.descriptor), '', 'escrow'],
    ];
    await s.nostr.publish(sign(s.secretKey, KIND.agent, content, tags, nowSecs()));
    s.log(`agent ${pubkeyOf(s)} announces ${PROFILE}, escrow ${coordinateOf(found.descriptor)}`);
}

/** Roots that name this agent, newest first. Anyone can post one: they are proposals, not trust. */
export async function listProposals(nostr: NostrService, me: string): Promise<{ root: Root; id: string }[]> {
    const events = await nostr.query({ kinds: [KIND.root], '#p': [me] });
    const out: { root: Root; id: string }[] = [];
    for (const ev of events) {
        try {
            const root = parseRoot(ev);
            if (root.participants.agent === me) out.push({ root, id: ev.id });
        } catch {
            /* not a valid root */
        }
    }
    return out.sort((a, b) => b.root.createdAt - a.root.createdAt);
}

/** Verifies everything the profile requires before `core/accept`. */
export async function accept(s: Session, rootId: string): Promise<void> {
    const bundle = await s.nostr.chain(rootId);
    const root = parseRoot(bundle.root);
    if (root.participants.agent !== pubkeyOf(s)) throw new Error('this coordination does not bind my key as swap/agent');
    if (root.content.terms.direction !== 'fiat_to_btc') throw new Error('this demo only does fiat_to_btc');

    // the committed bytes, sent privately by the proposer
    const msgs = await receivePrivate(s.nostr, s.secretKey, rootId);
    const m = msgs.find((x) => x.sender === root.proposer && x.env.type === 'terms');
    if (!m || m.env.type !== 'terms') throw new Error("the proposer's private terms have not arrived");
    const termsBytes = base64ToBytes(m.env.terms_b64);
    const { bytes: quoteBytes, quote } = verifyQuote(root.participants.escrow, m.env.quote_b64, m.env.quote_signature);
    bundle.committed = {
        [PRIVATE_TERMS]: new TextDecoder().decode(termsBytes),
        [QUOTE]: new TextDecoder().decode(quoteBytes),
    };
    const report = validateBundle(bundle);
    s.log('root valid; private terms and quote match their commitments (sha256 over the exact bytes)');

    const terms: PrivateTerms = JSON.parse(new TextDecoder().decode(termsBytes));
    if (terms.profile !== PROFILE || terms.customer !== root.participants.customer || terms.agent !== root.participants.agent) {
        throw new Error('the private terms name other participants');
    }
    if (quote.amount_msat !== amountSats(root) * 1000 || quote.valid_until <= nowSecs()) throw new Error('the quote does not match the root terms or has expired');
    s.log(`quote signature verifies, matches the root amount, valid for ${quote.valid_until - nowSecs()}s more`);

    // the descriptor must still be current, and the operator must be who the root says
    const pinned = parseDescriptor(bundle.descriptor);
    const current = await s.nostr.current(KIND.descriptor, pinned.publisher, pinned.d);
    if (current?.id !== bundle.descriptor.id) throw new Error('the pinned descriptor revision is no longer current');
    const found = await discoverDescriptor(bundle.descriptor, s.options);
    if (found.info.escrow_pubkey !== root.participants.escrow || found.info.resolver_pubkey !== root.participants.resolver) {
        throw new Error('the root binds escrow/resolver keys the service does not announce');
    }
    s.log('descriptor current; operator keys in the root equal /v1/info; schema validated');

    if (report.state.phase !== 'proposed' || nowSecs() >= root.content.expires_at) {
        throw new Error(`cannot accept: the swap is ${stateLabel(report.state)}`);
    }
    await post(s, rootId, report.tip, { name: 'core/accept' });

    const state = loadState('agent');
    state.coords[rootId] = {
        termsB64: m.env.terms_b64,
        quoteB64: m.env.quote_b64,
        quoteSignature: m.env.quote_signature,
        recipientKey: terms.fedimint_recipient_key,
        operatorUrl: found.operatorUrl,
    };
    saveState('agent', state);
}

/** Locks the bitcoin: creates the contract, registers it, tells the customer. */
export async function fund(s: Session, rootId: string, marginSecs = 60): Promise<void> {
    const state = loadState('agent');
    const c = state.coords[rootId];
    if (!c) throw new Error('not accepted by this agent yet');
    const report = await waitPhase(s, rootId, 'accepted', 30);
    const { quote } = verifyQuote(report.root.participants.escrow, c.quoteB64, c.quoteSignature);
    const confirmBy = report.root.content.terms.deadlines.fiat_confirm_by;
    if (s.wallet.federationId !== quote.federation_id) throw new Error('this wallet is in another federation than the quote names');

    const before = await s.wallet.balanceMsat();
    s.log(`locking ${sats(quote.amount_msat)} (the federation adds a small creation fee, plus mint fees)`);
    if (before < quote.amount_msat) throw new Error(`the agent wallet holds ${sats(before)} but needs more than ${sats(quote.amount_msat)}: fund it first`);
    const created = await s.wallet.createEscrow({
        recipientKey: c.recipientKey,
        arbiterKey: quote.arbiter_key,
        arbiterFeeMsat: quote.arbiter_fee_msat,
        feeKeys: quote.fee_keys,
        amountMsat: quote.amount_msat,
        // a margin after fiat_confirm_by, so a late release can still be redeemed
        timeoutSecs: Math.max(1, confirmBy + marginSecs - nowSecs()),
        resolutionPeriodSecs: 600,
    });
    s.log(`escrow ${created.escrowId.slice(0, 16)} created; wallet ${sats(before)} -> ${sats(await s.wallet.balanceMsat())}`);

    const registered = await new OperatorClient(c.operatorUrl).register(rootId, created.escrowId).catch((e: Error) => {
        throw new Error(`the operator refused to secure it: ${e.message}`);
    });
    s.log(`operator: ${registered.status}`);
    await sendPrivate(s.nostr, s.secretKey, report.root.participants.customer, envelope(rootId, { type: 'escrow', escrow_id: created.escrowId }));
    state.coords[rootId].escrowId = created.escrowId;
    saveState('agent', state);

    const secured = await waitPhase(s, rootId, 'secured', 30);
    if (securedEscrow(secured)?.escrowId !== created.escrowId) throw new Error('core/secure names a different escrow');
    s.log('chain: core/secure names my escrow');
}

/** Confirms the simulated fiat arrived and releases the ecash. */
export async function confirm(s: Session, rootId: string): Promise<void> {
    const c = loadState('agent').coords[rootId];
    if (!c?.escrowId) throw new Error('no escrow was created');
    const report = await waitPhase(s, rootId, 'fiat_sent', 60);
    const reference = report.state.paymentReference;
    if (!reference) throw new Error('no payment reference');
    if (nowSecs() >= report.root.content.terms.deadlines.fiat_confirm_by) throw new Error('fiat_confirm_by has passed; the customer may dispute');
    s.log(`[SIMULATED] fiat receipt checked for payment reference ${reference}`);
    const confirmed = await post(s, rootId, report.tip, { name: 'swap/fiat_confirmed', paymentReference: reference });
    await post(s, rootId, confirmed.id, { name: 'core/authorize_settlement' });

    // only after the public authorisation: the bearer signature goes out privately
    const signature = await s.wallet.signRelease(c.escrowId);
    await sendPrivate(s.nostr, s.secretKey, report.root.participants.customer, envelope(rootId, { type: 'release', escrow_id: c.escrowId, signature }));
    s.log('release signature sent privately to the customer (never in a public event)');
}

/** Nobody paid: authorise the refund as soon as fiat_pay_by has passed. */
export async function authorizeRefund(s: Session, rootId: string): Promise<void> {
    const first = (await chainReport(s, rootId)).report;
    await waitWall(s, 'fiat_pay_by', first.root.content.terms.deadlines.fiat_pay_by);
    const { report } = await chainReport(s, rootId);
    if (report.state.phase !== 'secured' || report.state.disputed) throw new Error(`no refund to authorise: the chain is ${stateLabel(report.state)}`);
    s.log('fiat_pay_by passed with no swap/fiat_sent');
    await post(s, rootId, report.tip, { name: 'core/authorize_refund' });
    s.log('note: Fedimint has no unilateral refund before the contract timeout; next is "engage arbiter"');
}

/** After the contract timeout, bring in the arbiter. */
export async function engage(s: Session, rootId: string): Promise<void> {
    const c = loadState('agent').coords[rootId];
    if (!c?.escrowId) throw new Error('no escrow');
    await s.wallet.engageArbiter(c.escrowId, s.log);
    s.log('arbiter engaged on the federation; the operator now rules');
}

export async function claim(s: Session, rootId: string, waitSecs = 240): Promise<void> {
    const c = loadState('agent').coords[rootId];
    if (!c?.escrowId) throw new Error('no escrow');
    await claimPayout(s, c.escrowId, waitSecs);
}
