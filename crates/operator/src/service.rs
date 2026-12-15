use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use axum::extract::Request;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use escrow_adapter::{Expected, Wallet, mismatches};
use nostr::{Event, EventId, Keys};
use nostr_io::keys;
use nostr_io::private::{self, Message, PrivateTerms};
use nostr_io::relay::Relay;
use pontmore_core::action::{self, Action, Evidence};
use pontmore_core::chain::{Phase, Report};
use pontmore_core::descriptor::{self, Content as DescriptorContent, Schema, Service};
use pontmore_core::root::{PRIVATE_TERMS, QUOTE};
use pontmore_core::{ESCROW_TYPE, NETWORK};
use tokio::sync::Mutex;

use crate::api::*;
use crate::quote::{self, Quote};
use crate::store::{Posted, Registration, Store};
use crate::{
    AMOUNT_MAX_SATS, AMOUNT_MIN_SATS, RESOLUTION_MAX_SECS, RESOLUTION_MIN_SECS,
    TIMEOUT_MAX_AFTER_CONFIRM_SECS, now, reference,
};

pub const OPENAPI: &str = include_str!("../../../openapi/fedimint-escrow-v1.0.0.yaml");
const DESCRIPTOR_D: &str = "fedimint-escrow";

pub struct Config {
    pub data_dir: PathBuf,
    pub relay_url: String,
    pub invite: String,
    /// Where the descriptor says the OpenAPI file lives.
    pub schema_url: String,
    pub arbiter_fee_msat: u64,
    pub quote_ttl_secs: u64,
}

pub struct Operator {
    pub(crate) cfg: Config,
    pub(crate) escrow: Keys,
    pub(crate) resolver: Keys,
    pub(crate) wallet: Wallet,
    pub(crate) relay: Relay,
    pub(crate) descriptor: Event,
    pub(crate) store: Mutex<Store>,
    /// One writer at a time, so the operator never forks its own chains.
    post_lock: Mutex<()>,
    arbiter_key: String,
    fee_key: String,
    federation_id: String,
}

pub enum ApiError {
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    Refused(Vec<String>),
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::Internal(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error, reasons) = match self {
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m, vec![]),
            ApiError::NotFound(m) => (StatusCode::NOT_FOUND, m, vec![]),
            ApiError::Conflict(m) => (StatusCode::CONFLICT, m, vec![]),
            ApiError::Refused(r) => (StatusCode::UNPROCESSABLE_ENTITY, "refused".into(), r),
            // nothing sensitive in here: it is an error chain, not a secret
            ApiError::Internal(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"), vec![]),
        };
        (status, Json(ErrorBody { error, reasons })).into_response()
    }
}

fn refuse(reasons: Vec<String>) -> ApiError {
    ApiError::Refused(reasons)
}

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::Refused(vec![msg.into()])
}

impl Operator {
    pub async fn start(cfg: Config) -> Result<Arc<Self>> {
        let dir = &cfg.data_dir;
        std::fs::create_dir_all(dir)?;
        let escrow = keys::load_or_create(&dir.join("escrow.key"))?;
        let resolver = keys::load_or_create(&dir.join("resolver.key"))?;
        if escrow.public_key() == resolver.public_key() {
            bail!("the escrow and resolver keys must differ");
        }
        let wallet = Wallet::open(&dir.join("fedimint"), &cfg.invite).await?;
        wallet.wait_for_federation_time().await?;
        let relay = Relay::connect(&cfg.relay_url).await?;
        let descriptor = publish_descriptor(&escrow, &relay, &cfg).await?;
        let store = Store::open(dir.join("state.json"))?;
        Ok(Arc::new(Self {
            arbiter_key: wallet.escrow_pubkey()?,
            fee_key: wallet.arbiter_fee_pubkey()?,
            federation_id: wallet.federation_id(),
            cfg,
            escrow,
            resolver,
            wallet,
            relay,
            descriptor,
            store: Mutex::new(store),
            post_lock: Mutex::new(()),
        }))
    }

    pub fn info(&self) -> Result<Info> {
        let coordinate = descriptor::parse(&self.descriptor)?.coordinate();
        Ok(Info {
            version: "1.0.0".into(),
            experimental: true,
            federation_id: self.federation_id.clone(),
            escrow_pubkey: self.escrow.public_key().to_hex(),
            resolver_pubkey: self.resolver.public_key().to_hex(),
            arbiter_key: self.arbiter_key.clone(),
            arbiter_fee_key: self.fee_key.clone(),
            relay: self.cfg.relay_url.clone(),
            descriptor_coordinate: coordinate,
        })
    }

