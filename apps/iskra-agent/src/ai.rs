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
    // From a shell, `text=42` or `text={...}` arrives parsed: take its text back.
    let string = |k: &str| p.get(k).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string));
    let prompt = string("prompt").filter(|s| !s.trim().is_empty()).ok_or("missing prompt")?;
    let images: Vec<PathBuf> = p
        .get("images")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|path| path.strip_prefix("~/").map_or_else(|| path.into(), |rest| home.join(rest)))
        .collect();
    let text = string("text");
    let want_json = p.get("json").and_then(Value::as_bool) == Some(true);
    let a = iskra_ai::ask(Job::Quick, &prompt, text.as_deref(), &images, want_json)?;
    Ok(json!({"text": a.text, "json": a.json}))
}

/// `ai_settings`: the AI switches as they are now; `eu_only=true` turns European AI only on.
/// Turning it off is refused: an AI must not lift its own data-residency limit (Settings › AI only). Nothing here holds or shows a key.
pub fn settings(p: &Map<String, Value>) -> Result<Value, String> {
    let mut cfg = iskra_ai::Config::load()?;
    if let Some(on) = p.get("eu_only").and_then(Value::as_bool) {
        if !on {
            return Err("European AI only can only be turned off by the user, in Settings › AI.".into());
        }
        cfg.use_.eu_only = true;
        cfg.save()?;
    }
    Ok(json!({
        "eu_only": cfg.use_.eu_only,
        "cloud": cfg.use_.cloud,
        "assistant": cfg.use_.chat,
        "quick": cfg.use_.quick,
        "providers": cfg.providers.iter().map(|p| json!({"id": p.id, "european": p.eu_ok(), "local": p.is_local()})).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod eu_tests {
    use super::*;

    #[test]
    fn eu_only_false_is_refused_and_ai_toml_unchanged() {
        let home = std::env::temp_dir().join(format!("iskra-agent-eu-{}", std::process::id()));
        let cfg = home.join(".config/iskra");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("ai.toml"), "[use]\neu_only = true\n").unwrap();
        std::env::set_var("HOME", &home);
        std::env::remove_var("XDG_CONFIG_HOME");
        let before = std::fs::read(cfg.join("ai.toml")).unwrap();
        let mut p = Map::new();
        p.insert("eu_only".into(), Value::Bool(false));
        assert!(settings(&p).is_err());
        assert_eq!(std::fs::read(cfg.join("ai.toml")).unwrap(), before);
    }
}
