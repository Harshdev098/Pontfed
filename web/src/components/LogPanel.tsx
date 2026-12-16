import { useEffect, useRef } from 'react';
import { Terminal } from 'lucide-react';
import type { LogLine } from '../services/useRunner';
import { Card } from './ui';

export const LogPanel: React.FC<{ lines: LogLine[]; busy: string | null }> = ({ lines, busy }) => {
    const box = useRef<HTMLDivElement>(null);
    useEffect(() => {
        const el = box.current;
        if (el) el.scrollTop = el.scrollHeight;
    }, [lines]);
    return (
        <Card
            title="Activity"
            right={
                busy ? (
                    <span className="flex items-center gap-1.5 text-xs text-indigo-300">
                        <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-indigo-400" />
                        {busy}
                    </span>
                ) : (
                    <Terminal className="h-4 w-4 text-slate-600" />
                )
            }
        >
            <div ref={box} className="h-56 overflow-y-auto rounded-xl border border-white/5 bg-black/40 p-3 font-mono text-xs leading-relaxed">
                {lines.length === 0 && <span className="text-slate-600">Every step logs here.</span>}
                {lines.map((l, i) => (
                    <div key={i} className={`whitespace-pre-wrap ${l.kind === 'error' ? 'text-rose-300' : l.text.startsWith('▶') ? 'text-indigo-300' : l.text.startsWith('✔') ? 'text-emerald-300' : 'text-slate-300'}`}>
                        {l.text}
                    </div>
                ))}
            </div>
        </Card>
    );
};
