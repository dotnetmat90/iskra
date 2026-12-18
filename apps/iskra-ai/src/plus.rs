//! Iskra AI Plus, the client side (docs/AI.md): sign in with a device code, read the usage, and the
//! sentences for a used-up quota. To the rest of the crate AI Plus is one more provider, id "plus",
//! whose key is the sign-in token (keys.rs). `url` below is the provider's URL, for example
//! `https://plus.example.org/v1`: the same one requests go to.
use crate::i18n::{tr, tr_key, trf};
use crate::{http, keys, providers, Config, Provider};
use serde_json::{json, Value};

pub const ID: &str = "plus";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    /// Hosted in the EU, with an EU upstream: only then may it be used with "European AI only".
    pub eu: bool,
    pub upstreams: Vec<String>,
    /// The payment provider's customer portal ("Manage subscription").
    pub portal_url: Option<String>,
    pub checkout_url: Option<String>,
    pub chat_model: Option<String>,
    pub quick_model: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// Shown to the user, who checks it matches the one on the web page.
    pub code: String,
    /// The web page to open.
    pub url: String,
    pub device: String,
    pub interval: u64,
    pub expires_in: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub month: String,
    pub tokens_used: u64,
    pub tokens_limit: u64,
    pub audio_secs_used: u64,
    pub audio_secs_limit: u64,
    pub resets: String,
}

pub fn signed_in() -> bool {
    keys::has(ID)
}

/// The token goes only over https, or to this computer.
fn check_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") || providers::is_loopback(url) {
        Ok(())
    } else {
        Err(tr("The AI Plus address must start with https://.").into())
    }
}

