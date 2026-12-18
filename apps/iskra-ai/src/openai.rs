//! OpenAI-compatible Chat Completions (OpenAI, Gemini, Mistral, OpenRouter, Groq, Ollama, LM
//! Studio, llama.cpp, mistral.rs, vLLM). The answer is returned in Anthropic's block shape, so
//! one history format serves both: see tools.rs for the way back.
use crate::i18n::{tr, trf};
use crate::{http, tools, Config, Event, Provider, Stop};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};

pub(crate) fn run(cfg: &Config, p: &Provider, model: &str, system: &str, history: &[Value], tool_list: &[Value], on: &mut dyn FnMut(Event) -> bool) -> Result<Vec<Value>, String> {
    let mut body = json!({"model": model, "stream": true, "messages": tools::history_to_openai(system, history)});
    if !tool_list.is_empty() {
        body["tools"] = json!(tools::to_openai_tools(tool_list));
    }
    let mut resp = http::request(cfg, p, "/chat/completions", Some(&body), &[])?;
    read_stream(BufReader::new(resp.reader()), on)
}

pub(crate) fn read_stream(input: impl BufRead, on: &mut dyn FnMut(Event) -> bool) -> Result<Vec<Value>, String> {
    let mut text = String::new();
    let mut calls: BTreeMap<usize, (String, String, String)> = BTreeMap::new(); // index -> id, name, arguments
    let (mut finish, mut done) = (None, false);
    for line in input.lines() {
        let line = line.map_err(|e| trf("The connection was lost: {}", &[&e.to_string()]))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let data = data.trim();
        if data == "[DONE]" {
            done = true;
            break;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else { continue };
        if let Some(e) = chunk.get("error") {
            return Err(trf("The provider stopped with an error: {}", &[e["message"].as_str().or_else(|| e.as_str()).unwrap_or(tr("unknown error"))]));
        }
        let choice = &chunk["choices"][0];
        if let Some(t) = choice["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
            text += t;
            if !on(Event::Text(t.to_string())) {
                return Ok(blocks(&text, calls));
            }
        }
        for c in choice["delta"]["tool_calls"].as_array().into_iter().flatten() {
            let slot = calls.entry(c["index"].as_u64().unwrap_or(0) as usize).or_default();
            if let Some(id) = c["id"].as_str().filter(|s| !s.is_empty()) {
                slot.0 = id.into();
            }
            if let Some(n) = c["function"]["name"].as_str() {
                slot.1 += n;
            }
            slot.2 += c["function"]["arguments"].as_str().unwrap_or_default();
        }
        if let Some(r) = choice["finish_reason"].as_str() {
            finish = Some(r.to_string());
        }
    }
    // Some local servers close the stream without [DONE]; a finish reason is enough then.
    if finish.is_none() && !done {
        return Err(tr("The connection closed before the answer was finished.").into());
    }
    let blocks = blocks(&text, calls);
    for b in blocks.iter().filter(|b| b["type"] == "tool_use" && b.get("bad_input").is_none()) {
        let call = Event::ToolCall { id: b["id"].as_str().unwrap_or_default().into(), name: b["name"].as_str().unwrap_or_default().into(), input: b["input"].clone() };
        if !on(call) {
            return Ok(blocks);
        }
    }
    let stop = match finish.as_deref() {
        Some("length") => Stop::MaxTokens,
        Some("content_filter") => Stop::Refused,
        _ if blocks.iter().any(|b| b["type"] == "tool_use") => Stop::ToolUse,
        _ => Stop::End,
    };
    on(Event::Done(stop));
    Ok(blocks)
}

fn blocks(text: &str, calls: BTreeMap<usize, (String, String, String)>) -> Vec<Value> {
    let mut out = Vec::new();
    if !text.is_empty() {
        out.push(json!({"type": "text", "text": text}));
    }
    for (n, (id, name, args)) in calls {
        // Some local servers give no call id.
        let id = if id.is_empty() { format!("call_{n}") } else { id };
        let mut block = json!({"type": "tool_use", "id": id, "name": name});
        match serde_json::from_str::<Value>(if args.trim().is_empty() { "{}" } else { &args }) {
            Ok(v) if v.is_object() => block["input"] = v,
            _ => {
                block["input"] = json!({});
                block["bad_input"] = json!(true);
            }
        }
        out.push(block);
    }
    out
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
    fn text() {
        let (events, blocks) = run(include_str!("../tests/fixtures/openai-text.sse"));
        let text: String = events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.as_str()) } else { None }).collect();
        assert_eq!(text, "Hello, world");
        assert!(matches!(events.last(), Some(Event::Done(Stop::End))));
        assert_eq!(blocks.unwrap(), vec![json!({"type": "text", "text": "Hello, world"})]);
    }

    #[test]
    fn tool_call_with_arguments_split_across_chunks() {
        let (events, blocks) = run(include_str!("../tests/fixtures/openai-tool.sse"));
        let call = events.iter().find_map(|e| if let Event::ToolCall { id, name, input } = e { Some((id.clone(), name.clone(), input.clone())) } else { None }).unwrap();
        assert_eq!(call, ("call_test1".into(), "open".into(), json!({"target": "https://example.org"})));
        assert!(matches!(events.last(), Some(Event::Done(Stop::ToolUse))));
        assert_eq!(blocks.unwrap()[1]["type"], "tool_use");
    }

    #[test]
    fn refusal_length_and_broken_streams() {
        assert!(matches!(run(include_str!("../tests/fixtures/openai-refusal.sse")).0.last(), Some(Event::Done(Stop::Refused))));
        assert!(matches!(run(include_str!("../tests/fixtures/openai-length.sse")).0.last(), Some(Event::Done(Stop::MaxTokens))));
        assert!(run("data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n").1.is_err());
        assert!(run("data: {\"error\":{\"message\":\"Overloaded\"}}\n").1.unwrap_err().contains("Overloaded"));
        // No [DONE], but a finish reason: fine (Ollama and others).
        assert!(run("data: {\"choices\":[{\"delta\":{\"content\":\"x\"},\"finish_reason\":\"stop\"}]}\n").1.is_ok());
        // A call without an id gets one.
        let (_, b) = run("data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"list_windows\",\"arguments\":\"\"}}]},\"finish_reason\":\"tool_calls\"}]}\n");
        assert_eq!(b.unwrap()[0]["id"], "call_0");
    }
}
