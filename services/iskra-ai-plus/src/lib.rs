//! Iskra AI Plus: the optional subscription proxy (docs/AI.md, SONNET-PLAN P9).
//! It checks a user token, counts a monthly quota, adds the upstream key, and passes the request
//! through. It stores no prompts and no answers. Upstream keys are read once at start and are never
//! logged, returned or forwarded to a user.
pub mod auth;
pub mod billing;
pub mod quota;
pub mod signin;
pub mod upstream;

use auth::{sha256_hex, Accounts, Secret};
use axum::{
    body::{Body, Bytes},
    extract::{Request, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use futures_util::StreamExt;
use quota::{month_key, resets, Quota, Usage};
use serde_json::{json, Value};
use signin::{Flows, Mailer};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};
use upstream::{NoUpstream, Route, Upstreams};

pub struct Config {
    pub data_dir: PathBuf,
    /// The address users reach this service at, with no trailing slash (used in sign-in links).
    pub public_url: String,
    /// Set by the operator when the service runs in the EU (`ISKRA_PLUS_EU_HOSTED=1`).
    pub eu_hosted: bool,
    pub quota_tokens: u64,
    pub quota_audio_secs: u64,
    pub webhook_secret: Option<Secret>,
    pub checkout_url: Option<String>,
    pub portal_url: Option<String>,
    pub model_chat: Option<String>,
    pub model_quick: Option<String>,
    pub upstreams: Upstreams,
}

impl Config {
    /// True only when hosted in the EU and an EU upstream exists: what /v1/info tells the apps.
    pub fn eu(&self) -> bool {
        self.eu_hosted && self.upstreams.has_eu()
    }

    /// `get` answers a setting name: see README.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Config {
        let num = |k: &str, d: u64| get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(d);
        Config {
            data_dir: PathBuf::from(get("ISKRA_PLUS_DATA").unwrap_or_else(|| "data".into())),
            public_url: get("ISKRA_PLUS_URL").unwrap_or_else(|| "http://127.0.0.1:8787".into()).trim_end_matches('/').into(),
            eu_hosted: get("ISKRA_PLUS_EU_HOSTED").is_some_and(|v| v.trim() == "1"),
            quota_tokens: num("ISKRA_PLUS_QUOTA_TOKENS", 3_000_000),
            quota_audio_secs: num("ISKRA_PLUS_QUOTA_AUDIO_SECS", 7200),
            webhook_secret: get("ISKRA_PLUS_WEBHOOK_SECRET").filter(|s| !s.is_empty()).map(Secret::new),
            checkout_url: get("ISKRA_PLUS_CHECKOUT_URL").filter(|s| !s.is_empty()),
            portal_url: get("ISKRA_PLUS_PORTAL_URL").filter(|s| !s.is_empty()),
            model_chat: get("ISKRA_PLUS_MODEL_CHAT").filter(|s| !s.is_empty()),
            model_quick: get("ISKRA_PLUS_MODEL_QUICK").filter(|s| !s.is_empty()),
            upstreams: Upstreams::from_lookup(get),
        }
    }

    /// The environment, with a secrets file (`ISKRA_PLUS_SECRETS`, KEY=value lines) under it.
    pub fn from_env() -> Result<Config, String> {
        let mut file = HashMap::new();
        if let Ok(path) = std::env::var("ISKRA_PLUS_SECRETS") {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            for line in text.lines().map(|l| l.trim().trim_start_matches("export ").trim()).filter(|l| !l.starts_with('#')) {
                if let Some((k, v)) = line.split_once('=') {
                    file.insert(k.trim().to_string(), v.trim().trim_matches(['"', '\'']).to_string());
                }
            }
        }
        Ok(Config::from_lookup(&|k| std::env::var(k).ok().or_else(|| file.get(k).cloned())))
    }
}

