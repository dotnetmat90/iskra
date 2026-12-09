//! A mock upstream, and the service on 127.0.0.1 with a capturing log and mailer. Fake keys only.
#![allow(dead_code)]
use axum::{body::Body, extract::Request, response::Response};
use iskra_ai_plus::{signin::Mailer, AppState, Config};
use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

pub const UPSTREAM_KEY: &str = "sk-test-upstream-key-not-real-0001";
pub const MISTRAL_KEY: &str = "sk-test-mistral-key-not-real-0002";
pub const WEBHOOK_SECRET: &str = "whsec-test-not-a-secret";

#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Seen {
    pub fn header(&self, n: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.as_str())
    }
}

/// What the mock answers: status, content type, and chunks with a pause before each.
pub struct Reply {
    pub status: u16,
    pub ctype: &'static str,
    pub chunks: Vec<(u64, String)>,
}

pub fn json(status: u16, body: &str) -> Reply {
    Reply { status, ctype: "application/json", chunks: vec![(0, body.to_string())] }
}

pub fn sse(chunks: &[&str]) -> Reply {
    Reply { status: 200, ctype: "text/event-stream", chunks: chunks.iter().map(|c| (60, c.to_string())).collect() }
}

pub struct Mock {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl Mock {
    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
    pub fn last(&self) -> Seen {
        self.seen.lock().unwrap().last().cloned().expect("the mock saw no request")
    }
}

pub async fn mock(reply: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Mock {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let reply = Arc::new(reply);
    let app = axum::Router::new().fallback(move |req: Request| {
        let (log, reply) = (log.clone(), reply.clone());
        async move {
            let (parts, body) = req.into_parts();
            let bytes = axum::body::to_bytes(body, 1 << 26).await.unwrap_or_default();
            let s = Seen {
                path: parts.uri.path().to_string(),
                headers: parts.headers.iter().map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string())).collect(),
                body: String::from_utf8_lossy(&bytes).to_string(),
            };
            log.lock().unwrap().push(s.clone());
            let r = reply(&s);
            let stream = futures_util::stream::unfold(r.chunks.into_iter(), |mut it| async move {
                let (ms, c) = it.next()?;
                tokio::time::sleep(Duration::from_millis(ms)).await;
                Some((Ok::<_, Infallible>(axum::body::Bytes::from(c)), it))
            });
            Response::builder().status(r.status).header("content-type", r.ctype).body(Body::from_stream(stream)).unwrap()
        }
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    Mock { url, seen }
}

pub type Mails = Arc<Mutex<Vec<(String, String, String)>>>;

struct CapMailer(Mails);
impl Mailer for CapMailer {
    fn send(&self, to: &str, subject: &str, body: &str) {
        self.0.lock().unwrap().push((to.into(), subject.into(), body.into()));
    }
}

pub struct Svc {
    pub url: String,
    pub st: Arc<AppState>,
    pub logs: Arc<Mutex<Vec<String>>>,
    pub mails: Mails,
    pub clock: Arc<AtomicU64>,
    pub web: reqwest::Client,
}

static N: AtomicU64 = AtomicU64::new(0);

/// The service with `vars` as its settings (see Config::from_lookup).
pub async fn serve(vars: &[(&str, &str)]) -> Svc {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let dir = std::env::temp_dir().join(format!("iskra-plus-it-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&dir);
    let mut map: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    map.insert("ISKRA_PLUS_DATA".into(), dir.display().to_string());
    map.insert("ISKRA_PLUS_URL".into(), url.clone());
    let cfg = Config::from_lookup(&|k| map.get(k).cloned());
    let (logs, mails) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
    let sink = logs.clone();
    let mut st = AppState::new(cfg, Box::new(CapMailer(mails.clone())), Box::new(move |l| sink.lock().unwrap().push(l.to_string()))).unwrap();
    let clock = Arc::new(AtomicU64::new(1_790_000_000)); // 2026-09-21
    let c = clock.clone();
    st.clock = Box::new(move || c.load(Ordering::SeqCst));
    let st = Arc::new(st);
    let app = iskra_ai_plus::router(st.clone());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let web = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    Svc { url, st, logs, mails, clock, web }
}

impl Svc {
    /// A subscriber with a token (made directly: the sign-in flow has its own test).
    pub fn user(&self, email: &str) -> String {
        let now = self.st.now();
        self.st.accounts().set_active(email, true, now).unwrap();
        self.st.accounts().add_token(email, now).unwrap()
    }

    pub fn all_logs(&self) -> String {
        self.logs.lock().unwrap().join("\n")
    }

    pub async fn usage(&self, token: &str) -> serde_json::Value {
        let r = self.web.get(format!("{}/v1/usage", self.url)).bearer_auth(token).send().await.unwrap();
        r.json().await.unwrap()
    }

    /// The tokens counted so far; waits until they reach `want` (a stream is booked when it ends).
    pub async fn tokens_when(&self, token: &str, want: u64) -> u64 {
        for _ in 0..40 {
            let n = self.usage(token).await["tokens_used"].as_u64().unwrap();
            if n == want {
                return n;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.usage(token).await["tokens_used"].as_u64().unwrap()
    }
}

pub fn vars<'a>(anthropic: Option<&'a Mock>, openai: Option<&'a Mock>, mistral: Option<&'a Mock>) -> Vec<(&'static str, String)> {
    let mut v = Vec::new();
    if let Some(m) = anthropic {
        v.push(("ANTHROPIC_API_KEY", UPSTREAM_KEY.to_string()));
        v.push(("ISKRA_PLUS_ANTHROPIC_URL", m.url.clone()));
    }
    if let Some(m) = openai {
        v.push(("OPENAI_API_KEY", UPSTREAM_KEY.to_string()));
        v.push(("ISKRA_PLUS_OPENAI_URL", m.url.clone()));
    }
    if let Some(m) = mistral {
        v.push(("MISTRAL_API_KEY", MISTRAL_KEY.to_string()));
        v.push(("ISKRA_PLUS_MISTRAL_URL", m.url.clone()));
    }
    v
}

pub async fn serve_with(extra: Vec<(&'static str, String)>) -> Svc {
    let v: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (*k, v.as_str())).collect();
    serve(&v).await
}
