import { useEffect, useState } from 'react';
import { Gavel, Search, Send, Wallet } from 'lucide-react';
import { quote, propose, pay, redeem, dispute, claim } from '../services/customer';
import type { DiscoveryOptions } from '../lib/discovery';
import { useRunner } from '../services/useRunner';
import { useNostr } from '../context/Nostr';
import { isRootId, useCoordination } from '../hooks/useCoordination';
import { loadState } from '../services/store';
import { frozen, isDead, reached } from '../services/steps';
import { LogPanel } from './LogPanel';
import { ChainView } from './ChainView';
import { Button, Card, Field, StepCard, inputClass, type StepState } from './ui';

const LAST_ROOT = 'pontfed:customer:lastRoot';
const state = (done: boolean, active: boolean): StepState => (done ? 'done' : active ? 'active' : 'idle');

/** The customer: sends simulated fiat, receives bitcoin as ecash. */
export const CustomerPanel: React.FC<{ options: DiscoveryOptions }> = ({ options }) => {
    const { run, busy, lines } = useRunner(options);
    const { pubkey } = useNostr();
    const [agent, setAgent] = useState('');
    const [amount, setAmount] = useState(60000);
    const [acceptSecs, setAcceptSecs] = useState(180);
    const [paySecs, setPaySecs] = useState(300);
    const [confirmSecs, setConfirmSecs] = useState(480);
    const [rootId, setRootId] = useState(() => localStorage.getItem(LAST_ROOT) ?? '');
    const { report, contract, error } = useCoordination(rootId);
    const off = busy !== null;

    useEffect(() => {
        if (isRootId(rootId)) localStorage.setItem(LAST_ROOT, rootId);
    }, [rootId]);

    const hasQuote = !!loadState('customer').quote;
    const hasRoot = !!report;
    const phase = report?.state.phase;
    const live = !isDead(report) && !frozen(report);
    const final = contract && ['released', 'refunded', 'split'].includes(contract.status);

    return (
        <div className="grid gap-6 xl:grid-cols-[minmax(0,26rem)_minmax(0,1fr)]">
            <div className="space-y-3">
                <p className="px-1 text-sm leading-relaxed text-slate-400">
                    You are the <strong className="text-slate-200">customer</strong>: you want bitcoin and pay fiat for it. The agent locks the bitcoin first; you only pay once you have checked that it is really locked.
                </p>

                <StepCard n={1} title="Find the agent and get a quote" state={state(hasQuote, !hasQuote)} summary="Looks up the agent's offer on Nostr, validates the escrow service, and gets an exact, signed, expiring quote.">
                    <Field label="Agent public key" hint="Hex or npub. The agent shows it in their panel.">
                        <input className={inputClass} value={agent} onChange={(e) => setAgent(e.target.value.trim())} placeholder="64 hex characters" spellCheck={false} />
                    </Field>
                    <Field label="Bitcoin amount (sat)">
                        <input type="number" className={inputClass} value={amount} onChange={(e) => setAmount(Number(e.target.value))} />
                    </Field>
                    <Button icon={<Search className="h-4 w-4" />} disabled={off || !agent} onClick={() => run('Discover the agent and get a quote', (s) => quote(s, agent, amount))}>
                        Discover and quote
                    </Button>
                </StepCard>

                <StepCard n={2} title="Propose the swap" state={state(hasRoot, hasQuote && !hasRoot)} summary="Posts the swap as a public Nostr event. The private terms go to the agent and operator, encrypted.">
                    <div className="grid grid-cols-3 gap-2">
                        <Field label="accept (s)">
                            <input type="number" className={inputClass} value={acceptSecs} onChange={(e) => setAcceptSecs(Number(e.target.value))} />
                        </Field>
                        <Field label="pay by (s)">
                            <input type="number" className={inputClass} value={paySecs} onChange={(e) => setPaySecs(Number(e.target.value))} />
                        </Field>
                        <Field label="confirm by (s)">
                            <input type="number" className={inputClass} value={confirmSecs} onChange={(e) => setConfirmSecs(Number(e.target.value))} />
                        </Field>
                    </div>
                    <Button
                        icon={<Send className="h-4 w-4" />}
                        disabled={off || !hasQuote}
                        onClick={async () => {
                            const id = await run('Post the swap proposal', (s) => propose(s, { acceptSecs, paySecs, confirmSecs, fiat: '1000', currency: 'KES' }));
                            if (id) setRootId(id);
                        }}
                    >
                        Propose
                    </Button>
                </StepCard>

                <StepCard
                    n={3}
                    title="The agent accepts and locks the bitcoin"
                    state={state(reached(report, 'secured'), hasRoot && !reached(report, 'secured') && live)}
                    summary="Nothing to do here. The operator checks the contract and publishes core/secure when the bitcoin is really locked."
                />

                <StepCard n={4} title="Check the contract, then pay" state={state(reached(report, 'fiat_sent'), phase === 'secured' && live)} summary="Verifies the contract against what you agreed before sending anything. Fiat is simulated: nothing is sent anywhere.">
                    <Button icon={<Wallet className="h-4 w-4" />} disabled={off || phase !== 'secured' || !live} onClick={() => run('Check the contract and send (simulated) fiat', (s) => pay(s, rootId))}>
                        Check contract and pay
                    </Button>
                </StepCard>

                <StepCard n={5} title="Redeem the ecash" state={state(contract?.status === 'released', reached(report, 'settlement_authorized') && !contract?.status.match(/released/))} summary="The agent confirms and sends you a release signature privately. Submitting it moves the ecash to your wallet.">
                    <Button disabled={off || !reached(report, 'settlement_authorized') || contract?.status === 'released'} onClick={() => run('Redeem the ecash', (s) => redeem(s, rootId))}>
                        Redeem ecash
                    </Button>
                </StepCard>

                <Card title="If something goes wrong">
                    <p className="text-xs leading-relaxed text-slate-400">The agent never confirmed after you paid? After the confirm deadline you can open a dispute, and the arbiter decides.</p>
                    <div className="flex flex-wrap gap-2">
                        <Button tone="danger" icon={<Gavel className="h-4 w-4" />} disabled={off || phase !== 'fiat_sent' || report?.state.disputed} onClick={() => run('Open a dispute and engage the arbiter', (s) => dispute(s, rootId))}>
                            Dispute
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