pub struct AppState {
    pub cfg: Config,
    accounts: Mutex<Accounts>,
    usage: Mutex<Quota>,
    flows: Mutex<Flows>,
    mailer: Box<dyn Mailer>,
    http: reqwest::Client,
    log: Box<dyn Fn(&str) + Send + Sync>,
    /// Unix seconds. A field so a test can move the clock.
    pub clock: Box<dyn Fn() -> u64 + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AppState {
    pub fn new(cfg: Config, mailer: Box<dyn Mailer>, log: Box<dyn Fn(&str) + Send + Sync>) -> std::io::Result<AppState> {
        std::fs::create_dir_all(&cfg.data_dir)?;
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none()) // a redirect could carry the key to another host
            .connect_timeout(std::time::Duration::from_secs(10))
            .read_timeout(std::time::Duration::from_secs(180))
            .build()
            .map_err(std::io::Error::other)?;
        Ok(AppState {
            accounts: Mutex::new(Accounts::open(&cfg.data_dir)?),
            usage: Mutex::new(Quota::open(cfg.data_dir.clone())),
            flows: Mutex::new(Flows::default()),
            cfg,
            mailer,
            http,
            log,
            clock: Box::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())),
        })
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }
    pub fn accounts(&self) -> MutexGuard<'_, Accounts> {
        lock(&self.accounts)
    }
    pub fn flows(&self) -> MutexGuard<'_, Flows> {
        lock(&self.flows)
    }
    /// A short stable name for a user in logs: never the email itself.
    pub fn who(&self, email: &str) -> String {
        sha256_hex(email)[..8].to_string()
    }
    /// Every log line goes through here, with any upstream key blanked out first.
    pub fn log(&self, line: &str) {
        let mut line = line.to_string();
        for k in self.cfg.upstreams.keys() {
            line = line.replace(&k, "***");
        }
        (self.log)(&line);
    }
    /// An upstream's words never go to a user or a log with the key in them.
    fn scrub(&self, text: &str) -> String {
        self.cfg.upstreams.keys().iter().fold(text.to_string(), |t, k| t.replace(k, "***"))
    }
}

