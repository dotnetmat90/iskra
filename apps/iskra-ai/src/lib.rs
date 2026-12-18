//! Iskra's one AI client: the config (~/.config/iskra/ai.toml, no secrets), the keys, the
//! providers and the two wire formats. No UI and no async runtime. See docs/AI.md.
mod i18n;
pub mod agents;
mod anthropic;
mod http;
pub mod keys;
pub mod local;
mod openai;
pub mod plus;
pub mod probe;
pub mod providers;
pub mod tools;

use i18n::{tr, trf};
use providers::{is_loopback, preset};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

/// What a stream tells its caller. `Failed` is for callers that forward an `Err` as an event.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Text(String),
    ToolCall { id: String, name: String, input: Value },
    Done(Stop),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    End,
    ToolUse,
    MaxTokens,
    Refused,
}

/// The reply of `ask`: the text, and the parsed JSON when JSON was asked for (else null).
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub text: String,
    pub json: Value,
}

const QUICK_SYSTEM: &str = "You work inside the apps of Iskra, an operating system. Answer with the result \
only: no greeting, no preamble, no notes about what you changed. Keep the language of the text \
you are given unless asked to translate.";

/// The conversation so far (Anthropic's message shape: thinking blocks and tool calls included, only
/// ever appended to), one request, streamed. Returns the answer's content blocks: append them as
/// `{"role": "assistant", "content": blocks}`, then the tool results as a user message, and call
/// again. `on` returns false to stop reading. A block with `bad_input` is a tool call whose JSON
/// was cut off: answer it with an error result, and remove the flag before it is sent back.
pub fn stream(job: Job, system: &str, history: &[Value], tools: &[Value], on: &mut dyn FnMut(Event) -> bool) -> Result<Vec<Value>, String> {
    Config::load()?.stream(job, system, history, tools, on)
}

/// One question, one answer, for the chips in the apps. `text` is the selection or document,
/// `images` are PNG/JPEG/WebP/GIF files. Err("no_key") when AI is not set up.
pub fn ask(job: Job, prompt: &str, text: Option<&str>, images: &[PathBuf], json: bool) -> Result<Answer, String> {
    Config::load()?.ask(job, prompt, text, images, json)
}

/// What a request is for: the Hub's assistant, or a one-shot answer for an app's chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Chat,
    Quick,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Use {
    /// "provider:model"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick: Option<String>,
    /// false: only local providers may be used.
    #[serde(default = "yes")]
    pub cloud: bool,
    /// true: only European providers and local models (enforced in the provider layer).
    #[serde(default)]
    pub eu_only: bool,
}

fn yes() -> bool {
    true
}

impl Default for Use {
    fn default() -> Self {
        Use { chat: None, quick: None, cloud: true, eu_only: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    /// "anthropic" | "openai"
    pub kind: String,
    pub url: String,
    /// No key; only a loopback URL may say so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// false when a probe showed the model cannot call tools.
    #[serde(default = "yes")]
    pub tools: bool,
    /// Only for id "plus": what its /v1/info said (hosted in the EU, EU upstreams only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eu: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentCfg {
    pub id: String,
    #[serde(default)]
    pub mcp: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default, rename = "use")]
    pub use_: Use,
    #[serde(default, rename = "provider")]
    pub providers: Vec<Provider>,
    #[serde(default, rename = "agent")]
    pub agents: Vec<AgentCfg>,
}

impl Provider {
    /// A provider from its preset (the user never types a URL).
    pub fn from_preset(id: &str) -> Option<Provider> {
        let p = preset(id)?;
        Some(Provider { id: p.id.into(), kind: p.kind.into(), url: p.url.into(), local: !p.key_needed, tools: true, eu: None })
    }

    pub fn is_local(&self) -> bool {
        is_loopback(&self.url)
    }

    /// May this provider be used with "European AI only" on? Local models (marked local, and a
    /// loopback address), and a European provider from the presets (Mistral AI) at its own host.
    /// Custom providers never are. AI Plus is, only if its /v1/info said `eu: true` (T9.5).
    pub fn eu_ok(&self) -> bool {
        if self.local && is_loopback(&self.url) {
            return true;
        }
        if self.id == "plus" {
            return self.eu == Some(true);
        }
        // A European preset: its own host, or loopback (a tunnel or a test stub: the data stays here).
        preset(&self.id).is_some_and(|i| i.eu && (providers::host(&self.url) == providers::host(i.url) || is_loopback(&self.url)))
    }

    /// Local ones need none; so does a custom one, optionally (its key is sent if there is one).
    pub fn needs_key(&self) -> bool {
        !self.local && preset(&self.id).map_or(self.id == "plus", |p| p.key_needed)
    }
}

