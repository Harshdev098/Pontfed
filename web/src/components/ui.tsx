import { useState, type ReactNode } from 'react';
import { Check, Copy, Loader2, Lock } from 'lucide-react';
import type { Phase } from '../lib/pontmore';

export const Banner: React.FC<{ preview?: boolean }> = ({ preview }) => (
    <div className="border-b border-amber-400/20 bg-amber-400/10 px-4 py-1.5 text-center text-xs text-amber-200">
        <strong className="font-semibold tracking-wide">EXPERIMENTAL</strong> · test federations only · fiat is simulated · no real money
        {preview && <span className="ml-2 rounded bg-amber-400/20 px-1.5 py-0.5 font-semibold">PREVIEW · canned data, nothing is sent</span>}
    </div>
);

export const Card: React.FC<{ title?: string; right?: ReactNode; children: ReactNode; className?: string }> = ({ title, right, children, className = '' }) => (
    <section className={`animate-fade-in rounded-2xl border border-white/10 bg-slate-900/60 p-5 shadow-xl shadow-black/20 backdrop-blur ${className}`}>
        {(title || right) && (
            <div className="mb-4 flex items-center justify-between gap-3">
                {title && <h2 className="text-xs font-semibold uppercase tracking-[0.14em] text-slate-400">{title}</h2>}
                {right}
            </div>
        )}
        <div className="space-y-4">{children}</div>
    </section>
);

export const Field: React.FC<{ label: string; children: ReactNode; hint?: string }> = ({ label, children, hint }) => (
    <label className="block text-sm">
        <span className="font-medium text-slate-300">{label}</span>
        {children}
        {hint && <span className="mt-1 block text-xs text-slate-500">{hint}</span>}
    </label>
);

export const inputClass =
    'mt-1 block w-full rounded-lg border border-white/10 bg-slate-950/70 px-3 py-2 font-mono text-sm text-slate-100 placeholder-slate-600 outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-500/30';

type Tone = 'primary' | 'plain' | 'danger';

export const Button: React.FC<{ onClick: () => void; disabled?: boolean; busy?: boolean; children: ReactNode; tone?: Tone; icon?: ReactNode }> = ({
    onClick,
    disabled,
    busy,
    children,
    tone = 'primary',
    icon,
}) => {
    const tones: Record<Tone, string> = {
        primary: 'bg-gradient-to-r from-indigo-500 to-violet-500 text-white shadow-lg shadow-indigo-500/20 hover:from-indigo-400 hover:to-violet-400',
        plain: 'border border-white/10 bg-white/5 text-slate-200 hover:bg-white/10',
        danger: 'border border-rose-400/30 bg-rose-500/10 text-rose-200 hover:bg-rose-500/20',
    };
    return (
        <button
            onClick={onClick}
            disabled={disabled || busy}
            className={`inline-flex items-center gap-2 rounded-lg px-3.5 py-2 text-sm font-medium transition disabled:cursor-not-allowed disabled:opacity-40 ${tones[tone]}`}
        >
            {busy ? <Loader2 className="h-4 w-4 animate-spin" /> : icon}
            {children}
        </button>
    );
};

export const short = (hex: string) => `${hex.slice(0, 8)}…`;

/** A click-to-copy chip for ids and keys. */
export const CopyChip: React.FC<{ value: string; label?: string }> = ({ value, label }) => {
    const [copied, setCopied] = useState(false);
    return (
        <button
            onClick={() => {
                void navigator.clipboard?.writeText(value);
                setCopied(true);
                setTimeout(() => setCopied(false), 1200);
            }}
            title={value}
            className="inline-flex items-center gap-1.5 rounded-md border border-white/10 bg-white/5 px-2 py-1 font-mono text-xs text-slate-300 transition hover:bg-white/10"
        >
            {label && <span className="font-sans text-slate-500">{label}</span>}
            {short(value)}
            {copied ? <Check className="h-3 w-3 text-emerald-400" /> : <Copy className="h-3 w-3 text-slate-500" />}
        </button>
    );
};

