/** Why something was refused. The message is meant to be read by a person. */
export class Invalid extends Error {
    constructor(message: string) {
        super(message);
        this.name = 'Invalid';
    }
}

export function ensure(condition: unknown, message: string): asserts condition {
    if (!condition) throw new Invalid(message);
}

/** Rejects an object with keys outside `allowed` (PIP-02: no extension objects). */
export function exactKeys(obj: Record<string, unknown>, allowed: string[], what: string): void {
    const extra = Object.keys(obj).filter((k) => !allowed.includes(k));
    ensure(extra.length === 0, `unexpected field(s) in ${what}: ${extra.join(', ')}`);
}

export function isRecord(v: unknown): v is Record<string, unknown> {
    return typeof v === 'object' && v !== null && !Array.isArray(v);
}
