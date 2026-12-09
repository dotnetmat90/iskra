//! Device sign-in. The app asks `POST /v1/device` and shows the user a short code and a link. The
//! user opens the link, types an email, and gets a magic link by email; confirming it approves the
//! device, and the app's next poll receives a token (once). Nothing here says whether an email has
//! a subscription: the page always answers the same.
use crate::{auth::{random_hex, sha256_hex, valid_email, normalize_email}, js, AppState};
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Form, Json,
};
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashMap, sync::Arc};

const FLOW_SECS: u64 = 600;
const MAX_FLOWS: usize = 5000;
const MAIL_GAP_SECS: u64 = 60;
// No 0/O/1/I: the user reads it off the screen.
const CODE_CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Sends the magic link. The service has a log-only one for development; the real sender (SMTP or
/// a mail API) is the operator's to configure and plug in here.
pub trait Mailer: Send + Sync {
    fn send(&self, to: &str, subject: &str, body: &str);
}

pub struct LogMailer;

impl Mailer for LogMailer {
    fn send(&self, to: &str, subject: &str, body: &str) {
        eprintln!("[dev mail] to {to}: {subject}\n{body}");
    }
}

struct Flow {
    code: String,
    expires: u64,
    approved: Option<String>, // the email, once the magic link was confirmed
}

#[derive(Default)]
pub struct Flows {
    by_device: HashMap<String, Flow>,
    magic: HashMap<String, (String, String)>, // SHA-256 of the magic -> (device, email)
    last_mail: HashMap<String, u64>,
}

impl Flows {
    fn expire(&mut self, now: u64) {
        self.by_device.retain(|_, f| f.expires > now);
        let live = &self.by_device;
        self.magic.retain(|_, (d, _)| live.contains_key(d));
        self.last_mail.retain(|_, t| *t + MAIL_GAP_SECS > now);
    }
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn page(title: &str, body: &str) -> Response {
    let html = format!("<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>{t}</title><body style=\"font:16px system-ui;max-width:30em;margin:3em auto;padding:0 1em\"><h1>{t}</h1>{body}", t = esc(title));
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store"), (header::REFERRER_POLICY, "no-referrer")], html).into_response()
}

pub async fn start(State(st): State<Arc<AppState>>) -> Response {
    let now = st.now();
    let mut f = st.flows();
    f.expire(now);
    if f.by_device.len() >= MAX_FLOWS {
        return js(429, json!({"error": "busy"}));
    }
    let mut raw = [0u8; 8];
    getrandom::getrandom(&mut raw).expect("the system has no random source");
    let chars: String = raw.iter().map(|b| CODE_CHARS[*b as usize % CODE_CHARS.len()] as char).collect();
    let code = format!("{}-{}", &chars[..4], &chars[4..]);
    let device = random_hex(16);
    f.by_device.insert(device.clone(), Flow { code: code.clone(), expires: now + FLOW_SECS, approved: None });
    let url = format!("{}/device?code={code}", st.cfg.public_url);
    js(200, json!({"code": code, "url": url, "device": device, "interval": 2, "expires_in": FLOW_SECS}))
}

#[derive(Deserialize)]
pub struct Poll {
    device: String,
}

pub async fn poll(State(st): State<Arc<AppState>>, Json(p): Json<Poll>) -> Response {
    let now = st.now();
    let email = {
        let mut f = st.flows();
        f.expire(now);
        match f.by_device.get(&p.device) {
            None => return js(410, json!({"error": "expired"})),
            Some(Flow { approved: None, .. }) => return js(202, json!({"status": "pending"})),
            Some(Flow { approved: Some(e), .. }) => {
                let e = e.clone();
                f.by_device.remove(&p.device); // the token is handed out once
                e
            }
        }
    };
    let mut acc = st.accounts();
    if !acc.is_active(&email) {
        return js(403, json!({"error": "subscription_inactive"}));
    }
    match acc.add_token(&email, now) {
        Ok(token) => {
            st.log(&format!("device signed in: user {}", st.who(&email)));
            js(200, json!({"token": token}))
        }
        Err(_) => js(500, json!({"error": "storage"})),
    }
}

#[derive(Deserialize)]
pub struct CodeQuery {
    #[serde(default)]
    code: String,
}

fn clean_code(c: &str) -> Option<String> {
    let c = c.trim().to_ascii_uppercase();
    (c.len() == 9 && c.bytes().all(|b| b == b'-' || CODE_CHARS.contains(&b))).then_some(c)
}

pub async fn form(State(st): State<Arc<AppState>>, Query(q): Query<CodeQuery>) -> Response {
    let Some(code) = clean_code(&q.code) else { return page("Iskra AI Plus", "<p>Open the link that Iskra shows you.</p>") };
    let sub = st.cfg.checkout_url.as_deref().map(|u| format!("<p>No subscription yet? <a href=\"{}\">Subscribe</a>.</p>", esc(u))).unwrap_or_default();
    page("Sign in to Iskra AI Plus", &format!("<p>Code <b>{code}</b>. Check it matches the one in Iskra.</p><form method=post action=/device><input type=hidden name=code value=\"{code}\"><p><input type=email name=email required placeholder=\"you@example.org\" size=32> <button>Email me a link</button></p></form>{sub}"))
}

#[derive(Deserialize)]
pub struct EmailForm {
    code: String,
    email: String,
}

pub async fn send_link(State(st): State<Arc<AppState>>, Form(f): Form<EmailForm>) -> Response {
    let now = st.now();
    let email = normalize_email(&f.email);
    if let (Some(code), true) = (clean_code(&f.code), valid_email(&email)) {
        if st.accounts().is_active(&email) {
            let mut fl = st.flows();
            fl.expire(now);
            let device = fl.by_device.iter().find(|(_, x)| x.code == code).map(|(d, _)| d.clone());
            if let (Some(device), false) = (device, fl.last_mail.contains_key(&email)) {
                let magic = random_hex(32);
                fl.magic.insert(sha256_hex(&magic), (device, email.clone()));
                fl.last_mail.insert(email.clone(), now);
                drop(fl);
                let link = format!("{}/device/confirm?m={magic}", st.cfg.public_url);
                st.mailer.send(&email, "Your Iskra AI Plus sign-in link", &format!("Open this link to sign in your device (code {code}):\n{link}\n\nIt works once, for 10 minutes. If you did not ask for it, ignore this email."));
            }
        }
    }
    page("Check your email", "<p>If this email has an active Iskra AI Plus subscription, a sign-in link is on its way. It works for 10 minutes.</p>")
}

#[derive(Deserialize)]
pub struct Magic {
    #[serde(default)]
    m: String,
}

fn valid_magic(st: &AppState, m: &str) -> bool {
    let now = st.now();
    let mut f = st.flows();
    f.expire(now);
    f.magic.contains_key(&sha256_hex(m))
}

/// A GET only shows a button: an email scanner that opens the link must not approve the device.
pub async fn confirm_page(State(st): State<Arc<AppState>>, Query(q): Query<Magic>) -> Response {
    if !valid_magic(&st, &q.m) {
        return page("Link expired", "<p>This link was used or has expired. Start again in Iskra.</p>");
    }
    page("Sign in this device?", &format!("<p>Only continue if you started this in Iskra just now.</p><form method=post action=/device/confirm><input type=hidden name=m value=\"{}\"><button>Sign in</button></form>", esc(&q.m)))
}

pub async fn confirm(State(st): State<Arc<AppState>>, Form(q): Form<Magic>) -> Response {
    let now = st.now();
    let mut f = st.flows();
    f.expire(now);
    let Some((device, email)) = f.magic.remove(&sha256_hex(&q.m)) else {
        return page("Link expired", "<p>This link was used or has expired. Start again in Iskra.</p>");
    };
    if let Some(flow) = f.by_device.get_mut(&device) {
        flow.approved = Some(email);
    }
    page("Signed in", "<p>Done. You can close this page and go back to Iskra.</p>")
}

pub async fn sign_out(State(st): State<Arc<AppState>>, headers: axum::http::HeaderMap) -> Response {
    let token = crate::token_of(&headers).unwrap_or_default();
    if st.accounts().email_of(&token).is_none() {
        return js(401, json!({"error": "unauthorized"}));
    }
    let _ = st.accounts().revoke(&token, st.now());
    js(200, json!({"ok": true}))
}
