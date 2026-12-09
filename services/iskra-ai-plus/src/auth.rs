//! Accounts: who has an active subscription, and which tokens belong to whom. One append-only
//! JSON-lines file (`events.jsonl`) with an in-memory index. A token is stored only as its SHA-256.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).expect("the system has no random source");
    hex(&b)
}

/// A value that must never be printed: `{:?}` shows "***".
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

pub fn normalize_email(e: &str) -> String {
    e.trim().to_ascii_lowercase()
}

pub fn valid_email(e: &str) -> bool {
    let Some((user, host)) = e.split_once('@') else { return false };
    e.len() <= 254 && !user.is_empty() && host.contains('.') && !host.contains('@') && !e.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | ','))
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op")]
enum Ev {
    #[serde(rename = "sub")]
    Sub { email: String, active: bool, ts: u64 },
    #[serde(rename = "token")]
    Token { hash: String, email: String, ts: u64 },
    #[serde(rename = "revoke")]
    Revoke { hash: String, ts: u64 },
}

pub struct Accounts {
    path: std::path::PathBuf,
    active: HashMap<String, bool>,
    tokens: HashMap<String, String>, // SHA-256 of the token -> email
}

impl Accounts {
    pub fn open(dir: &Path) -> std::io::Result<Accounts> {
        let path = dir.join("events.jsonl");
        let mut a = Accounts { path: path.clone(), active: HashMap::new(), tokens: HashMap::new() };
        if let Ok(text) = std::fs::read_to_string(&path) {
            // A bad line (a write cut short by a crash) is skipped, the rest still counts.
            for ev in text.lines().filter_map(|l| serde_json::from_str::<Ev>(l).ok()) {
                a.apply(ev);
            }
        }
        Ok(a)
    }

    fn apply(&mut self, ev: Ev) {
        match ev {
            Ev::Sub { email, active, .. } => {
                self.active.insert(email, active);
            }
            Ev::Token { hash, email, .. } => {
                self.tokens.insert(hash, email);
            }
            Ev::Revoke { hash, .. } => {
                self.tokens.remove(&hash);
            }
        }
    }

    fn append(&mut self, ev: Ev) -> std::io::Result<()> {
        let mut line = serde_json::to_string(&ev).unwrap_or_default();
        line.push('\n');
        // ponytail: no fsync per line; a crash can lose the last event, billing webhooks are retried by the provider.
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        f.write_all(line.as_bytes())?;
        self.apply(ev);
        Ok(())
    }

    pub fn set_active(&mut self, email: &str, active: bool, ts: u64) -> std::io::Result<()> {
        self.append(Ev::Sub { email: normalize_email(email), active, ts })
    }

    pub fn is_active(&self, email: &str) -> bool {
        self.active.get(&normalize_email(email)).copied().unwrap_or(false)
    }

    /// Makes a new token for `email`. The plain token is returned once and never stored.
    pub fn add_token(&mut self, email: &str, ts: u64) -> std::io::Result<String> {
        let token = format!("ipl_{}", random_hex(32));
        self.append(Ev::Token { hash: sha256_hex(&token), email: normalize_email(email), ts })?;
        Ok(token)
    }

    pub fn email_of(&self, token: &str) -> Option<&str> {
        self.tokens.get(&sha256_hex(token)).map(String::as_str)
    }

    pub fn revoke(&mut self, token: &str, ts: u64) -> std::io::Result<()> {
        self.append(Ev::Revoke { hash: sha256_hex(token), ts })
    }
}
