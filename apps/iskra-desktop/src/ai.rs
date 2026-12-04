//! The AI panel's client: Claude's Messages API over HTTPS, streamed. (There is no official Rust
//! SDK, so this is plain HTTP.) The key is the user's own, in ~/.config/iskra/ai-key (mode 0600).
//! Where iskra-agent runs (Iskra Linux), Claude also gets its tools: everything the user can do on
//! the desktop (windows, apps, links, screenshots, clipboard, keys, pointer), run through its socket.
//!
//! The conversation is kept as the API's own messages, thinking blocks and tool calls included, and
//! only ever appended to: Opus 5.5 rejects replayed thinking whose earlier history was edited.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, OnceLock};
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
const SYSTEM_DESKTOP: &str = "You are the assistant built into the desktop of Iskra Linux (Arch Linux \
    ARM, the cosmic-comp compositor, Iskra's own shell). You answer in a narrow chat panel that shows \
    plain text, so do not use Markdown. Answer briefly and concretely. With your tools you can see and \
    use the desktop as the user does: windows, apps, links and files, screenshots, the clipboard, \
    typing, keys, the pointer, volume, dictation. Take a screenshot before acting on what is on the \
    screen; pointer coordinates are in its pixels. Keys and typing go to the focused window, and while \
    the user writes to you that is this panel: activate the window you mean first (window_action). \
    Ask the user before you close windows that may hold unsaved work, delete anything, send a \
    message, buy something, or end the session.";

/// The conversation as sent to the API. The panel makes a new one for a new chat.
pub type History = Arc<Mutex<Vec<Value>>>;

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
pub fn ask(key: String, history: History, question: String) -> impl iced::futures::Stream<Item = Event> {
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
            let last = converse(&key, &history, question, &mut send).unwrap_or_else(Event::Failed);
            send(last);
        });
    })
}

/// The desktop tools, from iskra-agent; none where it is missing (Redox). Read once, so that the
/// tools stay the same for the whole conversation.
fn tools() -> &'static [Value] {
    static TOOLS: OnceLock<Vec<Value>> = OnceLock::new();
    TOOLS.get_or_init(|| {
        let out = std::process::Command::new("iskra-agent").args(["tools", "--json"]).output();
        let mut list: Vec<Value> = out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default();
        for tool in &mut list {
            tool["eager_input_streaming"] = json!(true);
        }
        list
    })
}

/// One question: requests until Claude stops calling tools. The history keeps the turn only if it
/// ended well; otherwise the panel takes the question back, and so does the history.
fn converse(key: &str, history: &History, question: String, send: &mut impl FnMut(Event) -> bool) -> Result<Event, String> {
    let mut messages = history.lock().unwrap().clone();
    messages.push(json!({"role": "user", "content": question}));
    loop {
        let (mut content, stop) = request(key, &messages, send)?;
        if stop == "refusal" {
            return Ok(Event::Declined);
        }
        let calls: Vec<Value> = content.iter().filter(|b| b["type"] == "tool_use").cloned().collect();
        for block in &mut content {
            if let Some(o) = block.as_object_mut() {
                o.remove("bad_input"); // ours, not the API's
            }
        }
        messages.push(json!({"role": "assistant", "content": content}));
        if stop == "tool_use" && !calls.is_empty() {
            let mut results = Vec::new();
            for call in &calls {
                let name = call["name"].as_str().unwrap_or_default();
                if !send(Event::Text(format!("\n› {name}\n"))) {
                    return Ok(Event::Done(None));
                }
                results.push(run_tool(call));
            }
            messages.push(json!({"role": "user", "content": results}));
            continue;
        }
        // A tool call cut off by the length limit has no result: keep that turn out of the history.
        if calls.is_empty() {
            *history.lock().unwrap() = messages;
        }
        return Ok(match stop.as_str() {
            "max_tokens" => Event::Done(Some("The answer reached its length limit.".into())),
            "model_context_window_exceeded" => Event::Done(Some("This chat is too long. Start a new one.".into())),
            _ => Event::Done(None),
        });
    }
}

/// Runs one tool call through the iskra-agent daemon; screenshots come back as images.
fn run_tool(call: &Value) -> Value {
    let id = call["id"].clone();
    let name = call["name"].as_str().unwrap_or_default();
    let mut input = call["input"].clone();
    if call.get("bad_input").is_some() || !input.is_object() {
        return json!({"type": "tool_result", "tool_use_id": id, "is_error": true,
                      "content": "The input was not valid JSON; send the call again."});
    }
    if name == "screenshot" {
        input["inline"] = json!(true);
    }
    match agent(name, input) {
        Ok(mut v) if name == "screenshot" => {
            let data = v["png_base64"].take();
            if let Some(o) = v.as_object_mut() {
                o.remove("png_base64");
            }
            json!({"type": "tool_result", "tool_use_id": id, "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}},
                {"type": "text", "text": v.to_string()},
            ]})
        }
        Ok(v) => json!({"type": "tool_result", "tool_use_id": id, "content": v.to_string()}),
        Err(e) => json!({"type": "tool_result", "tool_use_id": id, "is_error": true, "content": e}),
    }
}

fn agent(tool: &str, params: Value) -> Result<Value, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let socket = std::path::Path::new(&dir).join("iskra-agent.sock");
    let mut conn = UnixStream::connect(socket).map_err(|e| format!("iskra-agent daemon: {e}"))?;
    conn.write_all(format!("{}\n", json!({"tool": tool, "params": params})).as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line).map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| format!("iskra-agent: {e}"))?;
    match reply.get("error") {
        Some(e) => Err(e.as_str().unwrap_or("error").to_string()),
        None => Ok(reply["ok"].clone()),
    }
}

