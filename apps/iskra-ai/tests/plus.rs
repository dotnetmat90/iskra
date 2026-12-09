//! AI Plus, client side (T9.3 and T9.5), against stub servers on 127.0.0.1. The full round trip with
//! the real service is in services/iskra-ai-plus/tests/client.rs.
mod common;
use common::*;
use iskra_ai::{plus, Config, Job, Provider};
use std::os::unix::fs::PermissionsExt;

const OPENAI_TEXT: &str = include_str!("fixtures/openai-text.sse");
const OPENAI_TOKEN: &str = "ipl_test-not-a-token";

fn json(status: u16, body: &str) -> (u16, Vec<(String, String)>, String) {
    (status, vec![("content-type".into(), "application/json".into())], body.into())
}

/// A stub that answers /info with `info`, and a chat request with `chat`.
fn service(info: &'static str, chat: impl Fn() -> (u16, Vec<(String, String)>, String) + Send + 'static) -> Stub {
    Stub::start(move |req| if req.path.ends_with("/info") { json(200, info) } else { chat() })
}

fn text_reply() -> (u16, Vec<(String, String)>, String) {
    (200, vec![("content-type".into(), "text/event-stream".into())], OPENAI_TEXT.into())
}

fn config(url: &str, eu_only: bool, eu: Option<bool>) -> Config {
    let mut cfg = Config::default();
    cfg.use_.eu_only = eu_only;
    cfg.use_.chat = Some("plus:m".into());
    cfg.use_.quick = Some("plus:m".into());
    cfg.providers.push(Provider { id: "plus".into(), kind: "openai".into(), url: url.into(), local: false, tools: true, eu });
    iskra_ai::keys::set("plus", OPENAI_TOKEN).unwrap();
    cfg
}

#[test]
fn the_token_file_is_private_and_is_the_only_place_for_it() {
    let h = TempHome::new("plus-file");
    iskra_ai::keys::set("plus", OPENAI_TOKEN).unwrap();
    let path = iskra_ai::keys::plus_token_path();
    assert_eq!(path.parent().unwrap(), h.0.join(".config/iskra"));
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!h.0.join(".config/iskra/keys/plus").exists());
    // ai.toml never holds it.
    config("http://127.0.0.1:1/v1", false, None).save().unwrap();
    assert!(!std::fs::read_to_string(Config::path()).unwrap().contains("ipl_"));
    // An https address only (or this computer): the token must not go over plain http to a server.
    assert!(config("http://plus.example.org/v1", false, None).validate().is_err());
}

#[test]
fn european_only_refuses_plus_when_its_info_says_it_is_not_european() {
    let _h = TempHome::new("plus-eu-no");
    // The config remembers eu=true from an old sign-in; the service now says false.
    let s = service("{\"eu\":false}", text_reply);
    let e = config(&s.url(), true, Some(true)).ask(Job::Quick, "hi", None, &[], false).unwrap_err();
    assert!(e.starts_with("European AI only is on: Iskra AI Plus") && e.contains("Choose Mistral or a local model in Settings › AI."), "{e}");
    assert!(s.seen.lock().unwrap().iter().all(|r| r.path.ends_with("/info")), "only the info check was made, no AI request");
    // The same when the config already says eu=false: refused before any call.
    let s2 = service("{\"eu\":true}", text_reply);
    assert!(config(&s2.url(), true, Some(false)).ask(Job::Quick, "hi", None, &[], false).is_err());
    assert_eq!(s2.count(), 0);
    // And when the service cannot be checked.
    assert!(config("http://127.0.0.1:1/v1", true, Some(true)).ask(Job::Quick, "hi", None, &[], false).unwrap_err().contains("could not be checked"));
}

#[test]
fn a_european_plus_gets_the_header_and_a_normal_one_does_not() {
    let _h = TempHome::new("plus-eu-yes");
    let s = service("{\"eu\":true}", text_reply);
    assert!(config(&s.url(), true, Some(true)).ask(Job::Quick, "hi", None, &[], false).is_ok());
    let seen = s.seen.lock().unwrap().clone();
    let chat = seen.iter().find(|r| r.path.ends_with("/chat/completions")).unwrap();
    assert_eq!(chat.header("x-iskra-eu-only"), Some("1"));
    assert_eq!(chat.header("authorization"), Some(format!("Bearer {OPENAI_TOKEN}").as_str()));
    // The info check itself carries no token.
    assert!(seen.iter().find(|r| r.path.ends_with("/info")).unwrap().header("authorization").is_none());
    // With the switch off there is no header, and no extra info request.
    let s = service("{\"eu\":false}", text_reply);
    assert!(config(&s.url(), false, Some(false)).ask(Job::Quick, "hi", None, &[], false).is_ok());
    assert_eq!(s.count(), 1);
    assert_eq!(s.seen.lock().unwrap()[0].header("x-iskra-eu-only"), None);
}

#[test]
fn a_used_up_quota_says_so_and_nothing_else_happens() {
    let _h = TempHome::new("plus-quota");
    let s = service("{\"eu\":false}", || json(402, "{\"error\":\"quota_exceeded\",\"resets\":\"2027-01-01\"}"));
    let other = Stub::start(|_| text_reply()); // a second provider that must not be tried
    let mut cfg = config(&s.url(), false, Some(false));
    cfg.providers.push(Provider { id: "openai".into(), kind: "openai".into(), url: other.url(), local: false, tools: true, eu: None });
    iskra_ai::keys::set("openai", FAKE_KEY).unwrap();
    let e = cfg.ask(Job::Quick, "hi", None, &[], false).unwrap_err();
    assert_eq!(e, "Your AI Plus quota for this month is used up (resets on 2027-01-01). Add your own key or use a local model in Settings › AI.");
    assert_eq!(other.count(), 0, "no silent fallback");
    assert_eq!(s.count(), 1, "no retry");
    // Other answers have their own sentences.
    for (status, body, want) in [(403, "{\"error\":\"subscription_inactive\"}", "not active"), (401, "{\"error\":\"unauthorized\"}", "Sign in again")] {
        let s = service("{}", move || json(status, body));
        let e = config(&s.url(), false, None).ask(Job::Quick, "hi", None, &[], false).unwrap_err();
        assert!(e.contains(want), "{e}");
    }
}

#[test]
fn connect_makes_the_provider_from_info() {
    let _h = TempHome::new("plus-connect");
    let mut cfg = Config::default();
    let info = plus::Info { eu: false, upstreams: vec!["anthropic".into(), "mistral".into()], chat_model: Some("claude-sonnet-5-5".into()), ..Default::default() };
    plus::connect(&mut cfg, "https://plus.example.org/v1/", &info);
    assert_eq!((cfg.providers[0].kind.as_str(), cfg.providers[0].url.as_str(), cfg.providers[0].eu), ("anthropic", "https://plus.example.org/v1", Some(false)));
    assert_eq!(cfg.use_.chat.as_deref(), Some("plus:claude-sonnet-5-5"));
    // A European service speaks the OpenAI way (Mistral), and the choice already made is kept.
    cfg.use_.chat = Some("ollama:x".into());
    plus::connect(&mut cfg, "https://plus.example.org/v1", &plus::Info { eu: true, upstreams: vec!["mistral".into()], ..Default::default() });
    assert_eq!((cfg.providers.len(), cfg.providers[0].kind.as_str(), cfg.providers[0].eu), (1, "openai", Some(true)));
    assert_eq!(cfg.use_.chat.as_deref(), Some("ollama:x"));
    assert!(cfg.save().is_ok());
}