    pub async fn quote(&self, amount_sats: u64) -> Result<QuoteResponse, ApiError> {
        if !(AMOUNT_MIN_SATS..=AMOUNT_MAX_SATS).contains(&amount_sats) {
            return Err(ApiError::BadRequest(format!(
                "amount_sats must be between {AMOUNT_MIN_SATS} and {AMOUNT_MAX_SATS}"
            )));
        }
        let quote = Quote {
            version: 1,
            federation_id: self.federation_id.clone(),
            invite_code: self.cfg.invite.clone(),
            arbiter_key: self.arbiter_key.clone(),
            arbiter_fee_msat: self.cfg.arbiter_fee_msat,
            fee_keys: vec![self.fee_key.clone()],
            amount_msat: amount_sats * 1000,
            fallback: "refund".into(),
            valid_until: now() + self.cfg.quote_ttl_secs,
        };
        let (bytes, response) = quote::sign(&self.escrow, &quote)?;
        let mut store = self.store.lock().await;
        store
            .data
            .quotes
            .insert(quote::digest_hex(&bytes), response.quote_b64.clone());
        store.save()?;
        Ok(response)
    }

    pub async fn escrow_status(&self, escrow_id: &str) -> Result<EscrowStatusResponse, ApiError> {
        let contract = self
            .wallet
            .contract(escrow_id)
            .await
            .map_err(|_| ApiError::BadRequest("escrow_id must be 64 hex characters".into()))?
            .ok_or_else(|| ApiError::NotFound("the federation has no such contract".into()))?;
        let claim_pool = self
            .wallet
            .claim_pool(escrow_id)
            .await?
            .into_iter()
            .map(|(key, amount_msat)| ClaimEntry { key, amount_msat })
            .collect();
        let store = self.store.lock().await;
        let coordination_id = store
            .data
            .registrations
            .iter()
            .find(|(_, r)| r.escrow_id == escrow_id)
            .map(|(c, _)| c.clone());
        Ok(EscrowStatusResponse {
            contract,
            claim_pool,
            federation_time: self.wallet.federation_time().await?,
            coordination_id,
        })
    }