impl Config {
    pub fn path() -> std::path::PathBuf {
        keys::config_dir().join("ai.toml")
    }

    /// No ai.toml means AI is off: an empty config. Old files are migrated first, once.
    pub fn load() -> Result<Config, String> {
        migrate();
        let path = Self::path();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let cfg: Config = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), String> {
        for p in &self.providers {
            if !keys::valid_id(&p.id) {
                return Err(trf("bad provider id {}", &[&format!("{:?}", p.id)]));
            }
            if !matches!(p.kind.as_str(), "anthropic" | "openai") {
                return Err(trf("{}: unknown kind {}", &[&p.id, &format!("{:?}", p.kind)]));
            }
            if p.id == plus::ID && !(p.url.starts_with("https://") || is_loopback(&p.url)) {
                return Err(trf("{}: the sign-in token only goes to an https address", &[&p.id]));
            }
            if p.local && !is_loopback(&p.url) {
                return Err(trf("{}: marked local, but {} is not a loopback address", &[&p.id, &providers::host(&p.url)]));
            }
        }
        Ok(())
    }

    /// ai.toml holds no secrets, but it shows which services the user has: 0600.
    pub fn save(&self) -> Result<(), String> {
        self.validate()?;
        let path = Self::path();
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        keys::write_private(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn stream(&self, job: Job, system: &str, history: &[Value], tools: &[Value], on: &mut dyn FnMut(Event) -> bool) -> Result<Vec<Value>, String> {
        let (p, model) = self.pick(job)?;
        let tools = if p.tools { tools } else { &[] };
        match p.kind.as_str() {
            "anthropic" => anthropic::run(self, &p, &model, job, system, history, tools, on),
            _ => openai::run(self, &p, &model, system, history, tools, on),
        }
    }

    pub fn ask(&self, job: Job, prompt: &str, text: Option<&str>, images: &[PathBuf], want_json: bool) -> Result<Answer, String> {
        use base64::Engine;
        if prompt.trim().is_empty() {
            return Err("missing prompt".into());
        }
        let mut content = Vec::new();
        for path in images {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            let media = match ext.as_str() {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                _ => return Err(trf("{}: only PNG, JPEG, WebP and GIF images", &[&path.display().to_string()])),
            };
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            content.push(json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}}));
        }
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            content.push(json!({"type": "text", "text": format!("<text>\n{text}\n</text>")}));
        }
        let mut question = prompt.to_string();
        if want_json {
            question.push_str("\n\nReply with JSON only: no prose, no code fences.");
        }
        content.push(json!({"type": "text", "text": question}));
        let (mut out, mut stop) = (String::new(), Stop::End);
        self.stream(job, QUICK_SYSTEM, &[json!({"role": "user", "content": content})], &[], &mut |e| {
            match e {
                Event::Text(t) => out += &t,
                Event::Done(s) => stop = s,
                _ => {}
            }
            true
        })?;
        match stop {
            Stop::Refused => return Err(tr("The model declined this request.").into()),
            Stop::MaxTokens => return Err(tr("The answer reached its length limit.").into()),
            _ => {}
        }
        let parsed = if want_json { parse_json(&out) } else { Value::Null };
        Ok(Answer { text: out, json: parsed })
    }

    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.id == id)
    }

    /// The provider and model for a job. Err("no_key") (the string the apps match on) when AI is
    /// not set up: no choice made, or a provider that needs a key has none.
    pub fn pick(&self, job: Job) -> Result<(Provider, String), String> {
        let choice = match job {
            Job::Chat => self.use_.chat.as_ref().or(self.use_.quick.as_ref()),
            Job::Quick => self.use_.quick.as_ref().or(self.use_.chat.as_ref()),
        };
        let (id, model) = choice.and_then(|c| c.split_once(':')).ok_or("no_key")?;
        let p = self.provider(id).ok_or("no_key")?;
        if p.needs_key() && !keys::has(&p.id) {
            return Err("no_key".into());
        }
        Ok((p.clone(), model.to_string()))
    }
}

/// The JSON in an answer, with or without code fences around it.
pub fn parse_json(text: &str) -> Value {
    let t = text.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let t = t.strip_suffix("```").unwrap_or(t);
    serde_json::from_str(t.trim()).unwrap_or(Value::Null)
}

