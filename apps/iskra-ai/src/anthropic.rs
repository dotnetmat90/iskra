//! Anthropic's Messages API: the request, and the server-sent events as `Event`s. The answer's
//! blocks (thinking with its signature, text, tool calls) are returned as the API wants them back:
//! Opus rejects a history whose thinking was edited.
use crate::i18n::{tr, trf};
use crate::{http, Config, Event, Job, Provider, Stop};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};

pub(crate) fn run(cfg: &Config, p: &Provider, model: &str, job: Job, system: &str, history: &[Value], tools: &[Value], on: &mut dyn FnMut(Event) -> bool) -> Result<Vec<Value>, String> {
    let mut body = json!({
        "model": model,
        "max_tokens": if job == Job::Chat { 64000 } else { 16000 },
        "stream": true,
        "output_config": {"effort": if job == Job::Chat { "medium" } else { "low" }},
        // If the model declines a request, the API tries another one that fits.
        "fallbacks": "default",
        "system": system,
        "messages": history,
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools.iter().cloned().map(|mut t| { t["eager_input_streaming"] = json!(true); t }).collect::<Vec<_>>());
    }
    let extra = [("anthropic-version", "2026-10-21"), ("anthropic-beta", "server-side-fallback-2026-07-01")];
    let mut resp = http::request(cfg, p, "/messages", Some(&body), &extra)?;
    read_stream(BufReader::new(resp.reader()), on)
}

fn stop_of(reason: &str) -> Stop {
    match reason {
        "tool_use" => Stop::ToolUse,
        "max_tokens" | "model_context_window_exceeded" => Stop::MaxTokens,
        "refusal" => Stop::Refused,
        _ => Stop::End,
    }
}

pub(crate) fn read_stream(input: impl BufRead, on: &mut dyn FnMut(Event) -> bool) -> Result<Vec<Value>, String> {
    let mut blocks: Vec<Value> = Vec::new();
    let mut json_input: Vec<String> = Vec::new();
    let (mut stop, mut done) = (None, false);
    for line in input.lines() {
        let line = line.map_err(|e| trf("The connection was lost: {}", &[&e.to_string()]))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else { continue };
        let i = event["index"].as_u64().unwrap_or(0) as usize;
        match event["type"].as_str() {
            Some("content_block_start") => {
                blocks.resize(i + 1, Value::Null);
                json_input.resize(i + 1, String::new());
                blocks[i] = event["content_block"].clone();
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
                        if !on(Event::Text(delta["text"].as_str().unwrap_or_default().to_string())) {
                            return Ok(blocks);
                        }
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
                    Ok(v) if v.is_object() => {
                        blocks[i]["input"] = v.clone();
                        let call = Event::ToolCall { id: blocks[i]["id"].as_str().unwrap_or_default().into(), name: blocks[i]["name"].as_str().unwrap_or_default().into(), input: v };
                        if !on(call) {
                            return Ok(blocks);
                        }
                    }
                    // Sent back as an object all the same; the call gets an error result.
                    _ => {
                        blocks[i]["input"] = json!({});
                        blocks[i]["bad_input"] = json!(true);
                    }
                }
            }
            Some("message_delta") => {
                if let Some(r) = event["delta"]["stop_reason"].as_str() {
                    stop = Some(stop_of(r));
                }
            }
            // Errors can also come after a good start (an overloaded server, say).
            Some("error") => return Err(trf("The provider stopped with an error: {}", &[event["error"]["message"].as_str().unwrap_or(tr("unknown error"))])),
            Some("message_stop") => {
                done = true;
                break;
            }
            _ => {}
        }
    }
    let Some(stop) = stop.filter(|_| done) else {
        return Err(tr("The connection closed before the answer was finished.").into());
    };
    on(Event::Done(stop));
    Ok(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(fixture: &str) -> (Vec<Event>, Result<Vec<Value>, String>) {
        let mut events = Vec::new();
        let r = read_stream(fixture.as_bytes(), &mut |e| {
            events.push(e);
            true
        });
        (events, r)
    }

    #[test]
    fn text_keeps_thinking_for_the_api_but_shows_only_text() {
        let (events, blocks) = run(include_str!("../tests/fixtures/anthropic-text.sse"));
        let text: String = events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.as_str()) } else { None }).collect();
        assert_eq!(text, "Hello, world");
        assert!(matches!(events.last(), Some(Event::Done(Stop::End))));
        let blocks = blocks.unwrap();
        assert_eq!(blocks[0], json!({"type": "thinking", "thinking": "hm", "signature": "SIG"}));
        assert_eq!(blocks[1], json!({"type": "text", "text": "Hello, world"}));
    }

    #[test]
    fn tool_call_with_arguments_split_across_chunks() {
        let (events, blocks) = run(include_str!("../tests/fixtures/anthropic-tool.sse"));
        let call = events.iter().find_map(|e| if let Event::ToolCall { id, name, input } = e { Some((id.clone(), name.clone(), input.clone())) } else { None }).unwrap();
        assert_eq!(call, ("toolu_test1".into(), "open".into(), json!({"target": "https://example.org"})));
        assert!(matches!(events.last(), Some(Event::Done(Stop::ToolUse))));
        assert_eq!(blocks.unwrap()[1]["input"], json!({"target": "https://example.org"}));
    }

    #[test]
    fn refusal_max_tokens_and_broken_streams() {
        assert!(matches!(run(include_str!("../tests/fixtures/anthropic-refusal.sse")).0.last(), Some(Event::Done(Stop::Refused))));
        assert!(matches!(run(include_str!("../tests/fixtures/anthropic-maxtokens.sse")).0.last(), Some(Event::Done(Stop::MaxTokens))));
        // Closed before message_stop, and an error event after a good start.
        let cut = include_str!("../tests/fixtures/anthropic-maxtokens.sse").replace("event: message_stop\ndata: {\"type\":\"message_stop\"}\n", "");
        assert!(run(&cut).1.is_err());
        let err = "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n";
        assert!(run(err).1.unwrap_err().contains("Overloaded"));
        // Cut-off tool JSON: an empty object for the API, flagged for the caller.
        let t = include_str!("../tests/fixtures/anthropic-tool.sse").replace("mple.org\\\"}\"", "mple");
        assert_eq!(run(&t).1.unwrap()[1]["bad_input"], json!(true));
    }
}
