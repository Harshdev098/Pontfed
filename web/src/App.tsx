import { useMemo, useState } from 'react';
import { ArrowRight, Banknote, Coins, Settings2 } from 'lucide-react';
import { NostrProvider, useNostr } from './context/Nostr';
import { WalletManagerProvider, useWallet } from './context/WalletManager';
import { AgentPanel } from './components/AgentPanel';
import { CustomerPanel } from './components/CustomerPanel';
import { Banner, Button, Card, CopyChip, Field, inputClass } from './components/ui';
import { sats, type RoleName } from './services/session';
import { lazy, Suspense } from 'react';

const Preview = lazy(() => import('./preview/PreviewApp'));

interface Config {
    role: RoleName;
    relayUrl: string;
    inviteCode: string;
    operatorUrl: string;
    allowLocalSchema: boolean;
}

const CONFIG_KEY = 'pontfed:config';

function loadConfig(): Config | null {
    try {
        return JSON.parse(localStorage.getItem(CONFIG_KEY) ?? 'null');
    } catch {
        return null;
    }
}

const Logo = () => (
    <div className="flex items-center gap-2.5">
        <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-gradient-to-br from-indigo-500 to-emerald-400 text-sm font-black text-slate-950">pf</div>
        <span className="text-lg font-bold tracking-tight">pontfed</span>
    </div>
);

const ROLE_INFO: Record<RoleName, { title: string; text: string; icon: React.ReactNode }> = {
    customer: { title: 'Customer', text: 'You want bitcoin and pay fiat for it. You only pay after checking the bitcoin is locked.', icon: <Banknote className="h-5 w-5" /> },
    agent: { title: 'Agent', text: 'You have bitcoin and take fiat, like a mobile-money agent. You lock the bitcoin first.', icon: <Coins className="h-5 w-5" /> },
};

const Setup: React.FC<{ onDone: (c: Config) => void }> = ({ onDone }) => {
    const [config, setConfig] = useState<Config>({
        role: 'customer',
        relayUrl: 'ws://127.0.0.1:17777',
        inviteCode: '',
        operatorUrl: 'http://127.0.0.1:7878',
        allowLocalSchema: true,
    });
    const set = <K extends keyof Config>(key: K, value: Config[K]) => setConfig((c) => ({ ...c, [key]: value }));
    return (
        <div className="mx-auto max-w-2xl px-4 py-12">
            <div className="mb-8 text-center">
                <div className="mb-4 flex justify-center">
                    <Logo />
                </div>
                <h1 className="text-3xl font-bold tracking-tight">Swap fiat for bitcoin, without trusting a stranger</h1>
                <p className="mx-auto mt-3 max-w-lg text-sm leading-relaxed text-slate-400">
                    The bitcoin is ecash locked in a Fedimint escrow contract. The swap is coordinated in public Nostr events, so anyone can replay what happened.
                </p>
            </div>
            <Card>
                <div>
                    <div className="mb-2 text-sm font-medium text-slate-300">Who are you in this swap?</div>
                    <div className="grid gap-3 sm:grid-cols-2">
                        {(Object.keys(ROLE_INFO) as RoleName[]).map((role) => (
                            <button
                                key={role}
                                onClick={() => set('role', role)}
                                className={`rounded-xl border p-4 text-left transition ${config.role === role ? 'border-indigo-400/60 bg-indigo-500/10 ring-2 ring-indigo-500/20' : 'border-white/10 bg-white/5 hover:bg-white/10'}`}
                            >
                                <div className="flex items-center gap-2 font-semibold">
                                    {ROLE_INFO[role].icon}
                                    {ROLE_INFO[role].title}
                                </div>
                                <p className="mt-1.5 text-xs leading-relaxed text-slate-400">{ROLE_INFO[role].text}</p>
                            </button>
                        ))}
                    </div>
                    <p className="mt-2 text-xs text-slate-500">Run each role in its own browser profile (or a private window): the wallet SDK keeps one seed per browser storage.</p>
                </div>
                <Field label="Federation invite code" hint="From a test federation that runs the escrow module.">
                    <input className={inputClass} value={config.inviteCode} onChange={(e) => set('inviteCode', e.target.value.trim())} placeholder="fed11…" spellCheck={false} />
                </Field>
                <div className="grid gap-4 sm:grid-cols-2">
                    <Field label="Nostr relay">
                        <input className={inputClass} value={config.relayUrl} onChange={(e) => set('relayUrl', e.target.value.trim())} />
                    </Field>
                    <Field label="Operator URL" hint="Overrides the server named in the schema.">
                        <input className={inputClass} value={config.operatorUrl} onChange={(e) => set('operatorUrl', e.target.value.trim())} />
                    </Field>
                </div>
                <label className="flex items-start gap-2.5 rounded-lg border border-amber-400/20 bg-amber-400/5 p-3 text-xs text-amber-100/90">
                    <input type="checkbox" checked={config.allowLocalSchema} onChange={(e) => set('allowLocalSchema', e.target.checked)} className="mt-0.5 accent-indigo-500" />
                    <span>
                        Allow an http or loopback schema URL. <strong>Non-conformant with PIP-01</strong>: local demo only. Turn off for a public demo.
                    </span>
                </label>
                <div className="flex items-center justify-between">
                    <a className="text-xs text-slate-500 underline-offset-2 hover:text-slate-300 hover:underline" href="?preview=customer">
                        Just look around (preview with canned data)
                    </a>
                    <Button
                        icon={<ArrowRight className="h-4 w-4" />}
                        disabled={!config.inviteCode}
                        onClick={() => {
                            localStorage.setItem(CONFIG_KEY, JSON.stringify(config));
                            onDone(config);
                        }}
                    >
                        Start as {ROLE_INFO[config.role].title.toLowerCase()}
                    </Button>
                </div>
            </Card>
        </div>
    );
};