const PHASE_TONE: Record<Phase, string> = {
    proposed: 'bg-slate-500/20 text-slate-200 ring-slate-400/30',
    accepted: 'bg-sky-500/15 text-sky-200 ring-sky-400/30',
    secured: 'bg-indigo-500/15 text-indigo-200 ring-indigo-400/30',
    fiat_sent: 'bg-violet-500/15 text-violet-200 ring-violet-400/30',
    fiat_confirmed: 'bg-fuchsia-500/15 text-fuchsia-200 ring-fuchsia-400/30',
    settlement_authorized: 'bg-teal-500/15 text-teal-200 ring-teal-400/30',
    refund_authorized: 'bg-orange-500/15 text-orange-200 ring-orange-400/30',
    settled: 'bg-emerald-500/20 text-emerald-200 ring-emerald-400/40',
    refunded: 'bg-amber-500/20 text-amber-200 ring-amber-400/40',
    declined: 'bg-rose-500/15 text-rose-200 ring-rose-400/30',
    cancelled: 'bg-rose-500/15 text-rose-200 ring-rose-400/30',
    expired: 'bg-rose-500/15 text-rose-200 ring-rose-400/30',
};

export const PhaseBadge: React.FC<{ phase: Phase; disputed?: boolean; forked?: boolean }> = ({ phase, disputed, forked }) => (
    <span className="inline-flex items-center gap-1.5">
        <span className={`rounded-full px-2.5 py-1 text-xs font-semibold ring-1 ring-inset ${PHASE_TONE[phase]}`}>{phase.replace(/_/g, ' ')}</span>
        {disputed && <span className="rounded-full bg-rose-500/20 px-2.5 py-1 text-xs font-semibold text-rose-200 ring-1 ring-inset ring-rose-400/40">disputed</span>}
        {forked && <span className="rounded-full bg-amber-500/20 px-2.5 py-1 text-xs font-semibold text-amber-200 ring-1 ring-inset ring-amber-400/40">forked</span>}
    </span>
);

export type StepState = 'done' | 'active' | 'idle';

/** One step of the guided flow. Only the active step is lit; the others tell you what comes next. */
export const StepCard: React.FC<{ n: number; title: string; state: StepState; summary?: string; children?: ReactNode }> = ({ n, title, state, summary, children }) => {
    // finished steps fold their forms away; one click brings them back
    const [open, setOpen] = useState(false);
    const showBody = state !== 'done' || open;
    return (
    <section
        className={`animate-fade-in rounded-2xl border p-4 transition ${
            state === 'active' ? 'border-indigo-400/40 bg-indigo-500/[0.07] shadow-lg shadow-indigo-500/10' : 'border-white/10 bg-slate-900/50'
        } ${state === 'idle' ? 'opacity-60' : ''}`}
    >
        <div className="flex items-start gap-3">
            <div
                className={`mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-full text-xs font-bold ${
                    state === 'done'
                        ? 'bg-emerald-500 text-slate-950'
                        : state === 'active'
                          ? 'animate-pulse-ring bg-indigo-500 text-white'
                          : 'bg-slate-800 text-slate-400'
                }`}
            >
                {state === 'done' ? <Check className="h-4 w-4" /> : state === 'idle' ? <Lock className="h-3 w-3" /> : n}
            </div>
            <div className="min-w-0 flex-1 space-y-3">
                <div>
                    <h3 className="text-sm font-semibold text-slate-100">{title}</h3>
                    {summary && <p className="mt-0.5 text-xs leading-relaxed text-slate-400">{summary}</p>}
                </div>
                {state === 'done' && children && (
                    <button onClick={() => setOpen(!open)} className="text-xs text-slate-500 underline-offset-2 hover:text-slate-300 hover:underline">
                        {open ? 'Hide details' : 'Show details'}
                    </button>
                )}
                {showBody && children}
            </div>
        </div>
    </section>
    );
};
