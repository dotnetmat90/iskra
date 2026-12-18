//! Coding agents (docs/AI.md "Agents"): find them, connect Iskra's desktop tools to them
//! (iskra-agent's MCP server), disconnect, and start them in a terminal.
//!
//! Iskra does not ship these agents. Registering adds ONE entry named `iskra`: through the agent's
//! own `mcp add` where it has one, otherwise by parsing the agent's config file and writing it
//! back with only that entry changed, after a `.bak` copy. A key is never written into an agent's
//! config: "Use my Iskra key" passes it in the environment, and only when Iskra starts the agent.
use crate::i18n::{tr, trf};
use crate::{keys, providers, Config};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MCP_COMMAND: &str = "iskra-agent mcp";

/// How an agent takes the iskra entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reg {
    /// The agent's own CLI: `<bin> <add...>` / `<bin> <remove...>`; `<bin> <check...>` exits 0 when registered.
    Cli { add: &'static [&'static str], remove: &'static [&'static str], check: &'static [&'static str] },
    /// A JSON file; the entry goes under `key` (a top-level object), as `shape` says.
    Json { file: &'static str, key: &'static str, shape: Shape },
    /// A TOML file with `[table.iskra]`.
    Toml { file: &'static str, table: &'static str },
    /// A YAML file with `key:` then `  iskra:` (edited line by line: no YAML crate).
    Yaml { file: &'static str, key: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// {"command": "iskra-agent", "args": ["mcp"]}
    Command,
    /// {"type": "local", "command": ["iskra-agent", "mcp"], "enabled": true}
    Opencode,
}

#[derive(Debug, Clone, Copy)]
pub struct AgentInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub bin: &'static str,
    pub reg: Reg,
    /// The provider whose key "Use my Iskra key" passes; "" means the user's chosen assistant provider.
    pub key_provider: &'static str,
}

pub const AGENTS: &[AgentInfo] = &[
    AgentInfo {
        id: "claude-code",
        name: "Claude Code",
        bin: "claude",
        reg: Reg::Cli { add: &["mcp", "add", "--scope", "user", "iskra", "--", "iskra-agent", "mcp"], remove: &["mcp", "remove", "--scope", "user", "iskra"], check: &["mcp", "get", "iskra"] },
        key_provider: "anthropic",
    },
    AgentInfo { id: "codex", name: "OpenAI Codex CLI", bin: "codex", reg: Reg::Toml { file: ".codex/config.toml", table: "mcp_servers" }, key_provider: "openai" },
    AgentInfo { id: "gemini", name: "Gemini CLI", bin: "gemini", reg: Reg::Json { file: ".gemini/settings.json", key: "mcpServers", shape: Shape::Command }, key_provider: "gemini" },
    AgentInfo { id: "opencode", name: "opencode", bin: "opencode", reg: Reg::Json { file: ".config/opencode/opencode.json", key: "mcp", shape: Shape::Opencode }, key_provider: "" },
    AgentInfo { id: "goose", name: "goose", bin: "goose", reg: Reg::Yaml { file: ".config/goose/config.yaml", key: "extensions" }, key_provider: "" },
];

pub fn info(id: &str) -> Option<&'static AgentInfo> {
    AGENTS.iter().find(|a| a.id == id)
}

/// The agent's program on $PATH, if it is installed.
pub fn find(a: &AgentInfo) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(a.bin)).find(|p| p.is_file())
}

fn file_of(rel: &str) -> PathBuf {
    keys::home().join(rel)
}

pub fn is_connected(a: &AgentInfo) -> bool {
    match a.reg {
        Reg::Cli { check, .. } => Command::new(a.bin).args(check).stdin(std::process::Stdio::null()).output().is_ok_and(|o| o.status.success()),
        Reg::Json { file, key, .. } => read_json(&file_of(file)).is_ok_and(|v| v[key].get("iskra").is_some()),
        Reg::Toml { file, table } => std::fs::read_to_string(file_of(file)).ok().and_then(|t| t.parse::<toml_edit::DocumentMut>().ok()).is_some_and(|d| d.get(table).and_then(|t| t.get("iskra")).is_some()),
        Reg::Yaml { file, key } => std::fs::read_to_string(file_of(file)).is_ok_and(|t| yaml_has(&t, key)),
    }
}

pub fn connect(a: &AgentInfo) -> Result<(), String> {
    match a.reg {
        Reg::Cli { add, .. } => run_cli(a.bin, add),
        _ => edit_file(a, true, &file_of(file_name(a))),
    }
}

pub fn disconnect(a: &AgentInfo) -> Result<(), String> {
    match a.reg {
        Reg::Cli { remove, .. } => run_cli(a.bin, remove),
        _ => edit_file(a, false, &file_of(file_name(a))),
    }
}

