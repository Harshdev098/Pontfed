/**
 * `?preview=customer|agent&step=N`: the real UI on canned data, with no relay,
 * wallet or network. Chains come from the test fixtures (real signed events).
 * For looking around and for screenshots; nothing here is used by the app.
 */
import { useMemo } from 'react';
import happy from '../../tests/fixtures/valid_happy_chain.json';
import NostrContext from '../context/Nostr';
import WalletManagerContext from '../context/WalletManager';
import { NostrService } from '../lib/nostr';
import type { ContractView, EscrowBackend } from '../lib/escrow';
import { parseRoot, type Bundle } from '../lib/pontmore';
import { Banner } from '../components/ui';
import { Workspace } from '../App';
import type { RoleName } from '../services/session';

class PreviewNostr extends NostrService {
    constructor(private bundle: Bundle) {
        super('preview://canned');
    }
    async chain(): Promise<Bundle> {
        return this.bundle;
    }
    async query() {
        return [];
    }
    async publish() {}
}

function contractFor(step: number, root: ReturnType<typeof parseRoot>): ContractView | null {
    if (step < 2) return null;
    return {
        escrowId: 'ab'.repeat(32),
        federationId: 'cd'.repeat(32),
        funderKey: '02' + '11'.repeat(32),
        recipientKey: '02' + '22'.repeat(32),
        arbiterKey: '02' + '33'.repeat(32),
        feeKeys: ['02' + '44'.repeat(32)],
        amountMsat: Number(root.content.terms.bitcoin.amount) * 1000,
        arbiterFeeMsat: 500_000,
        timeout: root.content.terms.deadlines.fiat_confirm_by + 60,
        resolutionPeriod: 600,
        fallback: 'refund',
        status: step >= 6 ? 'released' : 'active',
    };
}

const PreviewApp: React.FC = () => {
    const params = new URLSearchParams(window.location.search);
    const role: RoleName = params.get('preview') === 'agent' ? 'agent' : 'customer';
    const step = Math.min(6, Math.max(0, Number(params.get('step') ?? 3)));

    const value = useMemo(() => {
        // actions: accept, secure, fiat_sent, fiat_confirmed, authorize_settlement, settle
        const bundle: Bundle = { ...(happy as unknown as Bundle), actions: (happy as unknown as Bundle).actions.slice(0, step) };
        const root = parseRoot(bundle.root);
        const me = role === 'agent' ? root.participants.agent : root.participants.customer;
        localStorage.setItem(`pontfed:${role}:lastRoot`, root.id);
        localStorage.setItem('pontfed:agent:published', 'yes');
        localStorage.setItem(
            'pontfed:customer:state',
            JSON.stringify({ coords: {}, quote: { agent: root.participants.agent, operatorUrl: '', quoteB64: '', signature: '', info: {}, descriptor: bundle.descriptor } })
        );
        const contract = contractFor(step, root);
        const backend = {
            federationId: 'cd'.repeat(32),
            balanceMsat: async () => (step >= 6 && role === 'customer' ? 59_994_238 : role === 'agent' ? 39_997_440 : 0),
            contract: async () => contract,
        } as unknown as EscrowBackend;
        return { nostr: new PreviewNostr(bundle), me, backend };
    }, [role, step]);

    return (
        <>
            <Banner preview />
            <NostrContext.Provider value={{ nostr: value.nostr, role, secretKey: new Uint8Array(32), pubkey: value.me }}>
                <WalletManagerContext.Provider value={{ backend: value.backend, balanceMsat: role === 'agent' ? 39_997_440 : step >= 6 ? 59_994_238 : 0, refreshBalance: async () => {} }}>
                    <Workspace config={{ operatorUrl: 'http://127.0.0.1:7878', allowLocalSchema: true }} onReset={() => (window.location.href = window.location.pathname)} />
                </WalletManagerContext.Provider>
            </NostrContext.Provider>
        </>
    );
};

export default PreviewApp;