/// Once: `ai-key` (Settings' old Anthropic key) and `ai.env` (the shell command's old file) move
/// into ai.toml and keys/. Best effort: a failure leaves the old file where it is.
pub fn migrate() {
    let dir = keys::config_dir();
    let mut cfg = std::fs::read_to_string(dir.join("ai.toml")).ok().and_then(|t| toml::from_str::<Config>(&t).ok());
    let had = cfg.is_some();
    let mut cfg_new = cfg.take().unwrap_or_default();
    let (mut changed, mut imported) = (false, false);

    let old_key = dir.join("ai-key");
    if !had {
        if let Some(key) = std::fs::read_to_string(&old_key).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
            if keys::set("anthropic", &key).is_ok() {
                cfg_new.providers.push(Provider::from_preset("anthropic").unwrap());
                cfg_new.use_.chat = Some("anthropic:claude-opus-5-5".into());
                cfg_new.use_.quick = Some("anthropic:claude-haiku-5-5".into());
                changed = true;
                let _ = std::fs::remove_file(&old_key);
            }
        }
    }

    let env_file = dir.join("ai.env");
    if let Ok(text) = std::fs::read_to_string(&env_file) {
        if import_env(&text, &mut cfg_new) {
            changed = true;
            imported = true;
        }
    }
    if changed && cfg_new.save().is_ok() && imported {
        let _ = std::fs::rename(&env_file, dir.join("ai.env.migrated"));
    }
}

/// Reads the shell command's KEY=value lines into `cfg`; true if it added a provider.
fn import_env(text: &str, cfg: &mut Config) -> bool {
    let mut env = std::collections::HashMap::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("export ").trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            env.insert(k.trim().to_string(), v.trim().trim_matches(['"', '\'']).to_string());
        }
    }
    let get = |k: &str| env.get(k).filter(|v| !v.is_empty()).cloned();
    let provider = get("AI_PROVIDER").unwrap_or_else(|| if get("ANTHROPIC_API_KEY").is_some() { "anthropic".into() } else { "lmstudio".into() });
    let model = get("AI_MODEL");
    let key_var = match provider.as_str() {
        "anthropic" => "ANTHROPIC_API_KEY",
        "openai" => "OPENAI_API_KEY",
        "gemini" => "GEMINI_API_KEY",
        "openrouter" => "OPENROUTER_API_KEY",
        "groq" => "GROQ_API_KEY",
        _ => "AI_KEY",
    };
    let mut p = match provider.as_str() {
        "custom" => {
            let Some(url) = get("AI_URL") else { return false };
            let url = url.trim_end_matches('/').trim_end_matches("/chat/completions").to_string();
            Provider { id: "custom".into(), kind: "openai".into(), url, local: false, tools: true, eu: None }
        }
        id => match Provider::from_preset(id) {
            Some(p) => p,
            None => return false,
        },
    };
    if let Some(host) = get("AI_HOST").filter(|_| matches!(provider.as_str(), "lmstudio" | "ollama")) {
        // The old default 10.0.2.2 is the QEMU host: not loopback, so it is cloud, not local.
        p.url = format!("http://{host}:{}/v1", if provider == "ollama" { 11434 } else { 1234 });
        p.local = is_loopback(&p.url);
    }
    if cfg.provider(&p.id).is_some() {
        return false;
    }
    if let Some(key) = get(key_var).or_else(|| get("AI_KEY")).filter(|_| p.needs_key()) {
        if keys::set(&p.id, &key).is_err() {
            return false;
        }
    }
    let model = model.unwrap_or_else(|| match provider.as_str() {
        "anthropic" => "claude-opus-5-5".into(),
        _ => "local-model".into(),
    });
    let choice = format!("{}:{model}", p.id);
    cfg.providers.push(p);
    cfg.use_.chat.get_or_insert_with(|| choice.clone());
    cfg.use_.quick.get_or_insert(choice);
    true
}

#[cfg(test)]
mod testutil {
    use std::sync::{Mutex, MutexGuard};

    /// $HOME is process-wide: unit tests that change it take turns.
    static HOME_LOCK: Mutex<()> = Mutex::new(());

    pub fn home_lock() -> MutexGuard<'static, ()> {
        HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::home_lock;
    use std::os::unix::fs::PermissionsExt;

