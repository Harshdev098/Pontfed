import { useMemo, useState } from 'react';
import { NostrProvider, useNostr } from './context/Nostr';
import { WalletManagerProvider, useWallet } from './context/WalletManager';
import { AgentPanel } from './components/AgentPanel';
import { CustomerPanel } from './components/CustomerPanel';
import { Banner, Button, Card, Field, inputClass } from './components/ui';
import { sats, type RoleName } from './services/session';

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
        <div className="mx-auto mt-10 max-w-xl">
            <Card title="Set up this browser">
                <p className="text-sm text-slate-600">
                    One role per browser profile: the SDK keeps one wallet seed per browser storage, so run the customer and the agent in separate profiles (or private
                    windows).
                </p>
                <Field label="Role">
                    <select className={inputClass} value={config.role} onChange={(e) => set('role', e.target.value as RoleName)}>
                        <option value="customer">Customer (sends simulated fiat, receives bitcoin)</option>
                        <option value="agent">Agent (provides bitcoin, receives simulated fiat)</option>
                    </select>
                </Field>
                <Field label="Nostr relay">
                    <input className={inputClass} value={config.relayUrl} onChange={(e) => set('relayUrl', e.target.value.trim())} />
                </Field>
                <Field label="Federation invite code" hint="From the test federation that runs the escrow module.">
                    <input className={inputClass} value={config.inviteCode} onChange={(e) => set('inviteCode', e.target.value.trim())} />
                </Field>
                <Field label="Operator URL" hint="Overrides the server named in the schema.">
                    <input className={inputClass} value={config.operatorUrl} onChange={(e) => set('operatorUrl', e.target.value.trim())} />
                </Field>
                <label className="flex items-start gap-2 text-sm">
                    <input type="checkbox" checked={config.allowLocalSchema} onChange={(e) => set('allowLocalSchema', e.target.checked)} className="mt-1" />
                    <span>
                        Allow an http / loopback schema URL. <strong>NON-CONFORMANT with PIP-01</strong>, local demo only. Turn off for a public demo.
                    </span>
                </label>
                <Button
                    disabled={!config.inviteCode}
                    onClick={() => {
                        localStorage.setItem(CONFIG_KEY, JSON.stringify(config));
                        onDone(config);
                    }}
                >
                    Start
                </Button>
            </Card>
        </div>
    );
};

const Workspace: React.FC<{ config: Config; onReset: () => void }> = ({ config, onReset }) => {
    const { pubkey, role } = useNostr();
    const { balanceMsat } = useWallet();
    const options = useMemo(() => ({ allowLocalSchema: config.allowLocalSchema, operatorUrl: config.operatorUrl || undefined }), [config]);
    return (
        <div className="mx-auto max-w-7xl p-4">
            <header className="mb-4 flex flex-wrap items-center justify-between gap-2">
                <div>
                    <h1 className="text-xl font-bold">pontfed · {role}</h1>
                    <p className="font-mono text-xs text-slate-500">nostr {pubkey.slice(0, 16)}…</p>
                </div>
                <div className="flex items-center gap-3">
                    <span className="rounded bg-slate-900 px-3 py-1 text-sm text-white">wallet {sats(balanceMsat)}</span>
                    <Button tone="plain" onClick={onReset}>
                        Reset setup
                    </Button>
                </div>
            </header>
            {role === 'customer' ? <CustomerPanel options={options} /> : <AgentPanel options={options} defaultOperatorUrl={config.operatorUrl} />}
        </div>
    );
};

function App() {
    const [config, setConfig] = useState<Config | null>(loadConfig);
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
