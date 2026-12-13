//! AI for the Iskra apps (Photos, Player, PDF, Writer) through iskra-agent's `ai_ask` tool. The agent alone holds the
//! user's API key and makes the web calls, so the apps have no HTTP or TLS code. The other apps
//! include this file by path, like ipc.rs.
#![allow(dead_code)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::Duration;

/// Shown when there is no agent or no key.
pub const NO_KEY: &str = "Add your AI key in Settings › AI";

/// An AI answer: its text, and the parsed JSON when JSON was asked for.
#[derive(Clone, Debug)]
pub struct Answer {
    pub text: String,
    pub json: Value,
}

/// What the side panel shows for an AI action.
#[derive(Clone, Debug)]
pub enum State {
    Asking(&'static str),
    Done(&'static str, String),
    Failed(&'static str, String),
}

/// Asks through the agent (blocking: run it with ipc::blocking). `text` is context such as a
/// document's text; `images` are small JPEG/PNG files the agent sends along.
pub fn ask(prompt: &str, text: Option<&str>, images: &[PathBuf], want_json: bool) -> Result<Answer, String> {
    let rt = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()));
    let Ok(mut conn) = std::os::unix::net::UnixStream::connect(rt.join("iskra-agent.sock")) else { return Err(NO_KEY.into()) };
    // ponytail: cap at 100k chars of context; long documents are cut, not chunked.
    let text = text.map(|t| t.chars().take(100_000).collect::<String>());
    let mut p = json!({"prompt": prompt, "json": want_json});
    if let Some(t) = text {
        p["text"] = t.into();
    }
    if !images.is_empty() {
        p["images"] = json!(images);
    }
    let _ = conn.set_read_timeout(Some(Duration::from_secs(240)));
    conn.write_all(format!("{}\n", json!({"tool": "ai_ask", "params": p})).as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).map_err(|e| format!("no answer from the AI: {e}"))?;
    let reply: Value = serde_json::from_str(&line).map_err(|_| "the AI's answer could not be read".to_string())?;
    if let Some(e) = reply.get("error") {
        let e = e.as_str().unwrap_or("error");
        // The agent without ai_ask, or without a key.
        return Err(if e.contains("no_key") || e.contains("unknown tool") { NO_KEY.into() } else { e.into() });
    }
    let ok = &reply["ok"];
    let text = ok["text"].as_str().or(ok.as_str()).unwrap_or_default().trim().to_string();
    let json = match &ok["json"] {
        Value::Null if want_json => parse_json(&text),
        j => j.clone(),
    };
    Ok(Answer { text, json })
}

/// JSON from an answer that may wrap it in prose or a code fence.
pub fn parse_json(t: &str) -> Value {
    let (a, b) = (t.find('{'), t.rfind('}'));
    match (a, b) {
        (Some(a), Some(b)) if b > a => serde_json::from_str(&t[a..=b]).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// A folder for the files the agent reads (thumbnails), private to the user.
pub fn scratch(app: &str) -> PathBuf {
    let rt = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()));
    let d = rt.join(format!("iskra-{app}-ai"));
    let _ = std::fs::create_dir_all(&d);
    d
}

/// This file's own strings, not an app's i18n.rs, so they work in every app that includes it.
/// The values stay English for agents; only the panel shows them in Polish.
fn shown(s: &str) -> String {
    let polish = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.to_lowercase().starts_with("pl"));
    if !polish {
        return s.into();
    }
    match s {
        "Asking the AI…" => "Pytam AI…".into(),
        NO_KEY => "Dodaj klucz AI w Ustawienia › AI".into(),
        "the AI's answer could not be read" => "Nie udało się odczytać odpowiedzi AI".into(),
        _ => match s.strip_prefix("no answer from the AI: ") {
            Some(e) => format!("Brak odpowiedzi od AI: {e}"),
            None => s.into(),
        },
    }
}

/// The AI answer in a side panel: what was asked, then the answer (or why there is none).
pub fn view<'a, M: 'a>(s: Option<&State>) -> cosmic::Element<'a, M> {
    use super::style;
    use cosmic::iced::Length;
    use cosmic::widget::{self, text};
    let (title, body, color) = match s {
        None => return widget::Space::new().into(),
        Some(State::Asking(t)) => (*t, shown("Asking the AI…"), style::TEXT_3),
        Some(State::Done(t, a)) => (*t, a.clone(), style::TEXT_1),
        Some(State::Failed(t, e)) => (*t, shown(e), style::DANGER),
    };
    let col = widget::column::with_capacity(2)
        .spacing(8)
        .push(text(title).size(12).class(cosmic::theme::Text::Color(style::TINT_TEXT)))
        .push(text(body).size(14).class(cosmic::theme::Text::Color(color)));
    widget::container(col).padding(12).width(Length::Fill).class(style::surface(style::TINT, 14., Some(style::TINT_LINE))).into()
}

#[test]
fn finds_json() {
    assert_eq!(parse_json("Sure:\n```json\n{\"ids\": [1, 2]}\n```")["ids"][1], 2);
    assert!(parse_json("no json").is_null());
}
