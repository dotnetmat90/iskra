//! The AI panel's client. Providers, keys and the wire formats are iskra-ai's (Settings › AI picks
//! the provider and model); this runs the conversation: the model gets the desktop tools from
//! iskra-agent (everything the user can do on the desktop: windows, apps, links, screenshots,
//! clipboard, keys, pointer), run through its socket. A model that cannot call tools gets none.
//!
//! The conversation is kept as Anthropic-shaped messages, thinking blocks and tool calls included,
//! and only ever appended to: Opus rejects replayed thinking whose earlier history was edited.
//! (iskra-ai drops the thinking for other providers.)

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use iskra_ai::{Config, Job, Stop};
use serde_json::{json, Value};

const SYSTEM: &str = "You are the assistant built into the desktop of Iskra Linux (Arch Linux, \
    the cosmic-comp compositor, Iskra's own shell). You answer in a narrow \
    chat panel that shows plain text, so do not use Markdown. Answer briefly and concretely. You \
    cannot see the screen or files, or run anything: you only have what the user writes. If you \
    are not sure that something works on Iskra, say so.";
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

/// Which provider and model the assistant uses now, for the panel's header; Err("no_key") when AI
/// is not set up (no provider chosen, or no key): the panel then points to Settings › AI.
pub fn status() -> Result<String, String> {
    let cfg = Config::load()?;
    let (p, model) = cfg.pick(Job::Chat)?;
    Ok(format!("{} · {model}", iskra_ai::providers::preset(&p.id).map_or(p.id.as_str(), |i| i.name)))
}

/// Asks with the whole conversation, on its own thread. The text comes a few times a second, as
/// each event redraws the shell.
pub fn ask(history: History, question: String) -> impl iced::futures::Stream<Item = Event> {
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
            let last = converse(&history, question, &mut send).unwrap_or_else(Event::Failed);
            send(last);
        });
    })
}

/// The desktop tools, from iskra-agent; none where it is missing. Read once, so that the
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

/// One question: requests until the model stops calling tools. The history keeps the turn only if
/// it ended well; otherwise the panel takes the question back, and so does the history.
fn converse(history: &History, question: String, send: &mut impl FnMut(Event) -> bool) -> Result<Event, String> {
    let cfg = Config::load()?;
    let (provider, _) = cfg.pick(Job::Chat)?;
    let tools: &[Value] = if provider.tools { tools() } else { &[] };
    let system = if tools.is_empty() { SYSTEM } else { SYSTEM_DESKTOP };
    let mut messages = history.lock().unwrap().clone();
    messages.push(json!({"role": "user", "content": question}));
    loop {
        let (mut pending, mut sent, mut stop, mut open) = (String::new(), Instant::now(), Stop::End, true);
        let mut content = cfg.stream(Job::Chat, system, &messages, tools, &mut |event| {
            match event {
                iskra_ai::Event::Text(t) => {
                    pending += &t;
                    if sent.elapsed() > Duration::from_millis(120) {
                        sent = Instant::now();
                        open = send(Event::Text(std::mem::take(&mut pending)));
                    }
                }
                iskra_ai::Event::Done(s) => stop = s,
                _ => {}
            }
            open
        })?;
        if !open {
            return Ok(Event::Done(None));
        }
        if stop == Stop::Refused {
            return Ok(Event::Declined);
        }
        if !pending.is_empty() && !send(Event::Text(pending)) {
            return Ok(Event::Done(None));
        }
        let calls: Vec<Value> = content.iter().filter(|b| b["type"] == "tool_use").cloned().collect();
        for block in &mut content {
            if let Some(o) = block.as_object_mut() {
                o.remove("bad_input"); // ours, not the API's
            }
        }
        messages.push(json!({"role": "assistant", "content": content}));
        if stop == Stop::ToolUse && !calls.is_empty() {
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
        return Ok(match stop {
            Stop::MaxTokens => Event::Done(Some(crate::i18n::tr("The answer reached its length limit, or this chat is too long. Start a new one if it happens again.").into())),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_off_tool_call_gets_an_error_result() {
        let call = json!({"type": "tool_use", "id": "t1", "name": "open", "input": {}, "bad_input": true});
        let r = run_tool(&call);
        assert_eq!((r["is_error"].clone(), r["tool_use_id"].clone()), (json!(true), json!("t1")));
    }
}
