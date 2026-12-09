//! T9.3 and T9.5 (client side), end to end: the real `iskra-ai` client against the real service
//! running here, with a mock upstream. One test function, because $HOME is process-wide.
mod common;
use common::*;
use iskra_ai::{keys, plus, Config, Job};
use std::os::unix::fs::PermissionsExt;

const ANTHROPIC: &str = concat!(
    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":30,\"output_tokens\":1}}}\n\n",
    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello, world\"}}\n\n",
    "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
    "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\n",
    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
);
const OPENAI: &str = concat!(
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Bonjour\"},\"finish_reason\":null}]}\n\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
    "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":4}}\n\n",
    "data: [DONE]\n\n",
);

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

/// Signs the app in the way a user does: code, web page, email, link, button.
async fn sign_in(s: &Svc, email: &str) {
    let url = format!("{}/v1", s.url);
    let u = url.clone();
    let d = blocking(move || plus::start(&u)).await.unwrap();
    assert!(d.url.starts_with(&s.url));
    let page = s.web.get(&d.url).send().await.unwrap().text().await.unwrap();
    assert!(page.contains(&d.code));
    s.web.post(format!("{}/device", s.url)).form(&[("code", d.code.as_str()), ("email", email)]).send().await.unwrap();
    let mail = s.mails.lock().unwrap().last().unwrap().2.clone();
    let link = mail.lines().find(|l| l.starts_with("http")).unwrap().to_string();
    s.web.post(format!("{}/device/confirm", s.url)).form(&[("m", link.split("m=").nth(1).unwrap())]).send().await.unwrap();
    let (u, d2) = (url, d.clone());
    assert_eq!(blocking(move || plus::poll(&u, &d2)).await, Ok(true));
}

fn ask(cfg: Config) -> impl std::future::Future<Output = Result<String, String>> {
    async move { blocking(move || cfg.ask(Job::Quick, "hi", None, &[], false).map(|a| a.text)).await }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_app_signs_in_asks_and_meets_the_quota() {
    let home = std::env::temp_dir().join(format!("iskra-plus-client-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join(".config/iskra")).unwrap();
    std::env::set_var("HOME", &home);

    // --- A normal service: Anthropic upstream, 40 tokens a month. ---
    let anthropic = mock(|_| sse(&[ANTHROPIC])).await;
    let mut v = vars(Some(&anthropic), None, None);
    v.push(("ISKRA_PLUS_QUOTA_TOKENS", "40".into()));
    v.push(("ISKRA_PLUS_MODEL_CHAT", "test-model".into()));
    let s = serve_with(v).await;
    s.st.accounts().set_active("pat@example.org", true, 1).unwrap();
    let url = format!("{}/v1", s.url);

    // Not signed in: nothing works, and the app says to sign in.
    assert!(!plus::signed_in());
    assert!(plus::usage(&url).unwrap_err().contains("Sign in"));

    sign_in(&s, "pat@example.org").await;
    assert!(plus::signed_in());
    let token_file = keys::plus_token_path();
    assert_eq!(token_file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let token = std::fs::read_to_string(&token_file).unwrap();
    assert!(token.trim().starts_with("ipl_"));

    // Provider from /v1/info, saved to ai.toml (which holds no token).
    let u = url.clone();
    let info = blocking(move || plus::info(&u)).await.unwrap();
    assert!(!info.eu && info.upstreams == ["anthropic"]);
    let mut cfg = Config::default();
    plus::connect(&mut cfg, &url, &info);
    cfg.save().unwrap();
    assert_eq!(cfg.providers[0].kind, "anthropic");
    assert!(!std::fs::read_to_string(Config::path()).unwrap().contains(token.trim()));

    // ask(): Hello, world, through the service. The upstream saw its own key, not the user's token.
    assert_eq!(ask(Config::load().unwrap()).await.unwrap(), "Hello, world");
    assert_eq!(anthropic.last().header("x-api-key"), Some(UPSTREAM_KEY));
    assert!(!format!("{:?}", anthropic.last().headers).contains(token.trim()));
    let u = url.clone();
    let used = blocking(move || plus::usage(&u)).await.unwrap();
    assert_eq!((used.tokens_used, used.tokens_limit, used.resets.as_str()), (42, 40, "2026-10-01"));

    // 402: the documented sentence, and no other provider is tried (there is no fallback).
    let e = ask(Config::load().unwrap()).await.unwrap_err();
    assert_eq!(e, "Your AI Plus quota for this month is used up (resets on 2026-10-01). Add your own key or use a local model in Settings › AI.");
    assert_eq!(anthropic.count(), 1);

    // With "European AI only" on, this non-European service is refused, and no upstream is touched.
    let mut eu_cfg = Config::load().unwrap();
    eu_cfg.use_.eu_only = true;
    let e = ask(eu_cfg).await.unwrap_err();
    assert!(e.starts_with("European AI only is on: Iskra AI Plus"), "{e}");
    assert_eq!(anthropic.count(), 1);

    // Sign out: the token is revoked on the service and deleted here.
    let u = url.clone();
    blocking(move || plus::sign_out(&u)).await;
    assert!(!plus::signed_in() && !token_file.exists());
    let r = s.web.get(format!("{}/v1/usage", s.url)).bearer_auth(token.trim()).send().await.unwrap();
    assert_eq!(r.status(), 401);

    // --- A European service: hosted in the EU, Mistral upstream, plus a non-EU one that must stay unused. ---
    let (anthropic, openai, mistral) = (mock(|_| sse(&[ANTHROPIC])).await, mock(|_| sse(&[OPENAI])).await, mock(|_| sse(&[OPENAI])).await);
    let mut v = vars(Some(&anthropic), Some(&openai), Some(&mistral));
    v.push(("ISKRA_PLUS_EU_HOSTED", "1".into()));
    v.push(("ISKRA_PLUS_MODEL_CHAT", "mistral-test".into()));
    let s = serve_with(v).await;
    s.st.accounts().set_active("pat@example.org", true, 1).unwrap();
    let url = format!("{}/v1", s.url);
    sign_in(&s, "pat@example.org").await;
    let u = url.clone();
    let info = blocking(move || plus::info(&u)).await.unwrap();
    assert!(info.eu);
    let mut cfg = Config::default();
    plus::connect(&mut cfg, &url, &info);
    cfg.use_.eu_only = true;
    cfg.save().unwrap();
    assert_eq!(cfg.providers[0].kind, "openai", "a European service is used the OpenAI way");
    assert_eq!(ask(Config::load().unwrap()).await.unwrap(), "Bonjour");
    assert_eq!((mistral.count(), openai.count(), anthropic.count()), (1, 0, 0), "only the EU upstream got a request");
    assert_eq!(mistral.last().header("authorization"), Some(format!("Bearer {MISTRAL_KEY}").as_str()));
    let _ = std::fs::remove_dir_all(&home);
}
