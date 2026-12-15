import { schnorr } from '@noble/curves/secp256k1';
import { sha256 } from '@noble/hashes/sha256';
import { bytesToHex, hexToBytes } from '@noble/hashes/utils';

export interface OperatorInfo {
    version: string;
    experimental: boolean;
    federation_id: string;
    escrow_pubkey: string;
    resolver_pubkey: string;
    arbiter_key: string;
    arbiter_fee_key: string;
    relay: string;
    descriptor_coordinate: string;
}

export interface Quote {
    version: number;
    federation_id: string;
    invite_code: string;
    arbiter_key: string;
    arbiter_fee_msat: number;
    fee_keys: string[];
    amount_msat: number;
    fallback: string;
    valid_until: number;
}

export interface QuoteResponse {
    quote_b64: string;
    signature: string;
}

export function base64ToBytes(b64: string): Uint8Array {
    return Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
}

export function bytesToBase64(bytes: Uint8Array): string {
    let s = '';
    bytes.forEach((b) => (s += String.fromCharCode(b)));
    return btoa(s);
}

/** Decodes `quote_b64`, checks the BIP-340 signature over SHA-256 of the
 * decoded bytes, and only then parses them. Returns the exact bytes too, for
 * the root commitment. */
export function verifyQuote(signerPubkey: string, quoteB64: string, signature: string): { bytes: Uint8Array; quote: Quote } {
    const bytes = base64ToBytes(quoteB64);
    let ok = false;
    try {
        ok = schnorr.verify(hexToBytes(signature), sha256(bytes), hexToBytes(signerPubkey));
    } catch {
        ok = false;
    }
    if (!ok) throw new Error('quote signature does not verify under the operator escrow key');
    return { bytes, quote: JSON.parse(new TextDecoder().decode(bytes)) as Quote };
}

export function quoteDigest(bytes: Uint8Array): string {
    return bytesToHex(sha256(bytes));
}

async function call<T>(url: string, init?: RequestInit): Promise<T> {
    const response = await fetch(url, init);
    if (!response.ok) {
        let detail = response.statusText;
        try {
            const body = await response.json();
            detail = [body.error, ...(body.reasons ?? [])].join('; ');
        } catch {
            /* keep status text */
        }
        throw new Error(`${response.status} from ${new URL(url).pathname}: ${detail}`);
    }
    return response.json() as Promise<T>;
}

const post = (body: unknown): RequestInit => ({
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
});

export class OperatorClient {
    constructor(public readonly baseUrl: string) {}

    info = () => call<OperatorInfo>(`${this.baseUrl}/v1/info`);

    quote = (amountSats: number) => call<QuoteResponse>(`${this.baseUrl}/v1/quotes`, post({ amount_sats: amountSats }));

    register = (coordinationId: string, escrowId: string) =>
        call<{ status: string; secure_event_id?: string }>(`${this.baseUrl}/v1/escrows`, post({ coordination_id: coordinationId, escrow_id: escrowId }));

    escrow = (escrowId: string) => call<unknown>(`${this.baseUrl}/v1/escrows/${escrowId}`);
}
