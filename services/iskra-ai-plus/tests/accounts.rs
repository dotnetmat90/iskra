//! T9.2: the billing webhook, and the device sign-in end to end (the dev mailer only captures).
mod common;
use common::*;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

fn signed(ts: u64, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(WEBHOOK_SECRET.as_bytes()).unwrap();
    mac.update(format!("{ts}:{body}").as_bytes());
    format!("ts={ts};h1={}", iskra_ai_plus::auth::hex(&mac.finalize().into_bytes()))
}

fn event(kind: &str, status: &str) -> String {
    json!({"event_type": kind, "data": {"status": status, "customer": {"email": "Pat@Example.org"}}}).to_string()
}

async fn hook(s: &Svc, header: Option<String>, body: &str) -> (u16, Value) {
    let mut r = s.web.post(format!("{}/webhook/billing", s.url)).body(body.to_string());
    if let Some(h) = header {
        r = r.header("paddle-signature", h);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

#[tokio::test]
async fn the_webhook_checks_the_signature_and_the_age() {
    let s = serve(&[("ISKRA_PLUS_WEBHOOK_SECRET", WEBHOOK_SECRET)]).await;
    let now = s.st.now();
    let on = event("subscription.activated", "active");
    let active = || s.st.accounts().is_active("pat@example.org");

    // Refused, and nothing changes: bad signature, tampered body, missing header, wrong secret, a bad header.
    let mut wrong = Hmac::<Sha256>::new_from_slice(b"another-secret").unwrap();
    wrong.update(format!("{now}:{on}").as_bytes());
    let wrong = format!("ts={now};h1={}", iskra_ai_plus::auth::hex(&wrong.finalize().into_bytes()));
    for (h, why) in [
        (Some(format!("ts={now};h1={}", "00".repeat(32))), "bad_signature"),
        (Some(signed(now, &event("subscription.activated", "paused"))), "bad_signature"), // signed for another body
        (None, "missing_signature"),
        (Some(wrong), "bad_signature"),
        (Some("garbage".into()), "bad_signature"),
        (Some(format!("ts={now}")), "bad_signature"),
        (Some(format!("h1={}", "ab".repeat(32))), "bad_signature"),
    ] {
        let (code, body) = hook(&s, h.clone(), &on).await;
        assert_eq!((code, body["error"].as_str().unwrap()), (401, why), "{h:?}");
    }
    assert!(!active());

    // A good one switches the subscription on (the email is normalised) ...
    assert_eq!(hook(&s, Some(signed(now, &on)), &on).await.0, 200);
    assert!(active());
    // ... a replay of an old, correctly signed one is refused, in the past and in the future ...
    let off = event("subscription.canceled", "canceled");
    for ts in [now - 301, now + 301] {
        let (code, body) = hook(&s, Some(signed(ts, &off)), &off).await;
        assert_eq!((code, body["error"].as_str().unwrap()), (401, "stale"));
    }
    assert!(active(), "a stale event changed nothing");
    // ... and a fresh cancel switches it off. An event that does not matter is acknowledged and ignored.
    assert_eq!(hook(&s, Some(signed(now - 299, &off)), &off).await.0, 200);
    assert!(!active());
    let other = event("transaction.completed", "");
    assert_eq!(hook(&s, Some(signed(now, &other)), &other).await.1["ignored"], true);
}

#[tokio::test]
async fn without_a_webhook_secret_nothing_is_accepted() {
    let s = serve(&[]).await;
    let on = event("subscription.activated", "active");
    assert_eq!(hook(&s, Some(signed(s.st.now(), &on)), &on).await.0, 503);
    assert!(!s.st.accounts().is_active("pat@example.org"));
}

fn link_in(mail: &str) -> String {
    mail.lines().find(|l| l.starts_with("http")).unwrap().to_string()
}

#[tokio::test]
async fn a_device_signs_in_through_an_emailed_link_and_gets_its_token_once() {
    let up = mock(|_| json(200, "{\"usage\":{\"input_tokens\":2,\"output_tokens\":3}}")).await;
    let mut v = vars(Some(&up), None, None);
    v.push(("ISKRA_PLUS_WEBHOOK_SECRET", WEBHOOK_SECRET.into()));
    let s = serve_with(v).await;
    let now = s.st.now();

    // The app asks for a code.
    let d: Value = s.web.post(format!("{}/v1/device", s.url)).send().await.unwrap().json().await.unwrap();
    let (code, device) = (d["code"].as_str().unwrap().to_string(), d["device"].as_str().unwrap().to_string());
    assert!(d["url"].as_str().unwrap().ends_with(&format!("/device?code={code}")));
    let poll = || async {
        let r = s.web.post(format!("{}/v1/device/token", s.url)).json(&json!({"device": device})).send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };
    assert_eq!(poll().await, (202, json!({"status": "pending"})));

    // The user opens the page and gives an email that has no subscription: the answer looks the same, no mail goes.
    let page = s.web.get(d["url"].as_str().unwrap()).send().await.unwrap().text().await.unwrap();
    assert!(page.contains(&code) && page.contains("type=email"));
    let ask = |email: &str| s.web.post(format!("{}/device", s.url)).form(&[("code", code.as_str()), ("email", email)]).send();
    let first = ask("pat@example.org").await.unwrap().text().await.unwrap();
    assert!(first.contains("Check your email") && s.mails.lock().unwrap().is_empty());

    // The subscription starts (the webhook), and now the mail goes. A second ask within a minute does not send another.
    let on = event("subscription.activated", "active");
    assert_eq!(hook(&s, Some(signed(now, &on)), &on).await.0, 200);
    assert_eq!(ask("PAT@example.org").await.unwrap().text().await.unwrap(), first);
    assert_eq!(ask("pat@example.org").await.unwrap().text().await.unwrap(), first);
    let mails = s.mails.lock().unwrap().clone();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].0, "pat@example.org");
    let link = link_in(&mails[0].2);

    // Opening the link (an email scanner does) approves nothing; pressing the button does.
    let opened = s.web.get(&link).send().await.unwrap().text().await.unwrap();
    assert!(opened.contains("<form method=post") && !opened.contains("Signed in</h1>"));
    assert_eq!(poll().await.0, 202);
    let m = link.split("m=").nth(1).unwrap();
    let done = s.web.post(format!("{}/device/confirm", s.url)).form(&[("m", m)]).send().await.unwrap().text().await.unwrap();
    assert!(done.contains("Signed in"));
    // The link works once.
    assert!(s.web.post(format!("{}/device/confirm", s.url)).form(&[("m", m)]).send().await.unwrap().text().await.unwrap().contains("expired"));

    // The app receives the token once, and it works.
    let (code200, body) = poll().await;
    assert_eq!(code200, 200);
    let token = body["token"].as_str().unwrap().to_string();
    assert_eq!(poll().await.0, 410);
    let r = s.web.post(format!("{}/v1/messages", s.url)).bearer_auth(&token).json(&json!({})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(s.tokens_when(&token, 5).await, 5);
    // Only the hash is on disk, and no log line holds the token, the link or the email.
    let stored = std::fs::read_to_string(s.st.cfg.data_dir.join("events.jsonl")).unwrap();
    assert!(!stored.contains(&token));
    let logs = s.all_logs();
    assert!(!logs.contains(&token) && !logs.contains(m) && !logs.contains("pat@example.org"));
}

#[tokio::test]
async fn a_bad_code_or_device_gets_nothing() {
    let s = serve(&[]).await;
    let r = s.web.post(format!("{}/v1/device/token", s.url)).json(&json!({"device": "nope"})).send().await.unwrap();
    assert_eq!(r.status(), 410);
    let r = s.web.post(format!("{}/device", s.url)).form(&[("code", "<script>"), ("email", "a@b.org")]).send().await.unwrap();
    assert!(!r.text().await.unwrap().contains("<script>"));
    let page = s.web.get(format!("{}/device?code=%3Cscript%3E", s.url)).send().await.unwrap().text().await.unwrap();
    assert!(!page.contains("<script>"));
    // A flow that is too old is gone.
    let d: Value = s.web.post(format!("{}/v1/device", s.url)).send().await.unwrap().json().await.unwrap();
    s.clock.fetch_add(601, std::sync::atomic::Ordering::SeqCst);
    let r = s.web.post(format!("{}/v1/device/token", s.url)).json(&json!({"device": d["device"]})).send().await.unwrap();
    assert_eq!(r.status(), 410);
}
