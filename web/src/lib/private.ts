/**
 * The private channel: NIP-59 gift wraps carrying small JSON envelopes.
 *
 * Keys, signatures and payment details travel only here, never in public
 * events. The coordination id is NOT part of the committed private terms (the
 * root commits to their digest, so the id cannot be inside them); it rides in
 * the envelope around them. Same wire format as the Rust `nostr-io` crate.
 */
import { getPublicKey, nip44, nip59, verifyEvent, type Event } from 'nostr-tools';
import type { NostrService } from './nostr';
import { PROFILE, COMMITMENT_ALGORITHM } from './pontmore';

/** Application kind of the rumor inside the gift wrap. Not a registered kind. */
export const RUMOR_KIND = 7310;

export type PrivateMessage =
    | { type: 'terms'; terms_b64: string; quote_b64: string; quote_signature: string }
    | { type: 'escrow'; escrow_id: string }
    | { type: 'release'; escrow_id: string; signature: string };

export type Envelope = {
    profile: string;
    coordination_id: string;
    commitment_scheme: string;
} & PrivateMessage;

/** The exact bytes of this JSON are what `commitments.private_terms` commits to. */
export interface PrivateTerms {
    version: 1;
    profile: string;
    commitment_scheme: string;
    customer: string;
    agent: string;
    /** 33-byte compressed Fedimint key that will receive the ecash. */
    fedimint_recipient_key: string;
    nonce: string;
}

export function envelope(coordinationId: string, message: PrivateMessage): Envelope {
    return { profile: PROFILE, coordination_id: coordinationId, commitment_scheme: COMMITMENT_ALGORITHM, ...message };
}

export async function sendPrivate(nostr: NostrService, senderKey: Uint8Array, recipient: string, env: Envelope): Promise<void> {
    const wrap = nip59.wrapEvent(
        { kind: RUMOR_KIND, content: JSON.stringify(env), tags: [['e', env.coordination_id]], created_at: Math.floor(Date.now() / 1000) },
        senderKey,
        recipient
    );
    await nostr.publish(wrap);
}

/** Unwraps by hand so the seal's author can be checked against the rumor's
 * (NIP-59 requires it; the library helper does not do it). */
export function unwrap(wrap: Event, recipientKey: Uint8Array): { sender: string; rumor: Event } | undefined {
    try {
        const seal: Event = JSON.parse(nip44.decrypt(wrap.content, nip44.getConversationKey(recipientKey, wrap.pubkey)));
        if (seal.kind !== 13 || !verifyEvent(seal)) return undefined;
        const rumor: Event = JSON.parse(nip44.decrypt(seal.content, nip44.getConversationKey(recipientKey, seal.pubkey)));
        if (rumor.pubkey !== seal.pubkey) return undefined;
        return { sender: seal.pubkey, rumor };
    } catch {
        return undefined; // not for us, or not a valid wrap
    }
}

/** Every envelope for `coordinationId` addressed to us, with the verified sender.
 * Callers must still check the sender is who they expect. */
export async function receivePrivate(nostr: NostrService, myKey: Uint8Array, coordinationId: string): Promise<{ sender: string; env: Envelope }[]> {
    const wraps = await nostr.query({ kinds: [1059], '#p': [getPublicKey(myKey)] });
    const out: { sender: string; env: Envelope }[] = [];
    for (const wrap of wraps) {
        const opened = unwrap(wrap, myKey);
        if (!opened || opened.rumor.kind !== RUMOR_KIND) continue;
        let env: Envelope;
        try {
            env = JSON.parse(opened.rumor.content);
        } catch {
            continue;
        }
        if (env.coordination_id === coordinationId && env.profile === PROFILE) out.push({ sender: opened.sender, env });
    }
    return out;
}