    pub struct TempHome(pub std::path::PathBuf, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl TempHome {
        pub fn new(name: &str) -> TempHome {
            let guard = home_lock();
            let dir = std::env::temp_dir().join(format!("iskra-ai-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join(".config/iskra")).unwrap();
            std::env::set_var("HOME", &dir);
            TempHome(dir, guard)
        }
    }
    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mode(p: &std::path::Path) -> u32 {
        p.metadata().unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn config_round_trips() {
        let h = TempHome::new("rt");
        let mut cfg = Config::default();
        cfg.use_.chat = Some("anthropic:claude-opus-5-5".into());
        cfg.use_.eu_only = true;
        cfg.providers.push(Provider::from_preset("anthropic").unwrap());
        cfg.providers.push(Provider::from_preset("ollama").unwrap());
        cfg.agents.push(AgentCfg { id: "claude-code".into(), mcp: true });
        cfg.save().unwrap();
        assert_eq!(mode(&Config::path()), 0o600);
        assert_eq!(Config::load().unwrap(), cfg);
        // No AI configured at all is not an error: AI is off.
        std::fs::remove_file(Config::path()).unwrap();
        assert_eq!(Config::load().unwrap(), Config::default());
        assert_eq!(Config::default().pick(Job::Quick).unwrap_err(), "no_key");
        drop(h);
    }

    #[test]
    fn key_files_are_private_and_ids_are_checked() {
        let h = TempHome::new("keys");
        keys::set("anthropic", "sk-test-not-a-key\n").unwrap();
        let d = h.0.join(".config/iskra/keys");
        assert_eq!(mode(&d), 0o700);
        assert_eq!(mode(&d.join("anthropic")), 0o600);
        assert_eq!(keys::get("anthropic").unwrap(), "sk-test-not-a-key");
        // An old, looser file is replaced with a private one.
        std::fs::set_permissions(d.join("anthropic"), std::fs::Permissions::from_mode(0o644)).unwrap();
        keys::set("anthropic", "sk-test-other").unwrap();
        assert_eq!(mode(&d.join("anthropic")), 0o600);
        assert!(keys::set("../evil", "x").is_err());
        assert!(keys::get("a/b").is_none());
        keys::remove("anthropic");
        assert!(!keys::has("anthropic"));
    }

    #[test]
    fn migrates_ai_key() {
        let h = TempHome::new("aikey");
        let old = h.0.join(".config/iskra/ai-key");
        std::fs::write(&old, "sk-test-not-a-key\n").unwrap();
        let cfg = Config::load().unwrap();
        assert!(!old.exists());
        assert_eq!(keys::get("anthropic").unwrap(), "sk-test-not-a-key");
        assert_eq!(cfg.pick(Job::Chat).unwrap().0.id, "anthropic");
        // ai.toml holds no key.
        assert!(!std::fs::read_to_string(Config::path()).unwrap().contains("sk-"));
    }

    #[test]
    fn migrates_ai_env() {
        let h = TempHome::new("aienv");
        let env = h.0.join(".config/iskra/ai.env");
        std::fs::write(&env, "# old\nAI_PROVIDER=openai\nOPENAI_API_KEY=\"sk-test-not-a-key\"\nAI_MODEL=gpt-test\n").unwrap();
        let cfg = Config::load().unwrap();
        assert!(!env.exists() && env.with_extension("env.migrated").exists());
        assert_eq!(keys::get("openai").unwrap(), "sk-test-not-a-key");
        let (p, model) = cfg.pick(Job::Quick).unwrap();
        assert_eq!((p.id.as_str(), model.as_str()), ("openai", "gpt-test"));
        assert!(!std::fs::read_to_string(Config::path()).unwrap().contains("sk-"));
        // A LAN host for LM Studio (the shell command's default) is cloud, not local.
        std::fs::write(&env, "AI_PROVIDER=lmstudio\nAI_HOST=10.0.2.2\n").unwrap();
        let mut cfg = Config::default();
        assert!(import_env(&std::fs::read_to_string(&env).unwrap(), &mut cfg));
        assert!(!cfg.providers[0].local);
    }

    #[test]
    fn json_with_and_without_fences() {
        assert_eq!(parse_json("```json\n{\"a\": 1}\n```")["a"], 1);
        assert_eq!(parse_json(" [1, 2] ")[1], 2);
        assert!(parse_json("not json").is_null());
    }

    #[test]
    fn local_must_be_loopback() {
        let _h = TempHome::new("local");
        let mut cfg = Config::default();
        let mut p = Provider::from_preset("ollama").unwrap();
        cfg.providers.push(p.clone());
        assert!(cfg.save().is_ok());
        for url in ["http://192.168.1.5:11434/v1", "https://api.example.com/v1", "http://127.0.0.1@evil.example/v1", "http://localhost.evil.example/v1"] {
            p.url = url.into();
            cfg.providers = vec![p.clone()];
            assert!(cfg.save().is_err(), "{url}");
        }
        std::fs::write(Config::path(), "[[provider]]\nid=\"x\"\nkind=\"openai\"\nurl=\"http://10.0.0.1/v1\"\nlocal=true\n").unwrap();
        assert!(Config::load().is_err());
        for url in ["http://127.0.0.1:1/v1", "http://[::1]:1/v1", "http://localhost:1/v1"] {
            assert!(is_loopback(url), "{url}");
        }
    }
}