fn file_name(a: &AgentInfo) -> &'static str {
    match a.reg {
        Reg::Json { file, .. } | Reg::Toml { file, .. } | Reg::Yaml { file, .. } => file,
        Reg::Cli { .. } => "",
    }
}

fn run_cli(bin: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(bin).args(args).stdin(std::process::Stdio::null()).output().map_err(|e| format!("{bin}: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("{bin}: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("failed"))) }
}

/// Adds or removes the iskra entry in `path` (a config file of this agent), after a `.bak` copy.
/// Everything else in the file is kept: a JSON file keeps its key order, a TOML file its comments.
pub fn edit_file(a: &AgentInfo, add: bool, path: &Path) -> Result<(), String> {
    let old = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if old.is_none() && !add {
        return Ok(());
    }
    let text = old.clone().unwrap_or_default();
    let new = match a.reg {
        Reg::Json { key, shape, .. } => edit_json(&text, key, shape, add)?,
        Reg::Toml { table, .. } => edit_toml(&text, table, add)?,
        Reg::Yaml { key, .. } => edit_yaml(&text, key, add),
        Reg::Cli { .. } => return Err(tr("this agent is connected with its own command").into()),
    };
    if old.as_deref() == Some(new.as_str()) {
        return Ok(());
    }
    if old.is_some() {
        let bak = PathBuf::from(format!("{}.bak", path.display()));
        std::fs::copy(path, &bak).map_err(|e| format!("{}: {e}", bak.display()))?;
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, new).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_json(path: &Path) -> Result<Value, String> {
    let t = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&t).map_err(|e| format!("{}: {e}", path.display()))
}

fn edit_json(text: &str, key: &str, shape: Shape, add: bool) -> Result<String, String> {
    let mut v: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|e| trf("The config is not valid JSON ({}); it was left as it is.", &[&e.to_string()]))? };
    let root = v.as_object_mut().ok_or(tr("The config is not a JSON object; it was left as it is."))?;
    if add {
        let entry = match shape {
            Shape::Command => json!({"command": "iskra-agent", "args": ["mcp"]}),
            Shape::Opencode => json!({"type": "local", "command": ["iskra-agent", "mcp"], "enabled": true}),
        };
        let group = root.entry(key).or_insert_with(|| json!({}));
        group.as_object_mut().ok_or_else(|| trf("\"{}\" is not an object; the config was left as it is.", &[key]))?.insert("iskra".into(), entry);
    } else if let Some(g) = root.get_mut(key).and_then(Value::as_object_mut) {
        g.shift_remove("iskra");
    }
    Ok(serde_json::to_string_pretty(&v).map_err(|e| e.to_string())? + "\n")
}

fn edit_toml(text: &str, table: &str, add: bool) -> Result<String, String> {
    use toml_edit::{value, Array, DocumentMut, Item, Table};
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| trf("The config is not valid TOML ({}); it was left as it is.", &[&e.to_string()]))?;
    if add {
        let mut entry = Table::new();
        entry["command"] = value("iskra-agent");
        let mut args = Array::new();
        args.push("mcp");
        entry["args"] = value(args);
        let group = doc.entry(table).or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        });
        group.as_table_mut().ok_or_else(|| trf("\"{}\" is not a table; the config was left as it is.", &[table]))?.insert("iskra", Item::Table(entry));
    } else if let Some(g) = doc.get_mut(table).and_then(Item::as_table_mut) {
        g.remove("iskra");
    }
    Ok(doc.to_string())
}

// ponytail: YAML by lines, no YAML crate (a pure-Rust YAML parser is a big dependency for one entry).
// It assumes goose's own layout: a top-level `key:` whose children are indented. Anything else
// (flow style `extensions: {}`) is left alone and reported as an error by the caller's check.

/// The line range of the `key:` block's children, and their indent.
fn yaml_block(lines: &[&str], key: &str) -> Option<(usize, usize, usize)> {
    let start = lines.iter().position(|l| l.trim_end() == format!("{key}:"))?;
    let end = lines[start + 1..].iter().position(|l| !l.trim().is_empty() && !l.starts_with(' ') && !l.starts_with('\t')).map_or(lines.len(), |n| start + 1 + n);
    let indent = lines[start + 1..end].iter().find(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).map_or(2, |l| l.len() - l.trim_start().len());
    Some((start, end, indent))
}

/// The range of the `iskra:` entry inside a block.
fn yaml_entry(lines: &[&str], (start, end, indent): (usize, usize, usize)) -> Option<(usize, usize)> {
    let pad = " ".repeat(indent);
    let first = (start + 1..end).find(|&i| lines[i].trim_end() == format!("{pad}iskra:"))?;
    let last = (first + 1..end).find(|&i| !lines[i].trim().is_empty() && lines[i].len() - lines[i].trim_start().len() <= indent).unwrap_or(end);
    // Blank lines after the entry belong to what follows.
    let mut last = last;
    while last > first + 1 && lines[last - 1].trim().is_empty() {
        last -= 1;
    }
    Some((first, last))
}

