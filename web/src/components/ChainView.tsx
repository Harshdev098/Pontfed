import { AlertTriangle, CheckCircle2, CircleDot, GitFork, ShieldAlert, XCircle } from 'lucide-react';
import type { ContractView } from '../lib/escrow';
import { stateLabel, type Report, type Role } from '../lib/pontmore';
import { sats } from '../services/session';
import { useNow } from '../hooks/useCoordination';
import { Card, CopyChip, Field, PhaseBadge, inputClass, short } from './ui';

const ACTOR: Record<Role, string> = {
    'swap/agent': 'agent',
    'swap/customer': 'customer',
    'core/escrow': 'operator · escrow',
    'core/resolver': 'operator · resolver',
};

type Sync = { tone: 'good' | 'wait' | 'bad'; text: string };

/** The chain is a mirror of the federation: in sync, behind, or wrong. */
export function consistency(report: Report, c: ContractView | null): Sync {
    const phase = report.state.phase;
    if (!c) {
        return ['proposed', 'accepted', 'declined', 'cancelled', 'expired'].includes(phase)
            ? { tone: 'good', text: 'No contract is expected at this stage.' }
            : { tone: 'bad', text: 'The chain says secured, but no contract was read.' };
    }
    const final = c.status === 'released' || c.status === 'refunded' || c.status === 'split';
    if ((c.status === 'released' && phase === 'settled') || (c.status === 'refunded' && phase === 'refunded')) return { tone: 'good', text: 'In sync, final.' };
    if (final && phase !== 'settled' && phase !== 'refunded') return { tone: 'wait', text: 'The federation is final; the chain is behind. The operator mirrors it next.' };
    if (!final && (phase === 'settled' || phase === 'refunded')) return { tone: 'bad', text: 'MISMATCH: the chain claims a final outcome the federation has not reached.' };
    if ((c.status === 'released' && phase === 'refunded') || (c.status === 'refunded' && phase === 'settled')) return { tone: 'bad', text: 'MISMATCH: opposite outcomes.' };
    return { tone: 'good', text: 'In sync, money still locked.' };
}

const SYNC_STYLE: Record<Sync['tone'], string> = {
    good: 'border-emerald-400/30 bg-emerald-500/10 text-emerald-200',
    wait: 'border-amber-400/30 bg-amber-500/10 text-amber-200',
    bad: 'border-rose-400/40 bg-rose-500/10 text-rose-200',
};

/** accept → pay → confirm deadlines on one bar, with a live "now" marker. */
const DeadlineBar: React.FC<{ report: Report }> = ({ report }) => {
    const now = useNow();
    const { root } = report;
    const d = root.content.terms.deadlines;
    const start = root.createdAt;
    const end = d.fiat_confirm_by;
    const pct = (t: number) => Math.min(100, Math.max(0, ((t - start) / (end - start)) * 100));
    const marks = [
        { label: 'accept', at: root.content.expires_at },
        { label: 'pay by', at: d.fiat_pay_by },
        { label: 'confirm by', at: end },
    ];
    return (
        <div className="px-2 pb-6 pt-1">
            <div className="relative h-2 rounded-full bg-slate-800">
                <div className="absolute inset-y-0 left-0 rounded-full bg-gradient-to-r from-indigo-500 to-violet-500" style={{ width: `${pct(now)}%` }} />
                {marks.map((m) => (
                    <div key={m.label} className="absolute top-1/2 -translate-x-1/2 -translate-y-1/2" style={{ left: `${pct(m.at)}%` }}>
                        <div className={`h-3 w-3 rounded-full border-2 border-slate-950 ${now >= m.at ? 'bg-slate-500' : 'bg-white'}`} />
                        <div className={`absolute top-4 whitespace-nowrap text-[10px] text-slate-500 ${m.at === end ? 'right-0 translate-x-2' : 'left-1/2 -translate-x-1/2'}`}>
                            {m.label} +{m.at - start}s
                        </div>
                    </div>
                ))}
            </div>
        </div>
    );
};

const Tile: React.FC<{ title: string; value: string; sub?: string }> = ({ title, value, sub }) => (
    <div className="rounded-xl border border-white/10 bg-slate-950/50 p-3">
        <div className="text-[10px] font-semibold uppercase tracking-[0.14em] text-slate-500">{title}</div>
        <div className="mt-1 text-base font-semibold capitalize text-slate-100">{value}</div>
        {sub && <div className="mt-0.5 text-xs text-slate-400">{sub}</div>}
    </div>
);