export const Workspace: React.FC<{ config: Pick<Config, 'operatorUrl' | 'allowLocalSchema'>; onReset: () => void }> = ({ config, onReset }) => {
    const { pubkey, role } = useNostr();
    const { balanceMsat } = useWallet();
    const options = useMemo(() => ({ allowLocalSchema: config.allowLocalSchema, operatorUrl: config.operatorUrl || undefined }), [config]);
    return (
        <div className="mx-auto max-w-[96rem] px-4 pb-16 pt-5">
            <header className="mb-6 flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-4">
                    <Logo />
                    <span className="rounded-full bg-indigo-500/15 px-3 py-1 text-xs font-semibold capitalize text-indigo-200 ring-1 ring-inset ring-indigo-400/30">{role}</span>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                    <CopyChip value={pubkey} label="nostr" />
                    <span className="rounded-lg border border-emerald-400/20 bg-emerald-500/10 px-3 py-1.5 text-sm font-semibold text-emerald-200">{sats(balanceMsat)}</span>
                    <Button tone="plain" icon={<Settings2 className="h-4 w-4" />} onClick={onReset}>
                        Setup
                    </Button>
                </div>
            </header>
            {role === 'customer' ? <CustomerPanel options={options} /> : <AgentPanel options={options} defaultOperatorUrl={config.operatorUrl} />}
        </div>
    );
};

function App() {
    const [config, setConfig] = useState<Config | null>(loadConfig);
    const preview = new URLSearchParams(window.location.search).get('preview');
    if (preview) {
        return (
            <Suspense fallback={null}>
                <Preview />
            </Suspense>
        );
    }
    return (
        <>
            <Banner />
            {!config ? (
                <Setup onDone={setConfig} />
            ) : (
                <NostrProvider relayUrl={config.relayUrl} role={config.role}>
                    <WalletManagerProvider role={config.role} inviteCode={config.inviteCode}>
                        <Workspace
                            config={config}
                            onReset={() => {
                                localStorage.removeItem(CONFIG_KEY);
                                setConfig(null);
                            }}
                        />
                    </WalletManagerProvider>
                </NostrProvider>
            )}
        </>
    );
}

export default App;
