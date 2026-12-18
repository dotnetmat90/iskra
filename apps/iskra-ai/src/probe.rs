//! What Settings asks a provider: its models, a one-token test, "can this model use tools?", and
//! which local servers are running. All go through `http::request`, like every other call.
use crate::i18n::{tr, trf};
use crate::{http, providers, Config, Event, Job, Provider};
use serde_json::{json, Value};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// The model ids the provider offers (GET /models, with the user's key), sorted.
pub fn models(cfg: &Config, p: &Provider) -> Result<Vec<String>, String> {
    let extra: &[(&str, &str)] = if p.kind == "anthropic" { &[("anthropic-version", "2026-10-21")] } else { &[] };
    let body = http::request(cfg, p, "/models", None, extra)?.text();
    let v: Value = serde_json::from_str(&body).map_err(|_| trf("{} did not send a model list.", &[&http::name(p)]))?;
    // OpenAI-style {"data": [...]}; some local servers send {"models": [...]} or a bare array.
    let list = v["data"].as_array().or_else(|| v["models"].as_array()).or_else(|| v.as_array());
    let mut ids: Vec<String> = list.into_iter().flatten().filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str()).or_else(|| m.as_str())).map(str::to_string).collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// `cfg` with both jobs pointed at this provider and model.
fn only(cfg: &Config, p: &Provider, model: &str) -> Config {
    let mut c = cfg.clone();
    c.providers.retain(|x| x.id != p.id);
    c.providers.push(p.clone());
    let choice = format!("{}:{model}", p.id);
    (c.use_.chat, c.use_.quick) = (Some(choice.clone()), Some(choice));
    c
}

/// One tiny question: does the key work, does the model answer?
pub fn test(cfg: &Config, p: &Provider, model: &str) -> Result<(), String> {
    let mut answered = false;
    only(cfg, p, model).stream(Job::Quick, "Answer with one word.", &[json!({"role": "user", "content": "Say OK."})], &[], &mut |e| {
        answered |= matches!(e, Event::Text(_));
        !answered // the first words are enough
    })?;
    if answered { Ok(()) } else { Err(tr("The model sent no answer.").into()) }
}

/// Can this model call tools? Asks it to call a dummy tool. Err when the request itself failed.
pub fn tools_supported(cfg: &Config, p: &Provider, model: &str) -> Result<bool, String> {
    let tool = json!({"name": "ping", "description": "Call this tool to say you are here.", "input_schema": {"type": "object", "properties": {}}});
    let mut called = false;
    only(cfg, p, model).stream(Job::Quick, "Use the tool.", &[json!({"role": "user", "content": "Call the ping tool now."})], &[tool], &mut |e| {
        called |= matches!(e, Event::ToolCall { .. });
        !called
    })?;
    Ok(called)
}

/// The presets that live on this computer, and whether something answers there now.
pub fn local_servers() -> Vec<(&'static providers::ProviderInfo, bool)> {
    providers::PROVIDERS
        .iter()
        .filter(|i| providers::is_loopback(i.url))
        .map(|i| {
            let hostport = i.url.split_once("://").map_or(i.url, |(_, r)| r).split('/').next().unwrap_or_default();
            let up = hostport.to_socket_addrs().ok().and_then(|mut a| a.next()).is_some_and(|a| TcpStream::connect_timeout(&a, Duration::from_millis(250)).is_ok());
            (i, up)
        })
        .collect()
}
