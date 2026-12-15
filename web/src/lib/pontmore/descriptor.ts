import type { Event } from 'nostr-tools';
import { KIND, type Descriptor, type DescriptorContent } from './types';
import { ensure, exactKeys, isRecord, Invalid } from './errors';
import { sign, tagsNamed, verifyKind } from './events';

/** PIP-01 escrow descriptor (kind 30361). */
export function buildDescriptor(
    secretKey: Uint8Array,
    d: string,
    content: DescriptorContent,
    createdAt: number
): Event {
    const tags = [['d', d], ...content.networks.map((n) => ['t', `pontmore-network:${n}`])];
    return sign(secretKey, KIND.descriptor, JSON.stringify(content), tags, createdAt);
}

export function parseDescriptor(event: Event): Descriptor {
    verifyKind(event, KIND.descriptor);
    let content: DescriptorContent;
    try {
        content = JSON.parse(event.content);
    } catch {
        throw new Invalid('descriptor content is not JSON');
    }
    ensure(isRecord(content), 'descriptor content must be an object');
    ensure(typeof content.version === 'number', 'descriptor version missing');
    ensure(typeof content.escrow_type === 'string' && content.escrow_type !== '', 'empty escrow_type');
    ensure(Array.isArray(content.networks) && content.networks.length > 0, 'descriptor lists no network');
    ensure(typeof content.expires_at === 'number', 'descriptor expires_at missing');
    if (content.service) {
        exactKeys(content.service as unknown as Record<string, unknown>, ['schema'], 'service');
    }
    for (const tag of tagsNamed(event, 't')) {
        const network = tag[1]?.startsWith('pontmore-network:') ? tag[1].slice(17) : undefined;
        if (network !== undefined) {
            ensure(content.networks.includes(network), `network tag ${network} is not in content.networks`);
        }
    }
    const d = tagsNamed(event, 'd')[0]?.[1];
    ensure(d !== undefined, 'descriptor has no d tag');
    return { id: event.id, publisher: event.pubkey, d, createdAt: event.created_at, content };
}

export function coordinateOf(descriptor: Descriptor): string {
    return `${KIND.descriptor}:${descriptor.publisher}:${descriptor.d}`;
}

/** PIP-01 selection rule apart from "is it the current revision", which only
 * a relay can answer. */
export function ensureSelectable(descriptor: Descriptor, now: number, escrowType: string, network: string): void {
    ensure(now < descriptor.content.expires_at, 'escrow descriptor has expired');
    ensure(descriptor.content.escrow_type === escrowType, `escrow type is ${descriptor.content.escrow_type}, need ${escrowType}`);
    ensure(descriptor.content.networks.includes(network), `descriptor does not support network ${network}`);
}

export function isUnsafeHost(host: string): boolean {
    const h = host.toLowerCase();
    if (h === 'localhost' || h.endsWith('.localhost')) return true;
    const v4 = h.match(/^(\d+)\.(\d+)\.(\d+)\.(\d+)$/);
    if (v4) {
        const [a, b] = [Number(v4[1]), Number(v4[2])];
        return a === 0 || a === 10 || a === 127 || a >= 224 || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
    }
    if (h.includes(':')) {
        return h === '::1' || h === '::' || h.startsWith('fc') || h.startsWith('fd') || h.startsWith('fe80') || h.startsWith('ff') || h.startsWith('::ffff:');
    }
    return false;
}

/** The string half of PIP-01 fetch safety. Browsers cannot resolve DNS, so the
 * "what does it resolve to" half is not possible here. */
export function checkSchemaUrl(url: string): string {
    ensure(url.startsWith('https://'), 'schema URL must be absolute https://');
    const authority = url.slice(8).split(/[/?#]/)[0] ?? '';
    ensure(!authority.includes('@'), 'schema URL must not carry credentials');
    const host = authority.startsWith('[') ? authority.slice(1).split(']')[0] : authority.split(':')[0];
    ensure(host !== '', 'schema URL has no host');
    ensure(!isUnsafeHost(host), 'schema URL points at an unsafe address');
    return host;
}
