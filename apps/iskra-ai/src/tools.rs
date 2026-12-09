//! iskra-agent's tool list (Anthropic's shape: name, description, input_schema) to the OpenAI
//! shape and back, and the conversation history, kept in Anthropic's shape, to OpenAI messages.
use serde_json::{json, Value};

pub fn to_openai_tools(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({"type": "function", "function": {
            "name": t["name"], "description": t["description"], "parameters": t["input_schema"]}}))
        .collect()
}

pub fn from_openai_tools(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({"name": t["function"]["name"], "description": t["function"]["description"], "input_schema": t["function"]["parameters"]}))
        .collect()
}

fn image_url(source: &Value) -> Value {
    json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}",
        source["media_type"].as_str().unwrap_or("image/png"), source["data"].as_str().unwrap_or_default())}})
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// The history as Chat Completions messages. Thinking blocks are dropped (they belong to the
/// provider that wrote them); tool results become `tool` messages, and an image in a result
/// follows as a user message, because a tool message holds text only.
pub fn history_to_openai(system: &str, history: &[Value]) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": system})];
    for m in history {
        let role = m["role"].as_str().unwrap_or("user");
        let Some(blocks) = m["content"].as_array() else {
            out.push(json!({"role": role, "content": text_of(&m["content"])}));
            continue;
        };
        if role == "assistant" {
            let calls: Vec<Value> = blocks
                .iter()
                .filter(|b| b["type"] == "tool_use")
                .map(|b| json!({"id": b["id"], "type": "function", "function": {"name": b["name"], "arguments": b["input"].to_string()}}))
                .collect();
            let text = text_of(&m["content"]);
            let mut msg = json!({"role": "assistant", "content": if text.is_empty() && !calls.is_empty() { Value::Null } else { json!(text) }});
            if !calls.is_empty() {
                msg["tool_calls"] = json!(calls);
            }
            out.push(msg);
            continue;
        }
        let (mut parts, mut later_images) = (Vec::new(), Vec::new());
        for b in blocks {
            match b["type"].as_str() {
                Some("tool_result") => {
                    let note = if b["is_error"] == true { "Error: " } else { "" };
                    out.push(json!({"role": "tool", "tool_call_id": b["tool_use_id"], "content": format!("{note}{}", text_of(&b["content"]))}));
                    later_images.extend(b["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "image").map(|c| image_url(&c["source"])));
                }
                Some("text") => parts.push(json!({"type": "text", "text": b["text"]})),
                Some("image") => parts.push(image_url(&b["source"])),
                _ => {}
            }
        }
        if !later_images.is_empty() {
            later_images.insert(0, json!({"type": "text", "text": "(image from the tool result above)"}));
            out.push(json!({"role": "user", "content": later_images}));
        }
        if !parts.is_empty() {
            out.push(json!({"role": "user", "content": parts}));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_schemas_convert_both_ways() {
        let a = vec![json!({"name": "open", "description": "Open a URL", "input_schema": {"type": "object", "properties": {"target": {"type": "string"}}, "required": ["target"]}})];
        let o = to_openai_tools(&a);
        assert_eq!(o[0]["type"], "function");
        assert_eq!(o[0]["function"]["parameters"]["required"][0], "target");
        assert_eq!(from_openai_tools(&o), a);
    }

    #[test]
    fn history_becomes_chat_messages() {
        let h = vec![
            json!({"role": "user", "content": "open example"}),
            json!({"role": "assistant", "content": [
                {"type": "thinking", "thinking": "x", "signature": "S"},
                {"type": "text", "text": "ok"},
                {"type": "tool_use", "id": "t1", "name": "open", "input": {"target": "https://example.org"}}]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAA"}},
                {"type": "text", "text": "done"}]}]}),
        ];
        let m = history_to_openai("sys", &h);
        assert_eq!(m[0], json!({"role": "system", "content": "sys"}));
        assert_eq!(m[2]["content"], "ok");
        assert_eq!(m[2]["tool_calls"][0]["function"]["arguments"], "{\"target\":\"https://example.org\"}");
        assert!(!m.iter().any(|x| x.to_string().contains("thinking")));
        assert_eq!((m[3]["role"].as_str(), m[3]["content"].as_str(), m[3]["tool_call_id"].as_str()), (Some("tool"), Some("done"), Some("t1")));
        assert_eq!(m[4]["content"][1]["image_url"]["url"], "data:image/png;base64,AAA");
    }
}
