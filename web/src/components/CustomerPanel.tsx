import { useState } from 'react';
import { quote, propose, pay, redeem, dispute, claim } from '../services/customer';
import type { DiscoveryOptions } from '../lib/discovery';
import { useRunner } from '../services/useRunner';
import { LogPanel } from './LogPanel';
import { ChainView } from './ChainView';
import { Button, Card, Field, inputClass } from './ui';

/** The customer: sends simulated fiat, receives bitcoin as ecash. */
export const CustomerPanel: React.FC<{ options: DiscoveryOptions }> = ({ options }) => {
    const { run, busy, lines } = useRunner(options);
    const [agent, setAgent] = useState('');
    const [amount, setAmount] = useState(60000);
    const [acceptSecs, setAcceptSecs] = useState(180);
    const [paySecs, setPaySecs] = useState(300);
    const [confirmSecs, setConfirmSecs] = useState(480);
    const [rootId, setRootId] = useState('');
    const off = busy !== null;
    const hasRoot = /^[0-9a-f]{64}$/.test(rootId);

    return (
        <div className="grid gap-4 lg:grid-cols-2">
            <div className="space-y-4">
                <Card title="1 · Find the agent and get a quote">
                    <Field label="Agent public key (hex or npub)">
                        <input className={inputClass} value={agent} onChange={(e) => setAgent(e.target.value.trim())} />
                    </Field>
                    <Field label="Bitcoin amount (sat)" hint="The operator signs an exact, expiring quote.">
                        <input type="number" className={inputClass} value={amount} onChange={(e) => setAmount(Number(e.target.value))} />
                    </Field>
                    <Button disabled={off || !agent} onClick={() => run('Discover the agent and get a quote', (s) => quote(s, agent, amount))}>
                        Discover and quote
                    </Button>
                </Card>
                <Card title="2 · Propose the swap">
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
                        disabled={off}
                        onClick={async () => {
                            const id = await run('Post the swap proposal', (s) => propose(s, { acceptSecs, paySecs, confirmSecs, fiat: '1000', currency: 'KES' }));
                            if (id) setRootId(id);
                        }}
                    >
                        Propose
                    </Button>
                </Card>
                <Card title="3 · Pay, then redeem">
                    <p className="text-xs text-slate-600">
                        Paying checks the contract against the agreement first. Fiat is simulated: nothing is sent anywhere.
                    </p>
                    <div className="flex flex-wrap gap-2">
                        <Button disabled={off || !hasRoot} onClick={() => run('Check the contract and send (simulated) fiat', (s) => pay(s, rootId))}>
                            Check contract and pay
                        </Button>
                        <Button disabled={off || !hasRoot} onClick={() => run('Redeem the ecash', (s) => redeem(s, rootId))}>
                            Redeem ecash
                        </Button>
                    </div>
                </Card>
                <Card title="If something goes wrong">
                    <div className="flex flex-wrap gap-2">
                        <Button tone="plain" disabled={off || !hasRoot} onClick={() => run('Open a dispute and engage the arbiter', (s) => dispute(s, rootId))}>
                            Dispute (agent never confirmed)
                        </Button>
                        <Button tone="plain" disabled={off || !hasRoot} onClick={() => run('Claim the payout', (s) => claim(s, rootId))}>
                            Claim payout
                        </Button>
                    </div>
                </Card>
            </div>
            <div className="space-y-4">
                <ChainView rootId={rootId} onRootId={setRootId} />
                <LogPanel lines={lines} busy={busy} />
            </div>
        </div>
    );
};
