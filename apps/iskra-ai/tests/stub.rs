//! ask() and stream() end to end against stub servers that answer like Anthropic and like OpenAI.
mod common;
use common::*;
use iskra_ai::{Config, Event, Job, Provider, Stop};
use serde_json::json;

const ANTHROPIC_TEXT: &str = include_str!("fixtures/anthropic-text.sse");
const ANTHROPIC_TOOL: &str = include_str!("fixtures/anthropic-tool.sse");
const OPENAI_TEXT: &str = include_str!("fixtures/openai-text.sse");
const OPENAI_TOOL: &str = include_str!("fixtures/openai-tool.sse");

/// A config with one provider (its id is its kind: "anthropic" or "openai", so it needs a key)
/// at `url`, used for both jobs. The fake key is saved.
fn config(kind: &str, url: &str) -> Config {
    let mut cfg = Config::default();
    cfg.providers.push(Provider { id: kind.into(), kind: kind.into(), url: url.into(), local: false, tools: true, eu: None });
    cfg.use_.chat = Some(format!("{kind}:test-model"));
    cfg.use_.quick = Some(format!("{kind}:test-model"));
    iskra_ai::keys::set(kind, FAKE_KEY).unwrap();
    cfg
}

#[test]
fn ask_against_an_anthropic_stub() {
    let _h = TempHome::new("anth");
    let stub = Stub::start(sse(ANTHROPIC_TEXT));
    let a = config("anthropic", &stub.url()).ask(Job::Quick, "say hi", Some("the text"), &[], false).unwrap();
    assert_eq!(a.text, "Hello, world");
    let seen = stub.seen.lock().unwrap();
    assert_eq!(seen[0].path, "/v1/messages");
    assert_eq!(seen[0].header("x-api-key"), Some(FAKE_KEY));
    let body: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(body["model"], "test-model");
    assert!(body["messages"][0]["content"][0]["text"].as_str().unwrap().contains("<text>\nthe text\n</text>"));
}

#[test]
fn ask_against_an_openai_stub_with_json() {
    let _h = TempHome::new("oai");
    let stub = Stub::start(sse("data: {\"choices\":[{\"delta\":{\"content\":\"```json\\n{\\\"a\\\": 1}\\n```\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"));
    let a = config("openai", &stub.url()).ask(Job::Quick, "give json", None, &[], true).unwrap();
    assert_eq!(a.json["a"], 1);
    let seen = stub.seen.lock().unwrap();
    assert_eq!(seen[0].path, "/v1/chat/completions");
    assert_eq!(seen[0].header("authorization"), Some(format!("Bearer {FAKE_KEY}").as_str()));
}

#[test]
fn stream_returns_tool_calls_from_both_formats() {
    let _h = TempHome::new("tools");
    let tools = vec![json!({"name": "open", "description": "Open", "input_schema": {"type": "object", "properties": {}}})];
    for (kind, fixture) in [("anthropic", ANTHROPIC_TOOL), ("openai", OPENAI_TOOL)] {
        let stub = Stub::start(sse(fixture));
        let mut calls = Vec::new();
        let mut last = None;
        let blocks = config(kind, &stub.url())
            .stream(Job::Chat, "sys", &[json!({"role": "user", "content": "open it"})], &tools, &mut |e| {
                match e {
                    Event::ToolCall { name, input, .. } => calls.push((name, input)),
                    Event::Done(s) => last = Some(s),
                    _ => {}
                }
                true
            })
            .unwrap();
        assert_eq!(calls, vec![("open".to_string(), json!({"target": "https://example.org"}))], "{kind}");
        assert_eq!(last, Some(Stop::ToolUse));
        assert_eq!(blocks.len(), 2);
        // The tools reached the stub in the provider's own shape.
        let body: serde_json::Value = serde_json::from_str(&stub.seen.lock().unwrap()[0].body).unwrap();
        assert!(if kind == "anthropic" { body["tools"][0]["input_schema"].is_object() } else { body["tools"][0]["function"]["parameters"].is_object() });
    }
}

