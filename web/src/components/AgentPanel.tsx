import { useCallback, useEffect, useState } from 'react';
import { accept, authorizeRefund, claim, confirm, engage, fund, listProposals, publish } from '../services/agent';
import type { DiscoveryOptions } from '../lib/discovery';
import type { Root } from '../lib/pontmore';
import { useNostr } from '../context/Nostr';
import { useRunner } from '../services/useRunner';
import { LogPanel } from './LogPanel';
import { ChainView } from './ChainView';
import { Button, Card, Field, inputClass, short } from './ui';

/** The agent: provides bitcoin (as Fedimint funder), receives simulated fiat. */
export const AgentPanel: React.FC<{ options: DiscoveryOptions; defaultOperatorUrl: string }> = ({ options, defaultOperatorUrl }) => {
    const { run, busy, lines } = useRunner(options);
    const { nostr, pubkey } = useNostr();
    const [operatorUrl, setOperatorUrl] = useState(defaultOperatorUrl);
    const [proposals, setProposals] = useState<{ root: Root; id: string }[]>([]);
    const [rootId, setRootId] = useState('');
    const off = busy !== null;
    const hasRoot = /^[0-9a-f]{64}$/.test(rootId);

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

    return (
        <div className="grid gap-4 lg:grid-cols-2">
            <div className="space-y-4">
                <Card title="1 · Announce what you offer">
                    <p className="text-xs text-slate-600">
                        Your public key (give it to the customer): <code className="break-all">{pubkey}</code>
                    </p>
                    <Field label="Operator URL">
                        <input className={inputClass} value={operatorUrl} onChange={(e) => setOperatorUrl(e.target.value.trim())} />
                    </Field>
                    <Button disabled={off} onClick={() => run('Publish the agent definition (PIP-00)', (s) => publish(s, operatorUrl))}>
                        Publish pontmore/swap@1
                    </Button>
                </Card>
                <Card title="2 · Proposals that name you">
                    {proposals.length === 0 && <p className="text-xs text-slate-500">None yet. They are proposals, not trust: accepting verifies everything first.</p>}
                    {proposals.map(({ root, id }) => (
                        <div key={id} className="flex items-center justify-between rounded border border-slate-200 p-2 text-xs">
                            <span className="font-mono">
                                {short(id)} · {root.content.terms.bitcoin.amount} sat · {root.content.terms.fiat.amount} {root.content.terms.fiat.currency}
                            </span>
                            <Button tone="plain" onClick={() => setRootId(id)}>
                                Select
                            </Button>
                        </div>
                    ))}
                    <div className="flex flex-wrap gap-2">
                        <Button disabled={off || !hasRoot} onClick={() => run('Verify and accept the proposal', (s) => accept(s, rootId))}>
                            Verify and accept
                        </Button>
                        <Button disabled={off || !hasRoot} onClick={() => run('Lock the bitcoin and register the escrow', (s) => fund(s, rootId))}>
                            Lock bitcoin
                        </Button>
                    </div>
                </Card>
                <Card title="3 · When the customer has paid">
                    <Button disabled={off || !hasRoot} onClick={() => run('Confirm fiat and release', (s) => confirm(s, rootId))}>
                        Confirm fiat and release
                    </Button>
                </Card>
                <Card title="If nobody pays">
                    <div className="flex flex-wrap gap-2">
                        <Button tone="plain" disabled={off || !hasRoot} onClick={() => run('Authorise the refund', (s) => authorizeRefund(s, rootId))}>
                            Authorise refund (after pay-by)
                        </Button>
                        <Button tone="plain" disabled={off || !hasRoot} onClick={() => run('Engage the arbiter', (s) => engage(s, rootId))}>
                            Engage arbiter (after timeout)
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
