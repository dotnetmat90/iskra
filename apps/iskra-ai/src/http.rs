//! The ONE function every provider request goes through: `request()`. The key leaves this crate
//! only here, in one header, to the URL of the provider it belongs to. The client follows no
//! redirects (a redirect could carry the key to another host), and no error string holds the key.
use crate::i18n::{tr, trf};
use crate::{keys, plus, providers, Config, Provider};
use serde_json::Value;
use std::time::Duration;

pub(crate) struct Resp(ureq::http::Response<ureq::Body>);

impl Resp {
    pub fn reader(&mut self) -> impl std::io::Read + '_ {
        self.0.body_mut().as_reader()
    }
    pub fn text(&mut self) -> String {
        self.0.body_mut().read_to_string().unwrap_or_default()
    }
}

/// The name shown for a provider in messages.
pub(crate) fn name(p: &Provider) -> String {
    if p.id == plus::ID {
        return "Iskra AI Plus".into();
    }
    providers::preset(&p.id).map_or_else(|| p.id.clone(), |i| i.name.to_string())
}

/// Checks what may be asked of this provider, before any network call.
fn allowed(cfg: &Config, p: &Provider) -> Result<(), String> {
    // European AI only: refused here, in the one function every request passes through, so the
    // Hub, the apps, the terminal command and every probe all stop before any network call.
    if cfg.use_.eu_only && !p.eu_ok() {
        return Err(trf("European AI only is on: {} is not a European provider. Choose Mistral or a local model in Settings › AI.", &[&name(p)]));
    }
    if !cfg.use_.cloud && !p.is_local() {
        return Err(trf("Cloud AI is off: {} sends data away. Turn it on in Settings › AI, or choose a model on this computer.", &[&name(p)]));
    }
    Ok(())
}

/// The one HTTP client: no redirects (a redirect could carry a key or token to another host).
pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .build()
        .into()
}

/// `path` is added to the provider's URL. A body makes it a POST. Returns the response only for
/// status 200; other statuses become a sentence for the user.
pub(crate) fn request(cfg: &Config, p: &Provider, path: &str, body: Option<&Value>, extra: &[(&str, &str)]) -> Result<Resp, String> {
    allowed(cfg, p)?;
    let key = keys::get(&p.id); // a local provider has none
    if p.needs_key() && key.is_none() {
        return Err("no_key".into());
    }
    let key_text = key.clone().unwrap_or_default();
    let clean = |s: String| keys::scrub(&s, &key_text);
    let url = format!("{}{path}", p.url.trim_end_matches('/'));
    // AI Plus with "European AI only": the service must say it is European, and is told to route so.
    let mut extra = extra.to_vec();
    if p.id == plus::ID && cfg.use_.eu_only {
        plus::require_eu(p)?;
        extra.push(("x-iskra-eu-only", "1"));
    }
    let agent = agent();
    let mut req = ureq::http::Request::builder().method(if body.is_some() { "POST" } else { "GET" }).uri(&url);
    for (k, v) in &extra {
        req = req.header(*k, *v);
    }
    if let Some(key) = &key {
        req = match p.kind.as_str() {
            "anthropic" => req.header("x-api-key", key.as_str()),
            _ => req.header("authorization", format!("Bearer {key}")),
        };
    }
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let req = req.body(body.map(Value::to_string).unwrap_or_default()).map_err(|e| clean(e.to_string()))?;
    let sent = agent.run(req);
    let mut resp = Resp(sent.map_err(|e| clean(trf("Could not reach {}: {}", &[&name(p), &e.to_string()])))?);
    let status = resp.0.status().as_u16();
    match status {
        200 => Ok(resp),
        300..=399 => Err(trf("{} answered with a redirect. It was not followed: a redirect could send your key to another server.", &[&name(p)])),
        _ => {
            let body = resp.text();
            Err(clean(if p.id == plus::ID { plus::explain(status, &body) } else { None }.unwrap_or_else(|| explain(&name(p), status, &body))))
        }
    }
}

fn explain(who: &str, status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let v = if v.is_array() { v[0].clone() } else { v };
    let detail = v["error"]["message"].as_str().or_else(|| v["error"].as_str()).unwrap_or(tr("no details"));
    match status {
        401 => trf("{} did not accept the API key. Check it in Settings › AI.", &[who]),
        402 => trf("There is a billing problem with your {} account: {}", &[who, detail]),
        403 => trf("This {} API key may not do this: {}", &[who, detail]),
        429 => trf("Too many requests to {}, or your spending limit is reached: {}", &[who, detail]),
        500..=599 => trf("{} is busy or has a problem. Try again in a moment.", &[who]),
        _ => trf("{} answered with error {}: {}", &[who, &status.to_string(), detail]),
    }
}
