//! The billing webhook. The signature scheme is Paddle's: header `Paddle-Signature: ts=<unix>;h1=<hex>`,
//! h1 = HMAC-SHA256(secret, "<ts>:<raw body>"). The timestamp makes a replay older than 5 minutes
//! useless. (Lemon Squeezy signs only the body, with no timestamp: add it, with an event-id check,
//! if that is the provider chosen.) The service holds no card data.
use crate::{auth::normalize_email, js, AppState};
use axum::{body::Bytes, extract::State, http::HeaderMap, response::Response};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::sync::Arc;

const MAX_AGE_SECS: u64 = 300;

fn unhex(s: &str) -> Option<Vec<u8>> {
    (s.len() % 2 == 0 && s.is_ascii()).then_some(()).and_then(|_| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect())
}

/// Ok when the header is a good signature of `body` made less than 5 minutes ago (or ahead).
pub fn verify(secret: &str, header: Option<&str>, body: &[u8], now: u64) -> Result<(), &'static str> {
    let header = header.ok_or("missing_signature")?;
    let (mut ts, mut sigs) = (None, Vec::<Vec<u8>>::new());
    for part in header.split(';') {
        match part.trim().split_once('=') {
            Some(("ts", v)) => ts = v.parse::<u64>().ok(),
            Some(("h1", v)) => sigs.extend(unhex(v)), // several while a secret is being rotated
            _ => {}
        }
    }
    let ts = ts.ok_or("bad_signature")?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| "bad_signature")?;
    mac.update(ts.to_string().as_bytes());
    mac.update(b":");
    mac.update(body);
    // verify_slice compares in constant time.
    if !sigs.iter().any(|sig| mac.clone().verify_slice(sig).is_ok()) {
        return Err("bad_signature");
    }
    if now.abs_diff(ts) > MAX_AGE_SECS {
        return Err("stale");
    }
    Ok(())
}

/// (email, subscription on?) from an event, or None for an event that does not change access.
pub fn parse_event(body: &[u8]) -> Option<(String, bool)> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let d = &v["data"];
    let email = [&d["customer"]["email"], &d["custom_data"]["email"], &d["email"], &d["attributes"]["user_email"]].into_iter().find_map(Value::as_str)?;
    let kind = v["event_type"].as_str().or_else(|| v["meta"]["event_name"].as_str()).unwrap_or_default();
    let status = d["status"].as_str().or_else(|| d["attributes"]["status"].as_str()).unwrap_or_default();
    let on = match status {
        "active" | "trialing" => true,
        "canceled" | "cancelled" | "paused" | "past_due" | "unpaid" | "expired" => false,
        _ => match kind {
            "subscription.created" | "subscription.activated" | "subscription.resumed" => true,
            "subscription.canceled" | "subscription.paused" | "subscription.past_due" => false,
            _ => return None,
        },
    };
    Some((normalize_email(email), on))
}

pub async fn webhook(State(st): State<Arc<AppState>>, headers: HeaderMap, body: Bytes) -> Response {
    let Some(secret) = &st.cfg.webhook_secret else { return js(503, json!({"error": "billing_not_configured"})) };
    let sig = headers.get("paddle-signature").and_then(|v| v.to_str().ok());
    if let Err(why) = verify(secret.expose(), sig, &body, st.now()) {
        st.log(&format!("webhook refused: {why}"));
        return js(401, json!({"error": why}));
    }
    let Some((email, on)) = parse_event(&body) else { return js(200, json!({"ok": true, "ignored": true})) };
    match st.accounts().set_active(&email, on, st.now()) {
        Ok(()) => {
            st.log(&format!("subscription {} for user {}", if on { "on" } else { "off" }, st.who(&email)));
            js(200, json!({"ok": true}))
        }
        Err(e) => {
            st.log(&format!("webhook: could not save: {e}"));
            js(500, json!({"error": "storage"}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events() {
        let ev = |kind: &str, status: &str| format!("{{\"event_type\":\"{kind}\",\"data\":{{\"status\":\"{status}\",\"customer\":{{\"email\":\" A@X.org \"}}}}}}");
        assert_eq!(parse_event(ev("subscription.updated", "active").as_bytes()), Some(("a@x.org".into(), true)));
        assert_eq!(parse_event(ev("subscription.canceled", "canceled").as_bytes()), Some(("a@x.org".into(), false)));
        assert_eq!(parse_event(ev("subscription.created", "").as_bytes()), Some(("a@x.org".into(), true)));
        assert_eq!(parse_event(ev("transaction.completed", "").as_bytes()), None);
        assert_eq!(parse_event(b"{\"event_type\":\"subscription.created\",\"data\":{}}"), None);
        assert_eq!(parse_event(b"nope"), None);
    }
}
