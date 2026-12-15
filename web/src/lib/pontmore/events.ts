import { finalizeEvent, verifyEvent, getPublicKey, type Event } from 'nostr-tools';
import { sha256 } from '@noble/hashes/sha256';
import { bytesToHex, utf8ToBytes } from '@noble/hashes/utils';
import { COMMITMENT_ALGORITHM, type Commitment } from './types';
import { ensure } from './errors';

export function sign(
    secretKey: Uint8Array,
    kind: number,
    content: string,
    tags: string[][],
    createdAt: number
): Event {
    return finalizeEvent({ kind, content, tags, created_at: createdAt }, secretKey);
}

/** Checks the kind, the event id and the signature. Works on a copy: the
 * library caches a "verified" mark on the object, which would hide tampering. */
export function verifyKind(event: Event, kind: number): void {
    ensure(event.kind === kind, `expected kind ${kind}, got ${event.kind}`);
    const copy: Event = JSON.parse(JSON.stringify(event));
    ensure(verifyEvent(copy), 'bad event id or signature');
}

export function tagsNamed(event: Event, name: string): string[][] {
    return event.tags.filter((t) => t[0] === name);
}

export function pubkeyOf(secretKey: Uint8Array): string {
    return getPublicKey(secretKey);
}

export function sha256Hex(bytes: Uint8Array): string {
    return bytesToHex(sha256(bytes));
}

export function bytesOf(text: string): Uint8Array {
    return utf8ToBytes(text);
}

/** PIP-02 `sha256-bytes@1`: hash the exact bytes, never a re-serialisation. */
export function commitmentOver(bytes: Uint8Array): Commitment {
    return { algorithm: COMMITMENT_ALGORITHM, digest: `sha256:${sha256Hex(bytes)}` };
}

export function checkCommitmentFormat(c: Commitment): void {
    ensure(c.algorithm === COMMITMENT_ALGORITHM, `unsupported commitment algorithm ${c.algorithm}`);
    ensure(/^sha256:[0-9a-f]{64}$/.test(c.digest), 'commitment digest must be sha256:<64 lowercase hex>');
}

export function verifyCommitment(c: Commitment, bytes: Uint8Array): void {
    checkCommitmentFormat(c);
    ensure(c.digest === commitmentOver(bytes).digest, 'commitment digest does not match the committed bytes');
}