pub fn js(status: u16, v: Value) -> Response {
    (StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), [(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
}

pub fn router(st: Arc<AppState>) -> Router {
    Router::new()
        .route("/v1/messages", post(|s: State<Arc<AppState>>, r: Request| proxy(s, r, Route::Messages)))
        .route("/v1/chat/completions", post(|s: State<Arc<AppState>>, r: Request| proxy(s, r, Route::Chat)))
        .route("/v1/audio/transcriptions", post(|s: State<Arc<AppState>>, r: Request| proxy(s, r, Route::Audio)))
        .route("/v1/usage", get(usage))
        .route("/v1/info", get(info))
        .route("/v1/signout", post(signin::sign_out))
        .route("/v1/device", post(signin::start))
        .route("/v1/device/token", post(signin::poll))
        .route("/device", get(signin::form).post(signin::send_link))
        .route("/device/confirm", get(signin::confirm_page).post(signin::confirm))
        .route("/webhook/billing", post(billing::webhook))
        .with_state(st)
}

/// The user token: `Authorization: Bearer` (OpenAI-style clients) or `x-api-key` (Anthropic-style).
pub fn token_of(h: &HeaderMap) -> Option<String> {
    let auth = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    auth.or_else(|| h.get("x-api-key").and_then(|v| v.to_str().ok())).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// 401 for a missing, unknown or revoked token; 403 for a subscription that is not active.
fn authenticate(st: &AppState, h: &HeaderMap) -> Result<String, Response> {
    let unauthorized = || js(401, json!({"error": "unauthorized"}));
    let token = token_of(h).ok_or_else(unauthorized)?;
    let acc = st.accounts();
    let email = acc.email_of(&token).ok_or_else(unauthorized)?.to_string();
    if !acc.is_active(&email) {
        return Err(js(403, json!({"error": "subscription_inactive"})));
    }
    Ok(email)
}

async fn info(State(st): State<Arc<AppState>>) -> Response {
    let c = &st.cfg;
    let names: Vec<_> = c.upstreams.list().iter().map(|u| u.name).collect();
    js(200, json!({"eu": c.eu(), "upstreams": names, "portal_url": c.portal_url, "checkout_url": c.checkout_url, "models": {"chat": c.model_chat, "quick": c.model_quick}}))
}

async fn usage(State(st): State<Arc<AppState>>, req: Request) -> Response {
    let email = match authenticate(&st, req.headers()) {
        Ok(e) => e,
        Err(r) => return r,
    };
    let now = st.now();
    let u = lock(&st.usage).used(&month_key(now), &email);
    js(200, json!({"month": month_key(now), "tokens_used": u.tokens(), "tokens_limit": st.cfg.quota_tokens, "audio_secs_used": u.secs, "audio_secs_limit": st.cfg.quota_audio_secs, "resets": resets(now)}))
}

/// Reads token and audio usage out of what an upstream sent back, as it passes. When it is dropped
/// (the answer ended, or the app hung up half way) it books what it saw.
struct Recorder {
    st: Arc<AppState>,
    email: String,
    line: Vec<u8>,
    seen: Usage,
    audio_floor: u64,
}

impl Recorder {
    fn new(st: Arc<AppState>, email: String, audio_floor: u64) -> Recorder {
        Recorder { st, email, line: Vec::new(), seen: Usage::default(), audio_floor }
    }

    /// Server-sent events: one JSON per `data:` line.
    fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if b == b'\n' {
                let line = std::mem::take(&mut self.line);
                self.take_line(&line);
            } else {
                self.line.push(b);
            }
        }
    }

    fn take_line(&mut self, line: &[u8]) {
        let Some(data) = std::str::from_utf8(line).ok().and_then(|l| l.strip_prefix("data:")) else { return };
        if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
            self.absorb(&v);
        }
    }

    /// Usage objects in both wire formats. The numbers only ever grow within one answer, so the
    /// largest seen is the total (Anthropic sends output_tokens again in each message_delta).
    fn absorb(&mut self, v: &Value) {
        let n = |x: &Value, k: &str| x[k].as_u64().unwrap_or(0);
        for u in [&v["usage"], &v["message"]["usage"]].into_iter().filter(|u| u.is_object()) {
            let input = n(u, "input_tokens") + n(u, "cache_creation_input_tokens") + n(u, "cache_read_input_tokens") + n(u, "prompt_tokens");
            let output = n(u, "output_tokens") + n(u, "completion_tokens");
            self.seen.input = self.seen.input.max(input);
            self.seen.output = self.seen.output.max(output);
        }
        if let Some(d) = v["duration"].as_f64() {
            self.seen.secs = self.seen.secs.max(d.ceil() as u64);
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let line = std::mem::take(&mut self.line);
        self.take_line(&line);
        let mut u = self.seen;
        if self.audio_floor > 0 {
            u.secs = u.secs.max(self.audio_floor);
        }
        let (now, month) = (self.st.now(), month_key(self.st.now()));
        if let Err(e) = lock(&self.st.usage).add(&month, &self.email, now, u) {
            self.st.log(&format!("could not save usage: {e}"));
        }
        self.st.log(&format!("usage user={} in={} out={} secs={}", self.st.who(&self.email), u.input, u.output, u.secs));
    }
}

const MAX_BODY: usize = 26 * 1024 * 1024;

async fn proxy(State(st): State<Arc<AppState>>, req: Request, route: Route) -> Response {
    let (parts, body) = req.into_parts();
    let email = match authenticate(&st, &parts.headers) {
        Ok(e) => e,
        Err(r) => return r,
    };
    let now = st.now();
    let used = lock(&st.usage).used(&month_key(now), &email);
    let over = if route == Route::Audio { used.secs >= st.cfg.quota_audio_secs } else { used.tokens() >= st.cfg.quota_tokens };
    // ponytail: checked before the request, so the last request may run a little over; no fallback to another provider, ever.
    if over {
        return js(402, json!({"error": "quota_exceeded", "resets": resets(now)}));
    }
    let eu_only = parts.headers.get("x-iskra-eu-only").and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim() == "1");
    let up = match st.cfg.upstreams.pick(route, eu_only) {
        Ok(u) => u,
        Err(NoUpstream::Eu) => return js(503, json!({"error": "eu_only_unavailable"})),
        Err(NoUpstream::None) => return js(503, json!({"error": "no_upstream"})),
    };
    let Ok(mut bytes) = axum::body::to_bytes(body, MAX_BODY).await else { return js(413, json!({"error": "too_large"})) };

    let (path, key_header) = match route {
        Route::Messages => ("/messages", "x-api-key"),
        Route::Chat => ("/chat/completions", "authorization"),
        Route::Audio => ("/audio/transcriptions", "authorization"),
    };
    if route == Route::Chat {
        // Asks for the final usage chunk of a stream, so it can be counted. Only the request changes.
        if let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) {
            if v["stream"] == true {
                if !v["stream_options"].is_object() {
                    v["stream_options"] = json!({});
                }
                v["stream_options"]["include_usage"] = json!(true);
                bytes = Bytes::from(v.to_string());
            }
        }
    }
    let audio_floor = if route == Route::Audio { (bytes.len() as u64 / 32_000).max(1) } else { 0 }; // ponytail: if the upstream gives no duration, 1 s per 32 kB
    let mut out = st.http.post(format!("{}{path}", up.base)).header(header::CONTENT_TYPE, parts.headers.get(header::CONTENT_TYPE).map_or("application/json", |v| v.to_str().unwrap_or("application/json")));
    for h in ["accept", "anthropic-version", "anthropic-beta"] {
        if let Some(v) = parts.headers.get(h) {
            out = out.header(h, v);
        }
    }
    if route == Route::Messages && !parts.headers.contains_key("anthropic-version") {
        out = out.header("anthropic-version", "2023-06-01");
    }
    out = out.header(key_header, if key_header == "x-api-key" { up.key.expose().to_string() } else { format!("Bearer {}", up.key.expose()) });
    let resp = match out.body(bytes).send().await {
        Ok(r) => r,
        Err(e) => {
            st.log(&format!("{} unreachable: {}", up.name, st.scrub(&e.without_url().to_string())));
            return js(502, json!({"error": "upstream_error"}));
        }
    };
    let status = resp.status().as_u16();
    let ctype = resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("application/json").to_string();
    st.log(&format!("{} {} -> {} {status}", st.who(&email), path, up.name));
    // The user is never told "your key is bad" about the service's own key, and never gets the key back.
    if matches!(status, 401..=403) || status >= 500 {
        return js(502, json!({"error": "upstream_error"}));
    }
    if status >= 400 {
        let text = resp.text().await.unwrap_or_default();
        return (StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY), [(header::CONTENT_TYPE, ctype)], st.scrub(&text)).into_response();
    }
    let mut rec = Recorder::new(st.clone(), email, audio_floor);
    if ctype.contains("event-stream") {
        let stream = resp.bytes_stream().map(move |c| {
            if let Ok(b) = &c {
                rec.feed(b);
            }
            c
        });
        return Response::builder().status(status).header(header::CONTENT_TYPE, ctype).header(header::CACHE_CONTROL, "no-cache").body(Body::from_stream(stream)).unwrap_or_default();
    }
    let Ok(body) = resp.bytes().await else { return js(502, json!({"error": "upstream_error"})) };
    if let Ok(v) = serde_json::from_slice::<Value>(&body) {
        rec.absorb(&v);
    }
    // A whole answer is checked for the key before it goes out (a stream is passed as it comes).
    let body = match std::str::from_utf8(&body) {
        Ok(t) if st.cfg.upstreams.keys().iter().any(|k| t.contains(k.as_str())) => Bytes::from(st.scrub(t)),
        _ => body,
    };
    (StatusCode::from_u16(status).unwrap_or(StatusCode::OK), [(header::CONTENT_TYPE, ctype)], body).into_response()
}