/// One call to the service. Returns the status and the JSON body (Null when there is none).
fn call(url: &str, path: &str, body: Option<&Value>, token: bool) -> Result<(u16, Value), String> {
    check_url(url)?;
    let mut req = ureq::http::Request::builder().method(if body.is_some() { "POST" } else { "GET" }).uri(format!("{}{path}", url.trim_end_matches('/')));
    let key = if token { keys::get(ID) } else { None };
    if token && key.is_none() {
        return Err(tr("Sign in to Iskra AI Plus first.").into());
    }
    if let Some(k) = &key {
        req = req.header("authorization", format!("Bearer {k}"));
    }
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let req = req.body(body.map(Value::to_string).unwrap_or_default()).map_err(|e| e.to_string())?;
    let mut resp = http::agent().run(req).map_err(|e| trf("Could not reach Iskra AI Plus: {}", &[&e.to_string()]))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn text(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().filter(|s| !s.is_empty()).map(String::from)
}

pub fn info(url: &str) -> Result<Info, String> {
    match call(url, "/info", None, false)? {
        (200, v) => Ok(Info {
            eu: v["eu"] == true,
            upstreams: v["upstreams"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect(),
            portal_url: text(&v, "portal_url"),
            checkout_url: text(&v, "checkout_url"),
            chat_model: text(&v["models"], "chat"),
            quick_model: text(&v["models"], "quick"),
        }),
        (s, _) => Err(trf("Iskra AI Plus answered with error {}.", &[&s.to_string()])),
    }
}

/// Step 1 of signing in: a code to show, and the page to open.
pub fn start(url: &str) -> Result<Device, String> {
    let (status, v) = call(url, "/device", Some(&json!({})), false)?;
    match (status, text(&v, "code"), text(&v, "url"), text(&v, "device")) {
        (200, Some(code), Some(page), Some(device)) => Ok(Device { code, url: page, device, interval: v["interval"].as_u64().unwrap_or(2).clamp(1, 30), expires_in: v["expires_in"].as_u64().unwrap_or(600) }),
        _ => Err(trf("Iskra AI Plus could not start the sign-in (error {}).", &[&status.to_string()])),
    }
}

/// Step 2, every `interval` seconds: Ok(false) = keep waiting, Ok(true) = signed in (the token is
/// saved, mode 0600).
pub fn poll(url: &str, d: &Device) -> Result<bool, String> {
    let (status, v) = call(url, "/device/token", Some(&json!({"device": d.device})), false)?;
    match status {
        202 => Ok(false),
        200 => {
            let token = text(&v, "token").ok_or(tr("Iskra AI Plus sent no token."))?;
            keys::set(ID, &token)?;
            Ok(true)
        }
        403 => Err(tr("This email has no active Iskra AI Plus subscription.").into()),
        410 => Err(tr("The sign-in link expired. Start again.").into()),
        s => Err(trf("Iskra AI Plus answered with error {}.", &[&s.to_string()])),
    }
}

pub fn usage(url: &str) -> Result<Usage, String> {
    let (status, v) = call(url, "/usage", None, true)?;
    if status != 200 {
        return Err(explain(status, &v.to_string()).unwrap_or_else(|| trf("Iskra AI Plus answered with error {}.", &[&status.to_string()])));
    }
    let n = |k: &str| v[k].as_u64().unwrap_or(0);
    Ok(Usage { month: text(&v, "month").unwrap_or_default(), tokens_used: n("tokens_used"), tokens_limit: n("tokens_limit"), audio_secs_used: n("audio_secs_used"), audio_secs_limit: n("audio_secs_limit"), resets: text(&v, "resets").unwrap_or_default() })
}

/// Revokes this device's token on the service (best effort), then deletes it here.
pub fn sign_out(url: &str) {
    let _ = call(url, "/signout", Some(&json!({})), true);
    keys::remove(ID);
}

/// Adds or updates the "plus" provider in `cfg` from the service's /v1/info (the caller saves it).
/// The wire format follows the service: an EU-only service speaks OpenAI's (Mistral). If no model
/// is chosen yet, the service's suggested ones are used.
pub fn connect(cfg: &mut Config, url: &str, info: &Info) {
    let kind = if info.upstreams.iter().any(|u| u == "anthropic") && !info.eu { "anthropic" } else { "openai" };
    let p = Provider { id: ID.into(), kind: kind.into(), url: url.trim_end_matches('/').into(), local: false, tools: true, eu: Some(info.eu) };
    match cfg.providers.iter_mut().find(|x| x.id == ID) {
        Some(old) => *old = p,
        None => cfg.providers.push(p),
    }
    if let Some(m) = &info.chat_model {
        cfg.use_.chat.get_or_insert(format!("{ID}:{m}"));
    }
    if let Some(m) = info.quick_model.as_ref().or(info.chat_model.as_ref()) {
        cfg.use_.quick.get_or_insert(format!("{ID}:{m}"));
    }
}

/// With "European AI only" on, the service must say right now that it is European: what it said at
/// sign-in may be old. Any doubt refuses.
pub(crate) fn require_eu(p: &Provider) -> Result<(), String> {
    let refuse = |why: &'static str| trf(why, &[&http::name(p)]);
    match info(&p.url) {
        Ok(i) if i.eu => Ok(()),
        Ok(_) => Err(refuse(tr_key("European AI only is on: {} is not hosted in Europe, so it is not a European provider. Choose Mistral or a local model in Settings › AI."))),
        Err(_) => Err(refuse(tr_key("European AI only is on: {} could not be checked, so it is not used. Choose Mistral or a local model in Settings › AI."))),
    }
}

/// The sentence for an answer of the service, or None for the usual wording.
pub(crate) fn explain(status: u16, body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    match (status, v["error"].as_str().unwrap_or_default()) {
        (402, "quota_exceeded") => {
            let when = text(&v, "resets").map_or(String::new(), |d| trf(" (resets on {})", &[&d]));
            Some(trf("Your AI Plus quota for this month is used up{}. Add your own key or use a local model in Settings › AI.", &[&when]))
        }
        (403, "subscription_inactive") => Some(tr("Your Iskra AI Plus subscription is not active. Manage it in Settings › AI, or add your own key or use a local model.").into()),
        (401, _) => Some(tr("Iskra AI Plus did not accept this sign-in. Sign in again in Settings › AI.").into()),
        (503, "eu_only_unavailable") => Some(tr("European AI only is on, and Iskra AI Plus has no European provider. Choose Mistral or a local model in Settings › AI.").into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quota_sentence_is_the_documented_one() {
        let s = explain(402, "{\"error\":\"quota_exceeded\",\"resets\":\"2027-01-01\"}").unwrap();
        assert_eq!(s, "Your AI Plus quota for this month is used up (resets on 2027-01-01). Add your own key or use a local model in Settings › AI.");
        assert_eq!(explain(500, "oops"), None);
    }

    #[test]
    fn the_token_only_goes_over_https_or_to_this_computer() {
        assert!(check_url("https://plus.example.org/v1").is_ok());
        assert!(check_url("http://127.0.0.1:8787/v1").is_ok());
        assert!(check_url("http://plus.example.org/v1").is_err());
        assert!(check_url("http://127.0.0.1@evil.example/v1").is_err());
    }
}
