//! European AI only (docs/AI.md): with the switch on, a non-European provider is refused BEFORE any
//! network call. Each stub counts the requests it sees.
mod common;
use common::*;
use iskra_ai::{Config, Event, Job, Provider};
use serde_json::json;

const ANTHROPIC_TEXT: &str = include_str!("fixtures/anthropic-text.sse");
const OPENAI_TEXT: &str = include_str!("fixtures/openai-text.sse");

fn provider(id: &str, kind: &str, url: &str) -> Provider {
    Provider { id: id.into(), kind: kind.into(), url: url.into(), local: false, tools: true, eu: None }
}

fn config(p: Provider) -> Config {
    let mut cfg = Config::default();
    cfg.use_.eu_only = true;
    cfg.use_.chat = Some(format!("{}:m", p.id));
    cfg.use_.quick = cfg.use_.chat.clone();
    if p.needs_key() {
        iskra_ai::keys::set(&p.id, FAKE_KEY).unwrap();
    }
    cfg.providers.push(p);
    cfg
}

#[test]
fn a_non_european_provider_is_refused_before_any_request() {
    let _h = TempHome::new("eu-no");
    let anthropic = Stub::start(sse(ANTHROPIC_TEXT));
    let openai = Stub::start(sse(OPENAI_TEXT));
    let mut plus = provider("plus", "openai", &openai.url());
    plus.eu = Some(false);
    let mut fake_local = provider("ollama", "openai", &openai.url()); // not marked local
    fake_local.local = false;
    let cases = [
        provider("anthropic", "anthropic", &anthropic.url()),
        provider("openai", "openai", &openai.url()),
        provider("openrouter", "openai", &openai.url()),
        provider("gemini", "openai", &openai.url()),
        provider("groq", "openai", &openai.url()),
        provider("my-own", "openai", &openai.url()), // custom, not loopback-marked
        plus,
        fake_local,
        // A European name on another host is not Mistral.
        provider("mistral", "openai", "https://api.example.invalid/v1"),
    ];
    for p in cases {
        let id = p.id.clone();
        let cfg = config(p);
        let msg = "European AI only is on: ";
        let e = cfg.ask(Job::Quick, "hi", None, &[], false).unwrap_err();
        assert!(e.starts_with(msg) && e.contains("Choose Mistral or a local model in Settings › AI."), "ask {id}: {e}");
        let e = cfg.stream(Job::Chat, "s", &[json!({"role": "user", "content": "hi"})], &[], &mut |_: Event| true).unwrap_err();
        assert!(e.starts_with(msg), "stream {id}: {e}");
        // Settings' calls (model list, test) are refused the same way.
        let p = cfg.providers[0].clone();
        assert!(iskra_ai::probe::models(&cfg, &p).unwrap_err().starts_with(msg), "models {id}");
        assert!(iskra_ai::probe::test(&cfg, &p, "m").unwrap_err().starts_with(msg), "test {id}");
    }
    assert_eq!(anthropic.count(), 0, "a request reached the Anthropic stub");
    assert_eq!(openai.count(), 0, "a request reached an OpenAI-compatible stub");
}

#[test]
fn mistral_and_local_models_work() {
    let _h = TempHome::new("eu-yes");
    // Mistral (its stub is on loopback: a tunnel or a test).
    let mistral = Stub::start(sse(OPENAI_TEXT));
    let cfg = config(provider("mistral", "openai", &mistral.url()));
    assert_eq!(cfg.ask(Job::Quick, "hi", None, &[], false).unwrap().text, "Hello, world");
    assert_eq!(mistral.count(), 1);
    // A local server: marked local, loopback.
    let ollama = Stub::start(sse(OPENAI_TEXT));
    let mut p = provider("ollama", "openai", &ollama.url());
    p.local = true;
    let cfg = config(p);
    assert_eq!(cfg.ask(Job::Quick, "hi", None, &[], false).unwrap().text, "Hello, world");
    assert_eq!(ollama.count(), 1);
    // AI Plus that says it is European.
    let plus_stub = Stub::start(|req| {
        if req.path.ends_with("/info") {
            (200, vec![("content-type".into(), "application/json".into())], "{\"eu\":true,\"upstreams\":[\"mistral\"]}".into())
        } else {
            (200, vec![("content-type".into(), "text/event-stream".into())], OPENAI_TEXT.into())
        }
    });
    let mut plus = provider("plus", "openai", &plus_stub.url());
    plus.eu = Some(true);
    assert!(config(plus).ask(Job::Quick, "hi", None, &[], false).is_ok());
}

#[test]
fn with_the_switch_off_the_same_providers_work() {
    let _h = TempHome::new("eu-off");
    let s = Stub::start(sse(OPENAI_TEXT));
    let mut cfg = config(provider("openai", "openai", &s.url()));
    cfg.use_.eu_only = false;
    assert!(cfg.ask(Job::Quick, "hi", None, &[], false).is_ok());
    assert_eq!(s.count(), 1);
}
