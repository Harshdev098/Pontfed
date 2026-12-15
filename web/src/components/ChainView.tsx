import { useCallback, useEffect, useState } from 'react';
import { useNostr } from '../context/Nostr';
import { useWallet } from '../context/WalletManager';
import type { ContractView } from '../lib/escrow';
import { stateLabel, validateBundle, type Report, type Role } from '../lib/pontmore';
import { securedEscrow, sats } from '../services/session';
import { Card, Field, inputClass, short } from './ui';

const ACTOR: Record<Role, string> = {
    'swap/agent': 'agent',
    'swap/customer': 'customer',
    'core/escrow': 'operator/escrow',
    'core/resolver': 'operator/resolver',
};

/** In sync, behind, or wrong: the chain is a mirror of the federation. */
function consistency(report: Report, c: ContractView | null): string {
    const phase = report.state.phase;
    if (!c) return ['proposed', 'accepted', 'declined', 'cancelled', 'expired'].includes(phase) ? 'no contract is expected at this stage' : 'the chain says secured but no contract was read';
    const final = c.status === 'released' || c.status === 'refunded' || c.status === 'split';
    if ((c.status === 'released' && phase === 'settled') || (c.status === 'refunded' && phase === 'refunded')) return 'in sync, final';
    if (final && phase !== 'settled' && phase !== 'refunded') return 'federation is final, the chain is behind: the operator mirrors it next';
    if (!final && (phase === 'settled' || phase === 'refunded')) return 'MISMATCH: the chain claims a final outcome the federation has not reached';
    if ((c.status === 'released' && phase === 'refunded') || (c.status === 'refunded' && phase === 'settled')) return 'MISMATCH: opposite outcomes';
    return 'in sync, money still locked';
}

/** Every event with its validation result, the derived state, and the Fedimint contract beside it. */
export const ChainView: React.FC<{ rootId: string; onRootId: (id: string) => void }> = ({ rootId, onRootId }) => {
    const { nostr } = useNostr();
    const { backend } = useWallet();
    const [report, setReport] = useState<Report | null>(null);
    const [contract, setContract] = useState<ContractView | null>(null);
    const [error, setError] = useState<string | null>(null);

    const load = useCallback(async () => {
        if (!/^[0-9a-f]{64}$/.test(rootId)) return;
        try {
            const next = validateBundle(await nostr.chain(rootId));
            setReport(next);
            const escrowId = securedEscrow(next)?.escrowId;
            setContract(escrowId ? await backend.contract(escrowId) : null);
            setError(null);
        } catch (e) {
            setError((e as Error).message);
        }
    }, [nostr, backend, rootId]);

    useEffect(() => {
        void load();
        const timer = setInterval(() => void load(), 3000);
        return () => clearInterval(timer);
    }, [load]);

    const start = report?.root.createdAt ?? 0;
    const rel = (at: number) => `${at >= start ? '+' : ''}${at - start}s`;

    return (
        <Card title="Chain viewer">
            <Field label="Coordination id (root event id)">
                <input className={inputClass} value={rootId} onChange={(e) => onRootId(e.target.value.trim())} placeholder="64 hex characters" />
            </Field>
            {error && <p className="text-sm text-red-700">{error}</p>}
            {report && (
                <>
                    <p className="text-xs text-slate-600">
                        {report.root.content.profile} · {report.root.content.terms.bitcoin.amount} sat for {report.root.content.terms.fiat.amount}{' '}
                        {report.root.content.terms.fiat.currency} (simulated) · accept {rel(report.root.content.expires_at)} · pay by{' '}
                        {rel(report.root.content.terms.deadlines.fiat_pay_by)} · confirm by {rel(report.root.content.terms.deadlines.fiat_confirm_by)}
                    </p>
                    <div className="overflow-x-auto">
                        <table className="w-full text-left text-xs">
                            <thead className="text-slate-500">
                                <tr>
                                    <th className="py-1 pr-2">time</th>
                                    <th className="pr-2">signer</th>
                                    <th className="pr-2">action</th>
                                    <th className="pr-2">event</th>
                                    <th>result</th>
                                </tr>
                            </thead>
                            <tbody className="font-mono">
                                <tr className="border-t border-slate-100">
                                    <td className="py-1 pr-2">+0s</td>
                                    <td className="pr-2">{report.root.proposer === report.root.participants.agent ? 'agent' : 'customer'}</td>
                                    <td className="pr-2">root (proposal)</td>
                                    <td className="pr-2">{short(report.root.id)}</td>
                                    <td className="text-emerald-700">valid root</td>
                                </tr>
                                {report.steps.map((s) => (
                                    <tr key={s.id} className="border-t border-slate-100">
                                        <td className="py-1 pr-2">{rel(s.createdAt)}</td>
                                        <td className="pr-2">{s.actor ? ACTOR[s.actor] : `stranger ${s.signer.slice(0, 6)}`}</td>
                                        <td className="pr-2">{s.action}</td>
                                        <td className="pr-2">{short(s.id)}</td>
                                        <td className={s.verdict.kind === 'accepted' ? 'text-emerald-700' : 'text-red-700'}>
                                            {s.verdict.kind === 'accepted' && `ok → ${s.verdict.state}`}
                                            {s.verdict.kind === 'rejected' && `REJECTED: ${s.verdict.why}`}
                                            {s.verdict.kind === 'fork' && 'FORK: valid, but a sibling shares its prev; frozen'}
                                        </td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                    <div className="grid grid-cols-2 gap-3 rounded bg-slate-50 p-3 text-sm">
                        <div>
                            <div className="text-xs uppercase text-slate-500">Pontmore chain (public mirror)</div>
                            <div className="font-semibold">
                                {stateLabel(report.state)}
                                {report.forked && ', FORKED'}
                            </div>
                        </div>
                        <div>
                            <div className="text-xs uppercase text-slate-500">Fedimint contract (money)</div>
                            <div className="font-semibold">{contract ? contract.status : 'no contract yet'}</div>
                            {contract && (
                                <div className="text-xs text-slate-600">
                                    {sats(contract.amountMsat)}, arbiter fee {sats(contract.arbiterFeeMsat)}
                                </div>
                            )}
                        </div>
                        <div className="col-span-2 text-xs text-slate-600">consistency: {consistency(report, contract)}</div>
                    </div>
                </>
            )}
        </Card>
    );
};
