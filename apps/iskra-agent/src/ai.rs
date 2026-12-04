//! `ai_ask`: one question to Claude for Iskra's apps (Writer, Photos, PDF, the Hub's chips).
//! The apps never hold the key: they ask here over the socket, and this makes the HTTPS call with
//! the user's key from ~/.config/iskra/ai-key (the one Settings › AI saves). One plain request,
//! no tools, no streaming: the chips want one short answer.
use base64::Engine;
use serde_json::{json, Map, Value};
use std::time::Duration;

const URL: &str = "https://api.anthropic.com/v1/messages";
const MODEL: &str = "claude-opus-5-5";
const SYSTEM: &str = "You work inside the apps of Iskra, an operating system. Answer with the result \
only: no greeting, no preamble, no notes about what you changed. Keep the language of the text \
you are given unless asked to translate.";

/// params: prompt (required), text (the document or selection), images (file paths), json (reply
/// with JSON only). Returns {"text": ..., "json": parsed or null}. Errors: "no_key" when the user
/// has not added a key; otherwise a sentence for the app to show.
pub fn ask(p: &Map<String, Value>) -> Result<Value, String> {
    let home = std::env::var_os("HOME").unwrap_or_default();
    let key = std::fs::read_to_string(std::path::Path::new(&home).join(".config/iskra/ai-key")).unwrap_or_default();
    let key = key.trim();
    if key.is_empty() {
        return Err("no_key".into());
    }
    let prompt = p.get("prompt").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or("missing prompt")?;
    let want_json = p.get("json").and_then(Value::as_bool) == Some(true);

    let mut content = Vec::new();
    for path in p.get("images").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        let path = match path.strip_prefix("~/") {
            Some(rest) => std::path::Path::new(&home).join(rest),
            None => path.into(),
        };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        let media = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            _ => return Err(format!("{}: only PNG, JPEG, WebP and GIF images", path.display())),
        };
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        content.push(json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}}));
    }
    if let Some(text) = p.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
        content.push(json!({"type": "text", "text": format!("<text>\n{text}\n</text>")}));
    }
    let mut ask = prompt.to_string();
    if want_json {
        ask.push_str("\n\nReply with JSON only: no prose, no code fences.");
    }
    content.push(json!({"type": "text", "text": ask}));

    let body = json!({
        "model": MODEL,
        "max_tokens": 16000,
        "output_config": {"effort": "low"},
        // If the model declines, the API tries another model that fits the request.
        "fallbacks": "default",
        "system": SYSTEM,
        "messages": [{"role": "user", "content": content}],
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(170)))
        .build()
        .into();
    let mut response = agent
        .post(URL)
        .header("content-type", "application/json")
        .header("x-api-key", key)
        .header("anthropic-version", "2026-10-21")
        .header("anthropic-beta", "server-side-fallback-2026-07-01")
        .send(body.to_string())
        .map_err(|e| format!("Could not reach Claude: {e}"))?;
    let status = response.status().as_u16();
    let reply: Value = serde_json::from_str(&response.body_mut().read_to_string().map_err(|e| e.to_string())?).unwrap_or_default();
    if status != 200 {
        return Err(match status {
            401 | 403 => "The AI key was not accepted. Check it in Settings › AI.".into(),
            429 => "Too many requests just now. Try again in a minute.".into(),
            _ => format!("Claude answered {status}: {}", reply["error"]["message"].as_str().unwrap_or("unknown error")),
        });
    }
    match reply["stop_reason"].as_str() {
        Some("refusal") => return Err("Claude declined this request.".into()),
        Some("max_tokens") => return Err("The answer reached its length limit.".into()),
        _ => {}
    }
    let text: String = reply["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
    let parsed = if want_json { parse_json(&text) } else { Value::Null };
    Ok(json!({"text": text, "json": parsed}))
}

/// The JSON in an answer, with or without code fences around it.
fn parse_json(text: &str) -> Value {
    let t = text.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let t = t.strip_suffix("```").unwrap_or(t);
    serde_json::from_str(t.trim()).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    #[test]
    fn json_with_and_without_fences() {
        assert_eq!(super::parse_json("```json\n{\"a\": 1}\n```")["a"], 1);
        assert_eq!(super::parse_json(" [1, 2] ")[1], 2);
        assert!(super::parse_json("not json").is_null());
    }
}
