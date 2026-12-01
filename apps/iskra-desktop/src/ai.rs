//! The AI panel's client: Claude's Messages API over HTTPS, streamed. (There is no official Rust
//! SDK, so this is plain HTTP.) The key is the user's own, in ~/.config/iskra/ai-key (mode 0600).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::config;

const URL: &str = "https://api.anthropic.com/v1/messages";
pub const MODEL: &str = "claude-opus-5-5";
const SYSTEM: &str = "You are the assistant built into the desktop of Iskra, an operating system \
    based on Redox OS (a Rust microkernel, not Linux; its shell is ion). You answer in a narrow \
    chat panel that shows plain text, so do not use Markdown. Answer briefly and concretely. You \
    cannot see the screen or files, or run anything: you only have what the user writes. If you \
    are not sure that something works on Iskra or Redox, say so.";

#[derive(Debug, Clone)]
pub struct Turn {
    pub user: bool,
    pub text: String,
}

#[derive(Debug, Clone)]
pub enum Event {
    Text(String),
    /// Finished, with a note for the user if the answer is not complete.
    Done(Option<String>),
    /// The model declined: what it wrote so far must not be used.
    Declined,
    Failed(String),
}

pub fn key() -> Option<String> {
    let key = std::fs::read_to_string(config::path("ai-key")).ok()?.trim().to_string();
    (!key.is_empty()).then_some(key)
}

pub fn save_key(key: &str) -> std::io::Result<()> {
    let file = config::path("ai-key");
    std::fs::create_dir_all(file.parent().unwrap())?;
    // Made anew, so that an old file's mode does not stay.
    let _ = std::fs::remove_file(&file);
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?;
    out.write_all(key.trim().as_bytes())
}

pub fn forget_key() {
    let _ = std::fs::remove_file(config::path("ai-key"));
}

/// Asks with the whole conversation, on its own thread. The text comes a few times a second, as
/// each event redraws the shell.
pub fn ask(key: String, turns: Vec<Turn>) -> impl iced::futures::Stream<Item = Event> {
    iced::stream::channel(16, |mut out| async move {
        std::thread::spawn(move || {
            // False: nobody listens any more (the panel was cleared), so stop reading.
            let mut send = |event: Event| {
                let mut event = event;
                while let Err(err) = out.try_send(event) {
                    if err.is_disconnected() {
                        return false;
                    }
                    event = err.into_inner(); // full
                    std::thread::sleep(Duration::from_millis(20));
                }
                true
            };
            let last = request(&key, &turns, &mut send).unwrap_or_else(Event::Failed);
            send(last);
        });
    })
}

fn request(key: &str, turns: &[Turn], send: &mut impl FnMut(Event) -> bool) -> Result<Event, String> {
    let messages: Vec<Value> =
        turns.iter().map(|t| json!({"role": if t.user { "user" } else { "assistant" }, "content": t.text})).collect();
    let body = json!({
        "model": MODEL,
        "max_tokens": 64000,
        "stream": true,
        "output_config": {"effort": "medium"},
        // If the model declines a request, the API tries another one that fits.
        "fallbacks": "default",
        "system": SYSTEM,
        "messages": messages,
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut response = agent
        .post(URL)
        .header("content-type", "application/json")
        .header("x-api-key", key)
        .header("anthropic-version", "2026-10-21")
        .header("anthropic-beta", "server-side-fallback-2026-07-01")
        .send(body.to_string())
        .map_err(|err| format!("Could not reach Claude: {err}"))?;
    let status = response.status().as_u16();
    if status != 200 {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        return Err(explain(status, &body));
    }
    read_events(BufReader::new(response.body_mut().as_reader()), send)
}

/// Reads the server-sent events until the answer ends.
fn read_events(input: impl BufRead, send: &mut impl FnMut(Event) -> bool) -> Result<Event, String> {
    let (mut pending, mut sent) = (String::new(), Instant::now());
    let mut stop = None;
    for line in input.lines() {
        let line = line.map_err(|err| format!("The connection was lost: {err}"))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else { continue };
        match event["type"].as_str() {
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                pending += event["delta"]["text"].as_str().unwrap_or_default();
                if sent.elapsed() > Duration::from_millis(120) {
                    sent = Instant::now();
                    if !send(Event::Text(std::mem::take(&mut pending))) {
                        return Ok(Event::Done(None));
                    }
                }
            }
            Some("message_delta") => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    stop = Some(reason.to_string());
                }
            }
            // Errors can also come after a good start (an overloaded server, say).
            Some("error") => {
                let message = event["error"]["message"].as_str().unwrap_or("unknown error");
                return Err(format!("Claude stopped with an error: {message}"));
            }
            Some("message_stop") => break,
            _ => {}
        }
    }
    if stop.as_deref() == Some("refusal") {
        return Ok(Event::Declined);
    }
    if !pending.is_empty() {
        send(Event::Text(pending));
    }
    match stop.as_deref() {
        Some("max_tokens") => Ok(Event::Done(Some("The answer reached its length limit.".into()))),
        Some("model_context_window_exceeded") => {
            Ok(Event::Done(Some("This chat is too long. Start a new one.".into())))
        }
        Some(_) => Ok(Event::Done(None)),
        None => Err("The connection closed before the answer was finished.".into()),
    }
}

fn explain(status: u16, body: &str) -> String {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let detail = body["error"]["message"].as_str().unwrap_or("no details");
    match status {
        401 => "Claude did not accept the API key. Use “Change key” to enter another one.".into(),
        402 => format!("There is a billing problem with your Anthropic account: {detail}"),
        403 => format!("This API key may not do this: {detail}"),
        429 => format!("Too many requests, or your spending limit is reached: {detail}"),
        500..=599 => "Claude is busy or has a problem. Try again in a moment.".into(),
        _ => format!("Claude answered with error {status}: {detail}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(events: &[&str]) -> (String, Result<Event, String>) {
        let text: String = events.iter().map(|e| format!("event: x\ndata: {e}\n\n")).collect();
        let mut out = String::new();
        let end = read_events(text.as_bytes(), &mut |e| {
            if let Event::Text(t) = e {
                out += &t;
            }
            true
        });
        (out, end)
    }

    const HELLO: &str = r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hello"}}"#;

    #[test]
    fn reads_an_answer_without_its_thinking() {
        let thinking = r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#;
        let end = r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#;
        let (text, end) = run(&[thinking, HELLO, end, r#"{"type":"message_stop"}"#]);
        assert_eq!(text, "Hello");
        assert!(matches!(end, Ok(Event::Done(None))));
    }

    #[test]
    fn declined_lost_and_failed_answers() {
        let refusal = r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#;
        assert!(matches!(run(&[HELLO, refusal]).1, Ok(Event::Declined)));
        assert!(run(&[HELLO]).1.is_err());
        let error = r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert!(run(&[HELLO, error]).1.unwrap_err().contains("Overloaded"));
    }
}
