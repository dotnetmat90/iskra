//! T9.1 and T9.5 (server): the proxy against a mock upstream. No real provider is ever contacted.
mod common;
use common::*;
use futures_util::StreamExt;
use serde_json::{json, Value};

const MSG_START: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":25,\"output_tokens\":1}}}\n\n";
const MSG_TEXT: &str = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n";
const MSG_DELTA: &str = "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":42}}\n\n";
const MSG_STOP: &str = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

async fn post(s: &Svc, path: &str, token: &str, body: Value) -> reqwest::Response {
    s.web.post(format!("{}{path}", s.url)).bearer_auth(token).json(&body).send().await.unwrap()
}

#[tokio::test]
async fn a_stream_passes_through_unchanged_and_usage_comes_from_the_final_chunks() {
    let up = mock(|_| sse(&[MSG_START, MSG_TEXT, MSG_DELTA, MSG_STOP])).await;
    let s = serve_with(vars(Some(&up), None, None)).await;
    let token = s.user("a@example.org");
    let r = post(&s, "/v1/messages", &token, json!({"model": "m", "stream": true, "messages": []})).await;
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().contains("event-stream"));
    let mut got = Vec::new();
    let mut stream = r.bytes_stream();
    while let Some(c) = stream.next().await {
        got.push(String::from_utf8(c.unwrap().to_vec()).unwrap());
    }
    assert_eq!(got.concat(), [MSG_START, MSG_TEXT, MSG_DELTA, MSG_STOP].concat(), "bytes and order unchanged");
    assert!(got.len() >= 2, "chunks arrive as they are sent, not in one piece at the end: {}", got.len());
    assert_eq!(s.tokens_when(&token, 25 + 42).await, 67);
    // The upstream got its own key and no trace of the user's token.
    let seen = up.last();
    assert_eq!(seen.path, "/v1/messages");
    assert_eq!(seen.header("x-api-key"), Some(UPSTREAM_KEY));
    assert!(!format!("{:?}", seen.headers).contains(&token));
}

#[tokio::test]
async fn an_openai_stream_is_asked_for_usage_and_counted() {
    let last = "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":7}}\n\n";
    let up = mock(move |_| sse(&["data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n", last, "data: [DONE]\n\n"])).await;
    let s = serve_with(vars(None, Some(&up), None)).await;
    let token = s.user("a@example.org");
    let r = post(&s, "/v1/chat/completions", &token, json!({"model": "m", "stream": true, "messages": []})).await;
    assert!(r.text().await.unwrap().ends_with("data: [DONE]\n\n"));
    let seen = up.last();
    let body: Value = serde_json::from_str(&seen.body).unwrap();
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(seen.header("authorization"), Some(format!("Bearer {UPSTREAM_KEY}").as_str()));
    assert_eq!(s.tokens_when(&token, 17).await, 17);
}

#[tokio::test]
async fn the_quota_stops_at_402_and_resets_next_month() {
    let up = mock(|_| json(200, "{\"usage\":{\"input_tokens\":100,\"output_tokens\":20}}")).await;
    let mut v = vars(Some(&up), None, None);
    v.push(("ISKRA_PLUS_QUOTA_TOKENS", "100".into()));
    let s = serve_with(v).await;
    let token = s.user("a@example.org");
    s.clock.store(1_798_761_599, std::sync::atomic::Ordering::SeqCst); // 2026-12-31 23:59:59
    assert_eq!(post(&s, "/v1/messages", &token, json!({"messages": []})).await.status(), 200);
    let r = post(&s, "/v1/messages", &token, json!({"messages": []})).await;
    assert_eq!(r.status(), 402);
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"error": "quota_exceeded", "resets": "2027-01-01"}));
    assert_eq!(up.count(), 1, "nothing was sent upstream for the refused request, and no other provider was tried");
    let u = s.usage(&token).await;
    assert_eq!((u["tokens_used"].as_u64(), u["tokens_limit"].as_u64()), (Some(120), Some(100)));
    s.clock.store(1_798_761_600, std::sync::atomic::Ordering::SeqCst); // 2027-01-01
    assert_eq!(post(&s, "/v1/messages", &token, json!({"messages": []})).await.status(), 200);
    assert_eq!(s.usage(&token).await["tokens_used"], 120);
}