/** Every event with its validation result, the derived state, and the Fedimint contract beside it. */
export const ChainView: React.FC<{
    rootId: string;
    onRootId: (id: string) => void;
    report: Report | null;
    contract: ContractView | null;
    error: string | null;
    me: string;
}> = ({ rootId, onRootId, report, contract, error, me }) => {
    const start = report?.root.createdAt ?? 0;
    const rel = (at: number) => `${at >= start ? '+' : ''}${at - start}s`;
    const sync = report ? consistency(report, contract) : null;
    const t = report?.root.content.terms;
    const nameOf = (pk: string, role?: Role) => (pk === me ? 'you' : role ? ACTOR[role] : `stranger ${pk.slice(0, 6)}`);

    return (
        <Card title="Coordination" right={report && <PhaseBadge phase={report.state.phase} disputed={report.state.disputed} forked={report.forked} />}>
            <Field label="Coordination id" hint="The root event id. Paste one to watch any swap.">
                <input className={inputClass} value={rootId} onChange={(e) => onRootId(e.target.value.trim())} placeholder="64 hex characters" spellCheck={false} />
            </Field>
            {error && (
                <div className="flex items-start gap-2 rounded-lg border border-rose-400/30 bg-rose-500/10 p-3 text-xs text-rose-200">
                    <XCircle className="mt-0.5 h-4 w-4 shrink-0" />
                    {error}
                </div>
            )}
            {report && t && (
                <>
                    <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="text-lg font-semibold">
                            {Number(t.bitcoin.amount).toLocaleString()} sat <span className="text-slate-500">⇄</span> {t.fiat.amount} {t.fiat.currency}
                            <span className="ml-2 rounded bg-slate-800 px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wide text-slate-400">simulated fiat</span>
                        </div>
                        <CopyChip value={report.root.id} label="id" />
                    </div>
                    <DeadlineBar report={report} />

                    <div className="grid gap-3 sm:grid-cols-2">
                        <Tile title="Pontmore chain · public mirror" value={stateLabel(report.state).replace(/_/g, ' ')} sub={`${report.steps.filter((s) => s.verdict.kind === 'accepted').length} accepted events`} />
                        <Tile
                            title="Fedimint contract · the money"
                            value={contract ? contract.status : 'no contract yet'}
                            sub={contract ? `${sats(contract.amountMsat)} · arbiter fee ${sats(contract.arbiterFeeMsat)}` : 'created when the agent locks bitcoin'}
                        />
                    </div>
                    {sync && (
                        <div className={`flex items-center gap-2 rounded-lg border px-3 py-2 text-xs ${SYNC_STYLE[sync.tone]}`}>
                            {sync.tone === 'good' ? <CheckCircle2 className="h-4 w-4" /> : sync.tone === 'wait' ? <CircleDot className="h-4 w-4" /> : <ShieldAlert className="h-4 w-4" />}
                            {sync.text}
                        </div>
                    )}

                    <ol className="relative space-y-0 border-l border-white/10 pl-5">
                        <li className="relative pb-4">
                            <span className="absolute -left-[26px] top-0.5 flex h-3 w-3 items-center justify-center rounded-full bg-emerald-400 ring-4 ring-slate-900" />
                            <div className="flex flex-wrap items-baseline gap-x-2 text-sm">
                                <span className="font-semibold text-slate-100">root · proposal</span>
                                <span className="text-xs text-slate-400">by {nameOf(report.root.proposer, report.root.proposer === report.root.participants.agent ? 'swap/agent' : 'swap/customer')}</span>
                                <span className="font-mono text-[11px] text-slate-500">{short(report.root.id)} · +0s</span>
                            </div>
                        </li>
                        {report.steps.map((s) => {
                            const ok = s.verdict.kind === 'accepted';
                            const fork = s.verdict.kind === 'fork';
                            return (
                                <li key={s.id} className="relative pb-4 last:pb-0">
                                    <span
                                        className={`absolute -left-[26px] top-0.5 flex h-3 w-3 items-center justify-center rounded-full ring-4 ring-slate-900 ${
                                            ok ? 'bg-emerald-400' : fork ? 'bg-amber-400' : 'bg-rose-400'
                                        }`}
                                    />
                                    <div className="flex flex-wrap items-baseline gap-x-2 text-sm">
                                        <span className={`font-semibold ${ok ? 'text-slate-100' : 'text-slate-400 line-through decoration-rose-400/60'}`}>{s.action}</span>
                                        <span className="text-xs text-slate-400">by {nameOf(s.signer, s.actor)}</span>
                                        <span className="font-mono text-[11px] text-slate-500">
                                            {short(s.id)} · {rel(s.createdAt)}
                                        </span>
                                    </div>
                                    <div className={`mt-0.5 flex items-center gap-1.5 text-xs ${ok ? 'text-emerald-300/90' : fork ? 'text-amber-300' : 'text-rose-300'}`}>
                                        {ok ? <CheckCircle2 className="h-3.5 w-3.5" /> : fork ? <GitFork className="h-3.5 w-3.5" /> : <AlertTriangle className="h-3.5 w-3.5" />}
                                        {s.verdict.kind === 'accepted' && `valid → ${s.verdict.state}`}
                                        {s.verdict.kind === 'rejected' && `rejected: ${s.verdict.why}`}
                                        {s.verdict.kind === 'fork' && 'valid, but a sibling shares its prev: the chain is frozen'}
                                    </div>
                                </li>
                            );
                        })}
                    </ol>
                </>
            )}
            {!report && !error && <p className="text-sm text-slate-500">Nothing loaded yet. Propose a swap, or paste a coordination id.</p>}
        </Card>
    );
};