    /// The checks behind `core/secure`. Anything that does not hold means a
    /// refusal and nothing published.
    pub async fn register(&self, req: RegisterRequest) -> Result<RegisterResponse, ApiError> {
        let coord = EventId::from_hex(&req.coordination_id)
            .map_err(|_| ApiError::BadRequest("coordination_id is not an event id".into()))?;
        let escrow_id = req.escrow_id.to_lowercase();
        if escrow_id.len() != 64 || !escrow_id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ApiError::BadRequest(
                "escrow_id must be 64 hex characters".into(),
            ));
        }
        {
            let store = self.store.lock().await;
            if let Some(existing) = store.data.registrations.get(&coord.to_hex()) {
                if existing.escrow_id == escrow_id {
                    return Ok(RegisterResponse {
                        status: "already_registered".into(),
                        secure_event_id: None,
                    });
                }
                return Err(ApiError::Conflict(
                    "this coordination is already secured by a different escrow".into(),
                ));
            }
            if store.data.used_escrows.contains(&escrow_id) {
                return Err(ApiError::Conflict(
                    "this escrow already secures another coordination".into(),
                ));
            }
        }

        let mut bundle = self
            .relay
            .chain(coord)
            .await
            .map_err(|e| ApiError::NotFound(format!("coordination not found: {e:#}")))?;
        let root = pontmore_core::root::parse(&bundle.root).map_err(|e| bad(e.0))?;

        // the committed bytes the customer sent privately
        let messages = private::receive(&self.relay, &self.escrow, coord).await?;
        let (terms_b64, quote_b64, quote_sig) = messages
            .into_iter()
            .find_map(|(sender, env)| match env.message {
                Message::Terms {
                    terms_b64,
                    quote_b64,
                    quote_signature,
                } if sender == root.participants.customer => {
                    Some((terms_b64, quote_b64, quote_signature))
                }
                _ => None,
            })
            .ok_or_else(|| {
                ApiError::Conflict("the customer's private terms have not arrived yet".into())
            })?;
        let terms_bytes = decode(&terms_b64)?;
        let (quote_bytes, quote) =
            quote::verify_quote(&self.escrow.public_key(), &quote_b64, &quote_sig)
                .map_err(|e| bad(format!("{e:#}")))?;
        bundle.committed.insert(
            PRIVATE_TERMS.into(),
            String::from_utf8(terms_bytes.clone())
                .map_err(|_| bad("private terms are not UTF-8"))?,
        );
        bundle.committed.insert(
            QUOTE.into(),
            String::from_utf8(quote_bytes.clone()).map_err(|_| bad("quote is not UTF-8"))?,
        );
        for key in [PRIVATE_TERMS, QUOTE] {
            if !root.content.commitments.contains_key(key) {
                return Err(bad(format!("the root does not commit to {key}")));
            }
        }
        let report = bundle.validate().map_err(|e| bad(e.0))?;

        let mut why = Vec::new();
        if root.participants.escrow != self.escrow.public_key() {
            why.push("the root does not bind this operator's escrow key".to_string());
        }
        if root.participants.resolver != self.resolver.public_key() {
            why.push("the root does not bind this operator's resolver key".to_string());
        }
        if bundle.descriptor.id != self.descriptor.id {
            why.push(
                "the root pins a descriptor revision this operator is not serving".to_string(),
            );
        }
        if report.forked {
            why.push("the chain is forked".to_string());
        }
        if report.state.phase != Phase::Accepted || report.state.disputed {
            why.push(format!(
                "the swap is {}, core/secure needs accepted",
                report.state.label()
            ));
        }
        if !self
            .store
            .lock()
            .await
            .data
            .quotes
            .contains_key(&quote::digest_hex(&quote_bytes))
        {
            why.push("this operator did not issue that quote".to_string());
        }
        let amount_sats = root.amount_sats().map_err(|e| bad(e.0))?;
        if quote.amount_msat != amount_sats * 1000 {
            why.push("the quote amount differs from the root bitcoin amount".to_string());
        }
        if quote.valid_until < root.created_at {
            why.push("the quote had expired when the root was created".to_string());
        }
        if quote.federation_id != self.federation_id || quote.arbiter_key != self.arbiter_key {
            why.push("the quote names another federation or arbiter".to_string());
        }
        let terms: PrivateTerms =
            serde_json::from_slice(&terms_bytes).map_err(|e| bad(format!("private terms: {e}")))?;
        if terms.profile != pontmore_core::PROFILE
            || terms.customer != root.participants.customer.to_hex()
            || terms.agent != root.participants.agent.to_hex()
        {
            why.push("the private terms name other participants or another profile".to_string());
        }
        if !why.is_empty() {
            return Err(refuse(why));
        }

        let contract = self
            .wallet
            .contract(&escrow_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("the federation has no such contract".into()))?;
        let confirm_by = root.content.terms.deadlines.fiat_confirm_by;
        let expected = Expected {
            federation_id: self.federation_id.clone(),
            recipient_key: terms.fedimint_recipient_key.clone(),
            arbiter_key: self.arbiter_key.clone(),
            arbiter_fee_msat: quote.arbiter_fee_msat,
            fee_keys: quote.fee_keys.clone(),
            amount_msat: amount_sats * 1000,
            timeout_min: confirm_by,
            timeout_max: confirm_by + TIMEOUT_MAX_AFTER_CONFIRM_SECS,
            resolution_min: RESOLUTION_MIN_SECS,
            resolution_max: RESOLUTION_MAX_SECS,
        };
        let bad_terms = mismatches(&contract, &expected);
        if !bad_terms.is_empty() {
            return Err(refuse(bad_terms));
        }

        {
            let mut store = self.store.lock().await;
            store.data.used_escrows.insert(escrow_id.clone());
            store.data.registrations.insert(
                coord.to_hex(),
                Registration {
                    escrow_id: escrow_id.clone(),
                    posted: None,
                },
            );
            store.save()?;
        }
        let evidence = vec![Evidence::opaque(reference(&self.federation_id, &escrow_id))];
        let event = self
            .act(coord, &report, &self.escrow, Action::Secure, evidence)
            .await?;
        println!(
            "[operator] core/secure for {} (escrow {})",
            short(coord),
            &escrow_id[..8]
        );
        Ok(RegisterResponse {
            status: "secured".into(),
            secure_event_id: Some(event.id.to_hex()),
        })
    }

    /// Posts one action after the chain tip, at most once per tip.
    pub(crate) async fn act(
        &self,
        coord: EventId,
        report: &Report,
        who: &Keys,
        action: Action,
        evidence: Vec<Evidence>,
    ) -> Result<Event> {
        let _one_writer = self.post_lock.lock().await;
        let tip = report.tip;
        let mut store = self.store.lock().await;
        let reg = store
            .data
            .registrations
            .get_mut(&coord.to_hex())
            .context("coordination is not registered")?;
        if let Some(posted) = &reg.posted
            && posted.prev == tip.to_hex()
        {
            if posted.action != action.name() {
                bail!(
                    "already posted {} on this tip; not posting {}",
                    posted.action,
                    action.name()
                );
            }
            // relay lag: send the very same event again, which is idempotent
            self.relay.publish(&posted.event).await?;
            return Ok(posted.event.clone());
        }
        let event = action::build(who, coord, tip, &action, &evidence, now())?;
        reg.posted = Some(Posted {
            prev: tip.to_hex(),
            action: action.name().into(),
            event: event.clone(),
        });
        store.save()?;
        self.relay.publish(&event).await?;
        Ok(event)
    }
}

