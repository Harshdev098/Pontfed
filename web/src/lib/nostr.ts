import { SimplePool, type Event, type Filter } from 'nostr-tools';
import { KIND, type Bundle } from './pontmore';
import { parseRoot } from './pontmore';

/** Everything that talks to a Nostr relay. */
export class NostrService {
    private pool = new SimplePool();

    constructor(public readonly relayUrl: string) {}

    async publish(event: Event): Promise<void> {
        try {
            await Promise.any(this.pool.publish([this.relayUrl], event));
        } catch {
            throw new Error(`the relay ${this.relayUrl} refused or did not answer`);
        }
    }

    async query(filter: Filter): Promise<Event[]> {
        return this.pool.querySync([this.relayUrl], filter, { maxWait: 4000 });
    }

    /** The newest event at a replaceable address (what PIP-01 calls "current"). */
    async current(kind: number, author: string, d: string): Promise<Event | undefined> {
        const events = await this.query({ kinds: [kind], authors: [author], '#d': [d] });
        return events.sort((a, b) => b.created_at - a.created_at)[0];
    }

    async byId(id: string): Promise<Event | undefined> {
        return (await this.query({ ids: [id] }))[0];
    }

    /** The root, the descriptor revision it pins, and every action naming it. */
    async chain(rootId: string): Promise<Bundle> {
        const root = (await this.query({ ids: [rootId], kinds: [KIND.root] }))[0];
        if (!root) throw new Error('root event not found on the relay');
        const parsed = parseRoot(root);
        const descriptor = await this.byId(parsed.descriptorId);
        if (!descriptor) {
            throw new Error(`descriptor revision ${parsed.descriptorId.slice(0, 8)} is gone from the relay (kind 30361 is replaceable)`);
        }
        const actions = await this.query({ kinds: [KIND.action], '#e': [rootId] });
        return { root, descriptor, actions };
    }

    close(): void {
        this.pool.close([this.relayUrl]);
    }
}