fn request(key: &str, messages: &[Value], send: &mut impl FnMut(Event) -> bool) -> Result<(Vec<Value>, String), String> {
    let tools = tools();
    let mut body = json!({
        "model": MODEL,
        "max_tokens": 64000,
        "stream": true,
        "output_config": {"effort": "medium"},
        // If the model declines a request, the API tries another one that fits.
        "fallbacks": "default",
        "system": if tools.is_empty() { SYSTEM } else { SYSTEM_DESKTOP },
        "messages": messages,
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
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

/// Reads the server-sent events until the answer ends: the text goes to the panel as it comes;
/// returns the answer's content blocks (thinking with its signature, text, tool calls) as the API
/// wants them back, and why it stopped.
fn read_events(input: impl BufRead, send: &mut impl FnMut(Event) -> bool) -> Result<(Vec<Value>, String), String> {
    let (mut pending, mut sent) = (String::new(), Instant::now());
    let mut blocks: Vec<Value> = Vec::new();
    let mut json_input: Vec<String> = Vec::new();
    let mut stop = None;
    let mut done = false;
    for line in input.lines() {
        let line = line.map_err(|err| format!("The connection was lost: {err}"))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else { continue };
        let i = event["index"].as_u64().unwrap_or(0) as usize;
        match event["type"].as_str() {
            Some("content_block_start") => {
                blocks.resize(i + 1, Value::Null);
                json_input.resize(i + 1, String::new());
                blocks[i] = event["content_block"].clone();
                // A new answer after a tool call starts on a line of its own.
                if blocks[i]["type"] == "text" && blocks.iter().take(i).any(|b| b["type"] == "text" || b["type"] == "tool_use") {
                    pending += "\n";
                }
            }
            Some("content_block_delta") if i < blocks.len() => {
                let delta = &event["delta"];
                let add = |block: &mut Value, field: &str, more: &Value| {
                    let text = block[field].as_str().unwrap_or_default().to_string() + more.as_str().unwrap_or_default();
                    block[field] = json!(text);
                };
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        add(&mut blocks[i], "text", &delta["text"]);
                        pending += delta["text"].as_str().unwrap_or_default();
                    }
                    Some("thinking_delta") => add(&mut blocks[i], "thinking", &delta["thinking"]),
                    Some("signature_delta") => blocks[i]["signature"] = delta["signature"].clone(),
                    Some("input_json_delta") => json_input[i] += delta["partial_json"].as_str().unwrap_or_default(),
                    _ => {}
                }
            }
            Some("content_block_stop") if i < blocks.len() && blocks[i]["type"] == "tool_use" => {
                let raw = std::mem::take(&mut json_input[i]);
                match serde_json::from_str::<Value>(if raw.trim().is_empty() { "{}" } else { &raw }) {
                    Ok(v) if v.is_object() => blocks[i]["input"] = v,
                    // Sent back as an object all the same; the call gets an error result.
                    _ => {
                        blocks[i]["input"] = json!({});
                        blocks[i]["bad_input"] = json!(true);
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
            Some("message_stop") => {
                done = true;
                break;
            }
            _ => {}
        }
        if !pending.is_empty() && sent.elapsed() > Duration::from_millis(120) {
            sent = Instant::now();
            if !send(Event::Text(std::mem::take(&mut pending))) {
                return Ok((blocks, "end_turn".into()));
            }
        }
    }
    let Some(stop) = stop.filter(|_| done) else {
        return Err("The connection closed before the answer was finished.".into());
    };
    if stop != "refusal" && !pending.is_empty() {
        send(Event::Text(pending));
    }
    Ok((blocks, stop))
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

    fn run(events: &[&str]) -> (String, Result<(Vec<Value>, String), String>) {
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

    const STOP: &str = r#"{"type":"message_stop"}"#;

    #[test]
    fn keeps_thinking_for_the_api_but_shows_only_text() {
        let think = r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#;
        let thinking = r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#;
        let sig = r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"S"}}"#;
        let text = r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#;
        let end = r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#;
        let (shown, end) = run(&[think, thinking, sig, text, HELLO, end, STOP]);
        assert_eq!(shown, "Hello");
        let (blocks, stop) = end.unwrap();
        assert_eq!(stop, "end_turn");
        assert_eq!(blocks[0], json!({"type": "thinking", "thinking": "hm", "signature": "S"}));
        assert_eq!(blocks[1], json!({"type": "text", "text": "Hello"}));
    }

    #[test]
    fn assembles_tool_calls() {
        let start = r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t1","name":"open","input":{}}}"#;
        let a = r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"target\": \"https://"}}"#;
        let b = r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"a.b\"}"}}"#;
        let stop = r#"{"type":"content_block_stop","index":0}"#;
        let end = r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#;
        let (blocks, reason) = run(&[start, a, b, stop, end, STOP]).1.unwrap();
        assert_eq!(reason, "tool_use");
        assert_eq!(blocks[0]["input"], json!({"target": "https://a.b"}));
        // Cut-off JSON: an empty object for the API, and an error result for the call.
        let (blocks, _) = run(&[start, a, stop, end, STOP]).1.unwrap();
        assert_eq!(blocks[0]["input"], json!({}));
        assert_eq!(run_tool(&blocks[0])["is_error"], json!(true));
    }

    #[test]
    fn declined_lost_and_failed_answers() {
        let text = r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#;
        let refusal = r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#;
        let (shown, end) = run(&[text, HELLO, refusal, STOP]);
        assert_eq!(end.unwrap().1, "refusal");
        assert_eq!(shown, ""); // what was declined is not shown
        assert!(run(&[text, HELLO]).1.is_err());
        let error = r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert!(run(&[text, HELLO, error]).1.unwrap_err().contains("Overloaded"));
    }
}