pub(crate) fn short(id: EventId) -> String {
    id.to_hex()[..8].to_string()
}

fn decode(b64: &str) -> Result<Vec<u8>, ApiError> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| bad("private terms are not base64"))
}

/// Reuses the descriptor already on the relay when it is still good. Every new
/// revision replaces the old one at the same address, and PIP-02 roots pin the
/// exact old revision, so restarting must not mint a new one for nothing.
async fn publish_descriptor(escrow: &Keys, relay: &Relay, cfg: &Config) -> Result<Event> {
    let cache = cfg.data_dir.join("descriptor.json");
    if let Ok(text) = std::fs::read_to_string(&cache)
        && let Ok(event) = serde_json::from_str::<Event>(&text)
        && let Ok(d) = descriptor::parse(&event)
    {
        let same_url = d.content.service.as_ref().map(|s| s.schema.url.as_str())
            == Some(cfg.schema_url.as_str());
        if same_url && d.content.expires_at > now() + 86_400 {
            relay.publish(&event).await?;
            return Ok(event);
        }
    }
    let content = DescriptorContent {
        version: 1,
        escrow_type: ESCROW_TYPE.into(),
        networks: vec![NETWORK.into()],
        expires_at: now() + 30 * 86_400,
        service: Some(Service {
            schema: Schema {
                kind: "openapi".into(),
                url: cfg.schema_url.clone(),
            },
        }),
    };
    let event = descriptor::build(escrow, DESCRIPTOR_D, &content, now())?;
    relay.publish(&event).await?;
    std::fs::write(cache, serde_json::to_string(&event)?)?;
    Ok(event)
}

async fn info(State(op): State<Arc<Operator>>) -> Result<Json<Info>, ApiError> {
    Ok(Json(op.info()?))
}

async fn quotes(
    State(op): State<Arc<Operator>>,
    Json(req): Json<QuoteRequest>,
) -> Result<Json<QuoteResponse>, ApiError> {
    Ok(Json(op.quote(req.amount_sats).await?))
}

async fn escrows(
    State(op): State<Arc<Operator>>,
    Json(req): Json<RegisterRequest>,
) -> Result<Json<RegisterResponse>, ApiError> {
    Ok(Json(op.register(req).await?))
}

async fn escrow(
    State(op): State<Arc<Operator>>,
    Path(id): Path<String>,
) -> Result<Json<EscrowStatusResponse>, ApiError> {
    Ok(Json(op.escrow_status(&id).await?))
}

async fn openapi() -> Response {
    ([("content-type", "application/yaml")], OPENAPI).into_response()
}

/// The web client runs in a browser on another origin. This is a test service
/// with no cookies or secrets in responses, so any origin may call it.
async fn cors(req: Request, next: Next) -> Response {
    let mut response = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let headers = response.headers_mut();
    headers.insert("access-control-allow-origin", HeaderValue::from_static("*"));
    headers.insert(
        "access-control-allow-methods",
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        "access-control-allow-headers",
        HeaderValue::from_static("content-type"),
    );
    response
}

pub async fn serve(op: Arc<Operator>, listen: SocketAddr) -> Result<()> {
    let app = Router::new()
        .route("/openapi.yaml", get(openapi))
        .route("/v1/info", get(info))
        .route("/v1/quotes", post(quotes))
        .route("/v1/escrows", post(escrows))
        .route("/v1/escrows/{escrow_id}", get(escrow))
        .layer(middleware::from_fn(cors))
        .with_state(op);
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    axum::serve(listener, app).await?;
    Ok(())
}
