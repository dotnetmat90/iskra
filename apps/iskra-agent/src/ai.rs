//! `ai_ask`: one question to the user's chosen AI for Iskra's apps (Writer, Photos, PDF, the Hub's
//! chips). The apps never hold a key or know a provider: they ask here over the socket, and
//! iskra-ai makes the call (Settings › AI chooses the provider and model).
use iskra_ai::Job;
use serde_json::{json, Map, Value};
use std::path::PathBuf;

/// params: prompt (required), text (the document or selection), images (file paths), json (reply
/// with JSON only). Returns {"text": ..., "json": parsed or null}. Errors: "no_key" when AI is not
/// set up; otherwise a sentence for the app to show.
pub fn ask(p: &Map<String, Value>) -> Result<Value, String> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let prompt = p.get("prompt").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or("missing prompt")?;
    let images: Vec<PathBuf> = p
        .get("images")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|path| path.strip_prefix("~/").map_or_else(|| path.into(), |rest| home.join(rest)))
        .collect();
    let text = p.get("text").and_then(Value::as_str);
    let want_json = p.get("json").and_then(Value::as_bool) == Some(true);
    let a = iskra_ai::ask(Job::Quick, prompt, text, &images, want_json)?;
    Ok(json!({"text": a.text, "json": a.json}))
}