fn yaml_has(text: &str, key: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    yaml_block(&lines, key).and_then(|b| yaml_entry(&lines, b)).is_some()
}

fn edit_yaml(text: &str, key: &str, add: bool) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let block = yaml_block(&lines, key);
    let indent = block.map_or(2, |b| b.2);
    let entry = ["iskra:", "name: iskra", "type: stdio", "cmd: iskra-agent", "args: [mcp]", "enabled: true", "timeout: 300"];
    let new: Vec<String> = entry.iter().enumerate().map(|(i, l)| format!("{}{l}", " ".repeat(if i == 0 { indent } else { indent + 2 }))).collect();
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    match (block, add) {
        (Some(b), _) if yaml_entry(&lines, b).is_some() => {
            let (first, last) = yaml_entry(&lines, b).unwrap();
            let range = first..last;
            if add {
                out.splice(range, new);
            } else {
                out.drain(range);
                // An `extensions:` left with no entries at all is removed too.
                let rest: Vec<&str> = out.iter().map(String::as_str).collect();
                if let Some((start, end, _)) = yaml_block(&rest, key) {
                    if rest[start + 1..end].iter().all(|l| l.trim().is_empty()) {
                        out.drain(start..end);
                    }
                }
            }
        }
        (Some((start, ..)), true) => {
            out.splice(start + 1..start + 1, new);
        }
        (None, true) => {
            out.push(format!("{key}:"));
            out.extend(new);
        }
        _ => {}
    }
    let mut s = out.join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// The environment "Use my Iskra key" gives the agent: its provider's variable and the saved key.
/// Empty when there is no such key, or when European AI only is on and the provider is not European.
pub fn key_env(a: &AgentInfo, cfg: &Config) -> Vec<(String, String)> {
    let id = if a.key_provider.is_empty() { cfg.use_.chat.as_deref().and_then(|c| c.split_once(':')).map_or("", |(id, _)| id) } else { a.key_provider };
    let (Some(info), Some(key)) = (providers::preset(id), keys::get(id)) else { return vec![] };
    if info.key_env.is_empty() || (cfg.use_.eu_only && !info.eu) {
        return vec![];
    }
    vec![(info.key_env.to_string(), key)]
}

