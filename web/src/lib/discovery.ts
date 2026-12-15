/**
 * Finds an escrow service the way PIP-00 and PIP-01 describe, and checks it
 * before anything is trusted: agent definition, descriptor, then the OpenAPI
 * schema (with fetch-safety checks), then the operator identities.
 */
import { parse as parseYaml } from 'yaml';
import type { Event } from 'nostr-tools';
import type { NostrService } from './nostr';
import { OperatorClient, type OperatorInfo } from './operator';
import {
    ESCROW_TYPE,
    KIND,
    NETWORK,
    PROFILE,
    checkSchemaUrl,
    coordinateOf,
    ensureSelectable,
    parseDescriptor,
    tagsNamed,
    verifyKind,
    type Descriptor,
} from './pontmore';

export interface DiscoveryOptions {
    /** NON-CONFORMANT with PIP-01: allows an http:// or loopback schema URL. Local demo only. */
    allowLocalSchema: boolean;
    /** Overrides the operator base URL taken from the schema's `servers`. */
    operatorUrl?: string;
}

export interface Discovered {
    descriptorEvent: Event;
    descriptor: Descriptor;
    operatorUrl: string;
    operator: OperatorClient;
    info: OperatorInfo;
}

const MAX_SCHEMA_BYTES = 256 * 1024;
const now = () => Math.floor(Date.now() / 1000);

/** PIP-00: the agent's definition, then the descriptor it points at. */
export async function discoverAgent(nostr: NostrService, agentPubkey: string, opts: DiscoveryOptions): Promise<Discovered> {
    const def = await nostr.current(KIND.agent, agentPubkey, 'agent');
    if (!def) throw new Error('that agent has not published a definition (kind 30360)');
    verifyKind(def, KIND.agent);
    const declared: string[] = JSON.parse(def.content).capabilities ?? [];
    const tagged = tagsNamed(def, 't').map((t) => t[1]).filter((t) => t?.startsWith('pontmore-capability:')).map((t) => t.slice(20));
    if (declared.length === 0 || declared.slice().sort().join() !== tagged.slice().sort().join()) {
        throw new Error('the agent definition capability tags do not match its content');
    }
    if (!declared.includes(PROFILE)) throw new Error(`the agent does not declare ${PROFILE}`);
    const ref = tagsNamed(def, 'a').find((t) => t[3] === 'escrow');
    if (!ref) throw new Error('the agent definition names no escrow descriptor');
    const [, publisher, d] = ref[1].split(/:(.*?):(.*)/s);
    const descriptorEvent = await nostr.current(KIND.descriptor, publisher, d);
    if (!descriptorEvent) throw new Error('the escrow descriptor is not on the relay');
    return discoverDescriptor(descriptorEvent, opts);
}

/** PIP-01 selection and schema validation for one descriptor event. */
export async function discoverDescriptor(descriptorEvent: Event, opts: DiscoveryOptions): Promise<Discovered> {
    const descriptor = parseDescriptor(descriptorEvent);
    ensureSelectable(descriptor, now(), ESCROW_TYPE, NETWORK);
    const schema = descriptor.content.service?.schema;
    if (!schema) throw new Error('this flow needs service.schema, but the descriptor has none');
    if (schema.type !== 'openapi') throw new Error(`unsupported schema type ${schema.type}`);

    const text = await fetchSchema(schema.url, opts.allowLocalSchema);
    const operatorUrl = checkSchema(text, opts);
    const operator = new OperatorClient(operatorUrl);
    const info = await operator.info();
    if (info.escrow_pubkey !== descriptor.publisher) throw new Error("the operator's escrow key is not the descriptor publisher");
    if (info.descriptor_coordinate !== coordinateOf(descriptor)) throw new Error('the operator serves a different descriptor address');
    return { descriptorEvent, descriptor, operatorUrl, operator, info };
}

async function fetchSchema(url: string, allowLocal: boolean): Promise<string> {
    if (!allowLocal) checkSchemaUrl(url);
    // browsers never follow redirects silently with `manual`; treat any as a refusal
    const response = await fetch(url, { redirect: 'manual' });
    if (!response.ok) throw new Error(`schema fetch answered ${response.status}`);
    const type = response.headers.get('content-type') ?? '';
    if (!/yaml|json|text/.test(type)) throw new Error(`unexpected schema content type ${type}`);
    const text = await response.text();
    if (text.length > MAX_SCHEMA_BYTES) throw new Error(`schema is larger than ${MAX_SCHEMA_BYTES} bytes`);
    return text;
}

/** Checks the schema describes the service this flow needs. Returns the
 * operator base URL. */
function checkSchema(text: string, opts: DiscoveryOptions): string {
    const doc = parseYaml(text);
    if (!String(doc?.openapi ?? '').startsWith('3.')) throw new Error('schema is not OpenAPI 3');
    if (doc.info?.version !== '1.0.0') throw new Error(`unsupported schema version ${doc.info?.version}`);
    const ext = doc.info?.['x-pontmore'];
    if (ext?.escrow_type !== ESCROW_TYPE) throw new Error(`schema is not for ${ESCROW_TYPE}`);
    if (JSON.stringify(ext?.dispute_effects) !== JSON.stringify(['authorize_settlement', 'authorize_refund'])) {
        throw new Error('schema supports dispute effects this client does not expect');
    }
    for (const path of ['/v1/info', '/v1/quotes', '/v1/escrows', '/v1/escrows/{escrow_id}']) {
        if (!doc.paths?.[path]) throw new Error(`schema lacks ${path}`);
    }
    const url: string | undefined = opts.operatorUrl ?? doc.servers?.[0]?.url;
    if (!url) throw new Error('schema names no server');
    return url.replace(/\/+$/, '');
}
