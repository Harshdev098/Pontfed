import type { ReactNode } from 'react';

export const Banner = () => (
    <div className="bg-amber-100 px-4 py-2 text-center text-sm text-amber-900">
        <strong>EXPERIMENTAL.</strong> Test federations only. Fiat is simulated. No real money.
    </div>
);

export const Card: React.FC<{ title: string; children: ReactNode }> = ({ title, children }) => (
    <section className="rounded-lg border border-slate-200 bg-white p-4 shadow-sm">
        <h2 className="mb-3 text-sm font-semibold uppercase tracking-wide text-slate-500">{title}</h2>
        <div className="space-y-3">{children}</div>
    </section>
);

export const Field: React.FC<{ label: string; children: ReactNode; hint?: string }> = ({ label, children, hint }) => (
    <label className="block text-sm">
        <span className="font-medium text-slate-700">{label}</span>
        {children}
        {hint && <span className="mt-1 block text-xs text-slate-500">{hint}</span>}
    </label>
);

export const inputClass = 'mt-1 block w-full rounded border border-slate-300 px-2 py-1.5 text-sm font-mono';

export const Button: React.FC<{ onClick: () => void; disabled?: boolean; children: ReactNode; tone?: 'primary' | 'plain' }> = ({
    onClick,
    disabled,
    children,
    tone = 'primary',
}) => (
    <button
        onClick={onClick}
        disabled={disabled}
        className={`rounded px-3 py-1.5 text-sm font-medium disabled:cursor-not-allowed disabled:opacity-40 ${
            tone === 'primary' ? 'bg-slate-900 text-white hover:bg-slate-700' : 'border border-slate-300 bg-white text-slate-800 hover:bg-slate-100'
        }`}
    >
        {children}
    </button>
);

export const short = (hex: string) => `${hex.slice(0, 8)}…`;