/// Opens a terminal in `dir` running the agent. With `use_key`, the key is passed in the
/// terminal's environment (never on a command line or in a file). If cosmic-term is already
/// running and takes the new window itself, the key does not arrive and the agent uses its own login.
pub fn run(a: &AgentInfo, dir: &Path, use_key: bool, cfg: &Config) -> Result<(), String> {
    let mut cmd = Command::new("cosmic-term");
    cmd.args(["sh", "-c", "cd \"$1\" && exec \"$2\"", "sh"]).arg(dir).arg(a.bin).current_dir(dir);
    if use_key {
        for (k, v) in key_env(a, cfg) {
            cmd.env(k, v);
        }
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("cosmic-term: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str) -> &'static AgentInfo {
        info(id).unwrap()
    }

    fn tmp(name: &str, content: Option<&str>) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("iskra-agents-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config");
        if let Some(c) = content {
            std::fs::write(&p, c).unwrap();
        }
        p
    }

    #[test]
    fn json_keeps_other_entries_and_their_order() {
        let sample = "{\n  \"theme\": \"dark\",\n  \"mcpServers\": {\n    \"zeta\": {\"command\": \"z\"},\n    \"alpha\": {\"command\": \"a\", \"args\": [\"x\"]}\n  },\n  \"last\": 1\n}\n";
        for id in ["gemini", "opencode"] {
            let a = agent(id);
            let key = if let Reg::Json { key, .. } = a.reg { key } else { unreachable!() };
            let sample = sample.replace("mcpServers", key);
            let p = tmp(id, Some(&sample));
            edit_file(a, true, &p).unwrap();
            let v = read_json(&p).unwrap();
            assert!(v[key]["iskra"].is_object(), "{id}");
            assert_eq!(v[key]["zeta"], json!({"command": "z"}));
            assert_eq!(v[key]["alpha"]["args"][0], "x");
            assert_eq!(v["theme"], "dark");
            let order: Vec<&String> = v.as_object().unwrap().keys().collect();
            assert_eq!(order, ["theme", key, "last"]);
            assert!(PathBuf::from(format!("{}.bak", p.display())).exists());
            edit_file(a, false, &p).unwrap();
            let v = read_json(&p).unwrap();
            assert!(v[key].get("iskra").is_none());
            assert_eq!(v[key]["zeta"], json!({"command": "z"}));
            assert_eq!(v["last"], 1);
        }
        // A config that is not JSON is left alone.
        let p = tmp("badjson", Some("{ not json"));
        assert!(edit_file(agent("gemini"), true, &p).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ not json");
    }

    #[test]
    fn toml_keeps_comments_and_other_servers() {
        let sample = "# my codex\nmodel = \"x\"\n\n[mcp_servers.other]\ncommand = \"npx\"  # keep me\nargs = [\"-y\", \"thing\"]\n\n[tui]\nnotify = true\n";
        let p = tmp("toml", Some(sample));
        let a = agent("codex");
        edit_file(a, true, &p).unwrap();
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(t.contains("# my codex") && t.contains("# keep me") && t.contains("[mcp_servers.other]") && t.contains("[tui]"));
        let d: toml_edit::DocumentMut = t.parse().unwrap();
        assert_eq!(d["mcp_servers"]["iskra"]["command"].as_str(), Some("iskra-agent"));
        assert_eq!(d["mcp_servers"]["iskra"]["args"][0].as_str(), Some("mcp"));
        edit_file(a, false, &p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap().replace("\n\n\n", "\n\n").trim(), sample.trim());
        // No file yet: connecting makes it.
        let p = tmp("toml-new", None);
        edit_file(a, true, &p).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("[mcp_servers.iskra]"));
    }

    #[test]
    fn yaml_keeps_other_extensions() {
        let sample = "GOOSE_PROVIDER: openai\nextensions:\n  developer:\n    name: developer\n    enabled: true\n  other:\n    cmd: x\n\nGOOSE_MODE: auto\n";
        let a = agent("goose");
        let p = tmp("yaml", Some(sample));
        edit_file(a, true, &p).unwrap();
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(yaml_has(&t, "extensions"));
        assert!(t.contains("  developer:\n    name: developer\n    enabled: true\n") && t.contains("  other:\n    cmd: x\n") && t.contains("GOOSE_MODE: auto"));
        assert!(t.contains("  iskra:\n    name: iskra\n    type: stdio\n    cmd: iskra-agent\n    args: [mcp]"));
        // Twice is the same as once.
        edit_file(a, true, &p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), t);
        edit_file(a, false, &p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), sample);
        // No extensions block yet.
        let p = tmp("yaml2", Some("GOOSE_MODE: auto\n"));
        edit_file(a, true, &p).unwrap();
        assert!(yaml_has(&std::fs::read_to_string(&p).unwrap(), "extensions"));
        edit_file(a, false, &p).unwrap();
        assert!(!yaml_has(&std::fs::read_to_string(&p).unwrap(), "extensions"));
    }

    #[test]
    fn claude_code_uses_its_own_command() {
        let Reg::Cli { add, remove, .. } = agent("claude-code").reg else { panic!() };
        assert_eq!(add.join(" "), "mcp add --scope user iskra -- iskra-agent mcp");
        assert_eq!(remove.join(" "), "mcp remove --scope user iskra");
        assert!(edit_file(agent("claude-code"), true, &tmp("cli", None)).is_err());
    }

    #[test]
    fn no_key_is_written_into_any_agent_config() {
        const FAKE: &str = "sk-test-not-a-key";
        let home = std::env::temp_dir().join(format!("iskra-agents-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let _guard = crate::testutil::home_lock();
        std::env::set_var("HOME", &home);
        keys::set("anthropic", FAKE).unwrap();
        keys::set("openai", FAKE).unwrap();
        for a in AGENTS.iter().filter(|a| !matches!(a.reg, Reg::Cli { .. })) {
            connect(a).unwrap();
            assert!(is_connected(a), "{}", a.id);
            disconnect(a).unwrap();
            assert!(!is_connected(a), "{}", a.id);
            connect(a).unwrap();
        }
        // Every file under HOME except the key files themselves.
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out) } else { out.push(p) }
            }
        }
        let mut files = Vec::new();
        walk(&home, &mut files);
        assert!(files.len() >= 4);
        for f in files.iter().filter(|f| !f.starts_with(home.join(".config/iskra/keys"))) {
            assert!(!std::fs::read_to_string(f).unwrap_or_default().contains(FAKE), "{}", f.display());
        }
        // The key goes only into the environment, and only for the agent's own provider.
        let cfg = Config::default();
        assert_eq!(key_env(agent("claude-code"), &cfg), vec![("ANTHROPIC_API_KEY".to_string(), FAKE.to_string())]);
        assert_eq!(key_env(agent("gemini"), &cfg), vec![]);
        let _ = std::fs::remove_dir_all(&home);
    }
}