#[tokio::test]
async fn transcription_seconds_have_their_own_quota() {
    let up = mock(|_| json(200, "{\"text\":\"hello\",\"duration\":3.2}")).await;
    let mut v = vars(None, Some(&up), None);
    v.push(("ISKRA_PLUS_QUOTA_AUDIO_SECS", "4".into()));
    let s = serve_with(v).await;
    let token = s.user("a@example.org");
    let send = || s.web.post(format!("{}/v1/audio/transcriptions", s.url)).bearer_auth(&token).header("content-type", "multipart/form-data; boundary=x").body("--x--").send();
    assert_eq!(send().await.unwrap().status(), 200);
    assert_eq!(s.usage(&token).await["audio_secs_used"], 4);
    assert_eq!(send().await.unwrap().status(), 402);
    assert_eq!(up.count(), 1);
}

#[tokio::test]
async fn bad_revoked_and_inactive_tokens_are_refused() {
    let up = mock(|_| json(200, "{}")).await;
    let s = serve_with(vars(Some(&up), None, None)).await;
    let token = s.user("a@example.org");
    let call = |t: Option<String>| {
        let mut r = s.web.post(format!("{}/v1/messages", s.url)).json(&json!({}));
        if let Some(t) = t {
            r = r.bearer_auth(t);
        }
        r.send()
    };
    assert_eq!(call(None).await.unwrap().status(), 401);
    assert_eq!(call(Some("ipl_wrong".into())).await.unwrap().status(), 401);
    // Anthropic-style clients send the token as x-api-key.
    let r = s.web.post(format!("{}/v1/messages", s.url)).header("x-api-key", &token).json(&json!({})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    // Inactive subscription: 403.
    s.st.accounts().set_active("a@example.org", false, 1).unwrap();
    let r = call(Some(token.clone())).await.unwrap();
    assert_eq!((r.status().as_u16(), r.json::<Value>().await.unwrap()), (403, json!({"error": "subscription_inactive"})));
    s.st.accounts().set_active("a@example.org", true, 2).unwrap();
    assert_eq!(call(Some(token.clone())).await.unwrap().status(), 200);
    // Revoked (sign out): 401, and the token is stored only as a hash.
    assert_eq!(s.web.post(format!("{}/v1/signout", s.url)).bearer_auth(&token).send().await.unwrap().status(), 200);
    assert_eq!(call(Some(token.clone())).await.unwrap().status(), 401);
    assert_eq!(up.count(), 2);
    let stored = std::fs::read_to_string(s.st.cfg.data_dir.join("events.jsonl")).unwrap();
    assert!(!stored.contains(&token) && stored.contains(&iskra_ai_plus::auth::sha256_hex(&token)));
}

#[tokio::test]
async fn the_upstream_key_is_in_no_response_and_no_log_line() {
    // Every kind of answer, each one echoing the key the way a careless upstream might.
    let up = mock(|r| {
        let key = r.header("x-api-key").unwrap_or("").to_string();
        match r.body.len() % 4 {
            0 => json(400, &format!("{{\"error\":{{\"message\":\"bad request {key}\"}}}}")),
            1 => json(500, &format!("oops {key}")),
            2 => json(401, &format!("{{\"error\":\"invalid key {key}\"}}")),
            _ => json(200, &format!("{{\"usage\":{{\"input_tokens\":1}},\"echo\":\"{key}\"}}")),
        }
    })
    .await;
    let s = serve_with(vars(Some(&up), None, None)).await;
    let token = s.user("a@example.org");
    let mut seen = String::new();
    for pad in 0..4 {
        let r = post(&s, "/v1/messages", &token, json!({"pad": "x".repeat(pad)})).await;
        let head = format!("{:?}", r.headers());
        seen += &format!("{head}\n{}\n", r.text().await.unwrap());
    }
    for path in ["/v1/info", "/v1/usage"] {
        let r = s.web.get(format!("{}{path}", s.url)).bearer_auth(&token).send().await.unwrap();
        seen += &r.text().await.unwrap();
    }
    assert!(up.seen.lock().unwrap().iter().all(|r| r.header("x-api-key") == Some(UPSTREAM_KEY)), "the mock really got the key");
    assert!(!seen.contains(UPSTREAM_KEY), "key in a response: {seen}");
    let logs = s.all_logs();
    assert!(logs.contains("-> anthropic"), "something was logged: {logs}");
    assert!(!logs.contains(UPSTREAM_KEY), "key in the log: {logs}");
    assert!(!logs.contains(&token), "a user token in the log");
    assert!(!logs.contains("a@example.org"), "an email in the log");
    assert!(!format!("{:?}", s.st.cfg.upstreams).contains(UPSTREAM_KEY));
    // An upstream that cannot be reached: the error is generic, and the log has no key either.
    let dead = serve_with(vec![("ANTHROPIC_API_KEY", UPSTREAM_KEY.into()), ("ISKRA_PLUS_ANTHROPIC_URL", "http://127.0.0.1:1/v1".into())]).await;
    let t = dead.user("b@example.org");
    let r = post(&dead, "/v1/messages", &t, json!({})).await;
    assert_eq!(r.status(), 502);
    assert!(!dead.all_logs().contains(UPSTREAM_KEY));
}

#[tokio::test]
async fn european_only_requests_go_to_eu_upstreams_and_nowhere_else() {
    let (anthropic, openai, mistral) = (mock(|_| json(200, "{}")).await, mock(|_| json(200, "{}")).await, mock(|_| json(200, "{}")).await);
    let mut v = vars(Some(&anthropic), Some(&openai), Some(&mistral));
    v.push(("ISKRA_PLUS_EU_HOSTED", "1".into()));
    let s = serve_with(v).await;
    let token = s.user("a@example.org");
    let eu = |path: &'static str| s.web.post(format!("{}{path}", s.url)).bearer_auth(&token).header("x-iskra-eu-only", "1").json(&json!({})).send();
    assert_eq!(eu("/v1/chat/completions").await.unwrap().status(), 200);
    assert_eq!(eu("/v1/audio/transcriptions").await.unwrap().status(), 200);
    assert_eq!(mistral.count(), 2);
    assert_eq!(mistral.last().header("authorization"), Some(format!("Bearer {MISTRAL_KEY}").as_str()));
    // There is no European Messages API: refused, not sent to Anthropic.
    let r = eu("/v1/messages").await.unwrap();
    assert_eq!((r.status().as_u16(), r.json::<Value>().await.unwrap()), (503, json!({"error": "eu_only_unavailable"})));
    assert_eq!((anthropic.count(), openai.count()), (0, 0), "a non-EU upstream received a request");
    // Without the header the normal upstreams are used.
    assert_eq!(post(&s, "/v1/chat/completions", &token, json!({})).await.status(), 200);
    assert_eq!(openai.count(), 1);
}

#[tokio::test]
async fn european_only_with_no_eu_upstream_is_refused() {
    let openai = mock(|_| json(200, "{}")).await;
    let s = serve_with(vars(None, Some(&openai), None)).await;
    let token = s.user("a@example.org");
    let r = s.web.post(format!("{}/v1/chat/completions", s.url)).bearer_auth(&token).header("x-iskra-eu-only", "1").json(&json!({})).send().await.unwrap();
    assert_eq!((r.status().as_u16(), r.json::<Value>().await.unwrap()), (503, json!({"error": "eu_only_unavailable"})));
    assert_eq!(openai.count(), 0);
}

#[tokio::test]
async fn info_says_eu_only_when_hosted_in_the_eu_with_an_eu_upstream() {
    let m = mock(|_| json(200, "{}")).await;
    for (hosted, mistral, want) in [(true, true, true), (true, false, false), (false, true, false), (false, false, false)] {
        let mut v = vars(Some(&m), None, mistral.then_some(&m));
        if hosted {
            v.push(("ISKRA_PLUS_EU_HOSTED", "1".into()));
        }
        let s = serve_with(v).await;
        let i: Value = s.web.get(format!("{}/v1/info", s.url)).send().await.unwrap().json().await.unwrap();
        assert_eq!(i["eu"], want, "hosted={hosted} mistral={mistral}");
        assert!(i["upstreams"].as_array().unwrap().contains(&json!("anthropic")));
        assert!(!i.to_string().contains(UPSTREAM_KEY) && !i.to_string().contains(MISTRAL_KEY));
    }
}
