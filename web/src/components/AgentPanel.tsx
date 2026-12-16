import { useCallback, useEffect, useState } from 'react';
import { Gavel, Lock, Megaphone, ShieldCheck, Undo2 } from 'lucide-react';
import { accept, authorizeRefund, claim, confirm, engage, fund, listProposals, publish } from '../services/agent';
import type { DiscoveryOptions } from '../lib/discovery';
import type { Root } from '../lib/pontmore';
import { useNostr } from '../context/Nostr';
import { useRunner } from '../services/useRunner';
import { isRootId, useCoordination } from '../hooks/useCoordination';
import { frozen, isDead, reached } from '../services/steps';
import { LogPanel } from './LogPanel';
import { ChainView } from './ChainView';
import { Button, Card, CopyChip, Field, StepCard, inputClass, short, type StepState } from './ui';

const LAST_ROOT = 'pontfed:agent:lastRoot';
const PUBLISHED = 'pontfed:agent:published';
const state = (done: boolean, active: boolean): StepState => (done ? 'done' : active ? 'active' : 'idle');

/** The agent: provides bitcoin (as Fedimint funder), receives simulated fiat. */
export const AgentPanel: React.FC<{ options: DiscoveryOptions; defaultOperatorUrl: string }> = ({ options, defaultOperatorUrl }) => {
    const { run, busy, lines } = useRunner(options);
    const { nostr, pubkey } = useNostr();
    const [operatorUrl, setOperatorUrl] = useState(defaultOperatorUrl);
    const [proposals, setProposals] = useState<{ root: Root; id: string }[]>([]);
    const [rootId, setRootId] = useState(() => localStorage.getItem(LAST_ROOT) ?? '');
    const { report, contract, error } = useCoordination(rootId);
    const off = busy !== null;
    const published = localStorage.getItem(PUBLISHED) === 'yes';

    useEffect(() => {
        if (isRootId(rootId)) localStorage.setItem(LAST_ROOT, rootId);
    }, [rootId]);

    const refresh = useCallback(async () => {
        try {
            setProposals(await listProposals(nostr, pubkey));
        } catch {
            /* relay hiccup: the next poll retries */
        }
    }, [nostr, pubkey]);

    useEffect(() => {
        void refresh();
        const timer = setInterval(() => void refresh(), 5000);
        return () => clearInterval(timer);
    }, [refresh]);

    const phase = report?.state.phase;
    const live = !isDead(report) && !frozen(report);
    const final = contract && ['released', 'refunded', 'split'].includes(contract.status);

    return (
        <div className="grid gap-6 xl:grid-cols-[minmax(0,26rem)_minmax(0,1fr)]">
            <div className="space-y-3">
                <p className="px-1 text-sm leading-relaxed text-slate-400">
                    You are the <strong className="text-slate-200">agent</strong>: you have bitcoin and take fiat for it, like a mobile-money agent. You lock the bitcoin first, so the customer can pay without trusting you.
                </p>

                <StepCard n={1} title="Announce what you offer" state={state(published, !published)} summary="Publishes your Nostr definition: you support pontmore/swap@1 and use this operator's escrow.">
                    <div className="flex flex-wrap items-center gap-2 text-xs text-slate-400">
                        Your public key, for the customer: <CopyChip value={pubkey} />
                    </div>
                    <Field label="Operator URL">
                        <input className={inputClass} value={operatorUrl} onChange={(e) => setOperatorUrl(e.target.value.trim())} />
                    </Field>
                    <Button
                        icon={<Megaphone className="h-4 w-4" />}
                        disabled={off}
                        onClick={async () => {
                            const ok = await run('Publish the agent definition (PIP-00)', (s) => publish(s, operatorUrl).then(() => true));
                            if (ok) localStorage.setItem(PUBLISHED, 'yes');
                        }}
                    >
                        Publish pontmore/swap@1
                    </Button>
                </StepCard>

                <StepCard n={2} title="Pick a proposal and accept" state={state(reached(report, 'accepted'), published && phase === 'proposed' && live)} summary="Proposals are not trusted. Accepting first verifies the signatures, commitments, quote, escrow service and deadlines.">
                    {proposals.length === 0 && <p className="rounded-lg border border-dashed border-white/10 p-3 text-center text-xs text-slate-500">No proposals name you yet.</p>}
                    <div className="space-y-2">
                        {proposals.map(({ root, id }) => (
                            <button
                                key={id}
                                onClick={() => setRootId(id)}
                                className={`flex w-full items-center justify-between rounded-lg border px-3 py-2 text-left text-xs transition ${
                                    id === rootId ? 'border-indigo-400/50 bg-indigo-500/10' : 'border-white/10 bg-white/5 hover:bg-white/10'
                                }`}
                            >
                                <span className="font-mono text-slate-300">{short(id)}</span>
                                <span className="text-slate-400">
                                    {Number(root.content.terms.bitcoin.amount).toLocaleString()} sat · {root.content.terms.fiat.amount} {root.content.terms.fiat.currency}
                                </span>
                            </button>
                        ))}
                    </div>
                    <Button icon={<ShieldCheck className="h-4 w-4" />} disabled={off || phase !== 'proposed' || !live} onClick={() => run('Verify and accept the proposal', (s) => accept(s, rootId))}>
                        Verify and accept
                    </Button>
                </StepCard>

                <StepCard n={3} title="Lock the bitcoin" state={state(reached(report, 'secured'), phase === 'accepted' && live)} summary="Creates the escrow contract on the federation and registers it. The operator then posts core/secure.">
                    <Button icon={<Lock className="h-4 w-4" />} disabled={off || phase !== 'accepted' || !live} onClick={() => run('Lock the bitcoin and register the escrow', (s) => fund(s, rootId))}>
                        Lock bitcoin
                    </Button>
                </StepCard>

                <StepCard n={4} title="Confirm the fiat and release" state={state(reached(report, 'settlement_authorized'), phase === 'fiat_sent' && live)} summary="When the (simulated) fiat has arrived: confirm it, authorise settlement, and send the release signature privately.">
                    <Button disabled={off || phase !== 'fiat_sent' || !live} onClick={() => run('Confirm fiat and release', (s) => confirm(s, rootId))}>
                        Confirm fiat and release
                    </Button>
                </StepCard>

                <Card title="If nobody pays">
                    <p className="text-xs leading-relaxed text-slate-400">After the pay-by deadline you can authorise a refund. Fedimint then needs the contract timeout to pass before the arbiter can rule.</p>
                    <div className="flex flex-wrap gap-2">
                        <Button tone="plain" icon={<Undo2 className="h-4 w-4" />} disabled={off || phase !== 'secured' || !live} onClick={() => run('Authorise the refund', (s) => authorizeRefund(s, rootId))}>
                            Authorise refund
                        </Button>
                        <Button tone="danger" icon={<Gavel className="h-4 w-4" />} disabled={off || (phase !== 'refund_authorized' && !report?.state.disputed)} onClick={() => run('Engage the arbiter', (s) => engage(s, rootId))}>
                            Engage arbiter
                        </Button>
                        <Button tone="plain" disabled={off || !final} onClick={() => run('Claim the payout', (s) => claim(s, rootId))}>
                            Claim payout
                        </Button>
                    </div>
                </Card>
            </div>

            <div className="space-y-4">
                <ChainView rootId={rootId} onRootId={setRootId} report={report} contract={contract} error={error} me={pubkey} />
                <LogPanel lines={lines} busy={busy} />
            </div>
        </div>
    );
};