#[test]
fn a_fake_key_never_appears_in_an_error() {
    let _h = TempHome::new("leak");
    for (status, body) in [(401, format!("{{\"error\":{{\"message\":\"bad key {FAKE_KEY}\"}}}}")), (500, format!("oops {FAKE_KEY}")), (400, format!("{{\"error\":{{\"message\":\"echo {FAKE_KEY}\"}}}}"))] {
        for kind in ["anthropic", "openai"] {
            let b = body.clone();
            let stub = Stub::start(move |_| (status, vec![], b.clone()));
            let err = config(kind, &stub.url()).ask(Job::Quick, "hi", None, &[], false).unwrap_err();
            assert!(!err.contains(FAKE_KEY), "{status} {kind}: {err}");
            assert!(!err.is_empty());
        }
    }
    // A server that is not there: the error names the host, not the key.
    let err = config("openai", "http://127.0.0.1:1/v1").ask(Job::Quick, "hi", None, &[], false).unwrap_err();
    assert!(!err.contains(FAKE_KEY));
}

#[test]
fn redirects_are_not_followed() {
    let _h = TempHome::new("redir");
    let other = Stub::start(sse(OPENAI_TEXT));
    let target = format!("{}/steal", other.url());
    let stub = Stub::start(move |_| (307, vec![("location".into(), target.clone())], String::new()));
    let err = config("openai", &stub.url()).ask(Job::Quick, "hi", None, &[], false).unwrap_err();
    assert!(err.contains("redirect"), "{err}");
    assert_eq!(other.count(), 0, "the key must not follow a redirect");
}

#[test]
fn no_key_and_cloud_off() {
    let _h = TempHome::new("nokey");
    let stub = Stub::start(sse(OPENAI_TEXT));
    let mut cfg = config("openai", &stub.url());
    iskra_ai::keys::remove("openai");
    assert_eq!(cfg.ask(Job::Quick, "hi", None, &[], false).unwrap_err(), "no_key");
    assert_eq!(stub.count(), 0);
    // Cloud off: a provider that is not on this computer is refused; one on loopback is not.
    iskra_ai::keys::set("openai", FAKE_KEY).unwrap();
    cfg.use_.cloud = false;
    cfg.providers[0].url = "https://api.example.invalid/v1".into();
    assert!(cfg.ask(Job::Quick, "hi", None, &[], false).unwrap_err().contains("Cloud AI is off"));
    cfg.providers[0].url = stub.url();
    assert!(cfg.ask(Job::Quick, "hi", None, &[], false).is_ok());
}

#[test]
fn models_test_and_tools_probe() {
    let _h = TempHome::new("probe");
    let stub = Stub::start(|req| {
        if req.path.ends_with("/models") {
            (200, vec![], "{\"data\":[{\"id\":\"b-model\"},{\"id\":\"a-model\"}]}".into())
        } else if req.body.contains("\"tools\"") {
            (200, vec![], OPENAI_TOOL.into())
        } else {
            (200, vec![], OPENAI_TEXT.into())
        }
    });
    let cfg = config("openai", &stub.url());
    let p = cfg.providers[0].clone();
    assert_eq!(iskra_ai::probe::models(&cfg, &p).unwrap(), vec!["a-model", "b-model"]);
    assert!(iskra_ai::probe::test(&cfg, &p, "a-model").is_ok());
    assert_eq!(iskra_ai::probe::tools_supported(&cfg, &p, "a-model"), Ok(true));
    // A model that answers in text only cannot use tools.
    let plain = Stub::start(sse(OPENAI_TEXT));
    let cfg = config("openai", &plain.url());
    assert_eq!(iskra_ai::probe::tools_supported(&cfg, &cfg.providers[0], "m"), Ok(false));
}
