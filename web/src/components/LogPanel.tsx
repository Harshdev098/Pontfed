import { useEffect, useRef } from 'react';
import type { LogLine } from '../services/useRunner';
import { Card } from './ui';

export const LogPanel: React.FC<{ lines: LogLine[]; busy: string | null }> = ({ lines, busy }) => {
    const end = useRef<HTMLDivElement>(null);
    useEffect(() => end.current?.scrollIntoView({ block: 'nearest' }), [lines]);
    return (
        <Card title={busy ? `Log — running: ${busy}` : 'Log'}>
            <div className="h-64 overflow-y-auto rounded bg-slate-900 p-3 font-mono text-xs leading-relaxed text-slate-100">
                {lines.length === 0 && <span className="text-slate-500">Nothing yet.</span>}
                {lines.map((l, i) => (
                    <div key={i} className={l.kind === 'error' ? 'whitespace-pre-wrap text-red-300' : 'whitespace-pre-wrap'}>
                        {l.text}
                    </div>
                ))}
                <div ref={end} />
            </div>
        </Card>
    );
};
