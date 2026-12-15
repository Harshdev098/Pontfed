/** The same fixtures the Rust validator is tested with (signed by the Rust
 * library). Passing here means two independent implementations agree. */
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { rejections, validateBundle, type Bundle } from '../src/lib/pontmore';

interface Fixture extends Bundle {
    description: string;
    expect: { state: string | null; forked: boolean; rejected: string[]; root_error: string | null };
}

const dir = join(__dirname, 'fixtures');
const files = readdirSync(dir).filter((f) => f.endsWith('.json'));

describe('chain validator agrees with the Rust fixtures', () => {
    it('has all eleven fixtures', () => {
        expect(files.length).toBe(11);
    });

    for (const file of files) {
        it(file.replace('.json', ''), () => {
            const fixture: Fixture = JSON.parse(readFileSync(join(dir, file), 'utf8'));
            const want = fixture.expect;
            if (want.root_error) {
                expect(() => validateBundle(fixture)).toThrow(want.root_error);
                return;
            }
            const report = validateBundle(fixture);
            expect(report.state.phase).toBe(want.state);
            expect(report.forked).toBe(want.forked);
            const got = rejections(report);
            expect(got.length, `rejections were ${JSON.stringify(got)}`).toBe(want.rejected.length);
            for (const needle of want.rejected) {
                expect(got.some((g) => g.includes(needle)), `no rejection with "${needle}" in ${JSON.stringify(got)}`).toBe(true);
            }
        });
    }
});
