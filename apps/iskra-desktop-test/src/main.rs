//! iskra-desktop-test: drives Iskra Linux's real desktop in a UTM VM through iskra-agent, and
//! reports what broke. See docs/DESKTOP-TESTS.md.
//!
//!   iskra-desktop-test setup [--from VM]      make the test VM's sshd and key (once)
//!   iskra-desktop-test run [options] FILE...  boot the VM, run the tests, stop the VM
//!   iskra-desktop-test sh 'command'           a shell in the running test VM, for writing tests
//!
//! The runner reaches the guest over SSH (one multiplexed connection); iskra-agent's socket is
//! forwarded to the Mac, so steps speak its JSON lines directly.

mod image;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use image::Rect;
use serde::Deserialize;
use serde_json::{json, Map, Value};

const UTMCTL: &str = "/Applications/UTM.app/Contents/MacOS/utmctl";
const DEFAULT_VM: &str = "Iskra Linux Test";
const SOURCE_VM: &str = "Iskra Linux";
const MODEL: &str = "claude-opus-5-5";

type Res<T> = Result<T, String>;

// ---------------------------------------------------------------- the VM

fn utmctl(args: &[&str]) -> Res<String> {
    let out = Command::new(UTMCTL).args(args).stdin(Stdio::null()).output().map_err(|e| format!("utmctl: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        return Err(format!("utmctl {}: {}{}", args.join(" "), text.trim(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(text)
}

fn vm_status(name: &str) -> Res<String> {
    Ok(utmctl(&["status", name])?.trim().to_string())
}

fn poll<T>(timeout: Duration, every: Duration, mut f: impl FnMut() -> Res<Option<T>>) -> Res<T> {
    let end = Instant::now() + timeout;
    loop {
        let last = match f() {
            Ok(Some(v)) => return Ok(v),
            Ok(None) => String::new(),
            Err(e) => e,
        };
        if Instant::now() >= end {
            return Err(if last.is_empty() { format!("timed out after {}", fmt_dur(timeout)) } else { format!("timed out after {}: {last}", fmt_dur(timeout)) });
        }
        std::thread::sleep(every);
    }
}

fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share/iskra-desktop-test")
}

/// The SSH key the runner logs in with; it lives outside the repository.
fn ssh_key() -> Res<PathBuf> {
    let key = data_dir().join("id_ed25519");
    if !key.exists() {
        std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
        let ok = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "iskra-desktop-test", "-f"]).arg(&key)
            .status().map_err(|e| e.to_string())?.success();
        if !ok {
            return Err("ssh-keygen failed".into());
        }
    }
    Ok(key)
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

struct Vm {
    host: String,
    key: PathBuf,
    ctl: PathBuf,
    agent_sock: PathBuf,
}

impl Vm {
    fn ssh(&self) -> Command {
        let mut c = Command::new("ssh");
        c.arg("-i").arg(&self.key).arg("-S").arg(&self.ctl)
            .args(["-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", "-o", "LogLevel=ERROR",
                   "-o", "ConnectTimeout=5", "-o", "BatchMode=yes", "-o", "ServerAliveInterval=5"]);
        c.stdin(Stdio::null());
        c
    }

    /// Finds the guest's address, opens the shared SSH connection and forwards the agent's socket.
    fn connect(name: &str, timeout: Duration) -> Res<Vm> {
        let dir = std::env::temp_dir().join(format!("iskra-dt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut vm = Vm { host: String::new(), key: ssh_key()?, ctl: dir.join("ctl"), agent_sock: dir.join("agent.sock") };
        let end = Instant::now() + timeout;
        vm.host = poll(timeout, Duration::from_secs(2), || {
            let ips = utmctl(&["ip-address", name])?;
            Ok(ips.lines().map(str::trim).find(|l| l.parse::<std::net::Ipv4Addr>().is_ok()).map(|ip| format!("iskra@{ip}")))
        }).map_err(|e| format!("{name} has no IPv4 address (is qemu-guest-agent up?): {e}"))?;
        poll(end.saturating_duration_since(Instant::now()), Duration::from_secs(2), || {
            let out = vm.ssh().args(["-f", "-N", "-M", "-o", "ControlPersist=no"]).arg(&vm.host).output().map_err(|e| e.to_string())?;
            Ok(out.status.success().then_some(()))
        }).map_err(|e| format!("ssh {}: {e} (run `iskra-desktop-test setup` once)", vm.host))?;
        let uid = vm.sh("id -u")?.1.trim().to_string();
        let fwd = format!("{}:/run/user/{uid}/iskra-agent.sock", vm.agent_sock.display());
        let ok = vm.ssh().args(["-O", "forward", "-L", &fwd]).arg(&vm.host).output().map_err(|e| e.to_string())?.status.success();
        if !ok {
            return Err("could not forward iskra-agent's socket".into());
        }
        Ok(vm)
    }

    /// Runs a command as the user `iskra`: exit code and stdout+stderr.
    fn sh(&self, cmd: &str) -> Res<(i32, String)> {
        let out = self.ssh().arg(&self.host).arg(cmd).output().map_err(|e| format!("ssh: {e}"))?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text += &String::from_utf8_lossy(&out.stderr);
        Ok((out.status.code().unwrap_or(-1), text))
    }

    /// As root (the test VM's `iskra` has an empty password).
    fn root(&self, cmd: &str) -> Res<(i32, String)> {
        self.sh(&format!("echo | sudo -S -p '' sh -c {}", sh_quote(cmd)))
    }

    fn agent(&self, tool: &str, params: Value) -> Res<Value> {
        let mut conn = UnixStream::connect(&self.agent_sock).map_err(|e| format!("iskra-agent: {e}"))?;
        conn.set_read_timeout(Some(Duration::from_secs(75))).ok();
        conn.write_all(format!("{}\n", json!({"tool": tool, "params": params})).as_bytes()).map_err(|e| e.to_string())?;
        let mut line = String::new();
        BufReader::new(conn).read_line(&mut line).map_err(|e| format!("iskra-agent: {e}"))?;
        if line.is_empty() {
            return Err("iskra-agent is not answering (session not up?)".into());
        }
        let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        match reply.get("error") {
            Some(e) => Err(format!("{tool}: {}", e.as_str().unwrap_or("error"))),
            None => Ok(reply["ok"].clone()),
        }
    }

    fn windows(&self) -> Res<Vec<Value>> {
        Ok(self.agent("list_windows", json!({}))?.as_array().cloned().unwrap_or_default())
    }

    fn screenshot(&self) -> Res<Vec<u8>> {
        let shot = self.agent("screenshot", json!({"inline": true}))?;
        base64::engine::general_purpose::STANDARD.decode(shot["png_base64"].as_str().unwrap_or_default()).map_err(|e| e.to_string())
    }

    fn close(&self) {
        let _ = self.ssh().args(["-O", "exit"]).arg(&self.host).output();
        let _ = std::fs::remove_dir_all(self.ctl.parent().unwrap());
    }
}

// ---------------------------------------------------------------- test files

#[derive(Deserialize)]
struct Suite {
    /// The logical screen size, "1280x800": regions and masks are in logical pixels and are scaled
    /// to the screenshot's size. Without it they are in screenshot pixels.
    screen: Option<String>,
    #[serde(default)]
    masks: BTreeMap<String, String>,
    test: Vec<Test>,
}

#[derive(Deserialize)]
struct Test {
    name: String,
    steps: Vec<String>,
}

/// Words of a step; "double quoted" parts (with \" \\ \n) are one word, also inside k="v".
fn words(s: &str) -> Res<Vec<String>> {
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            '\\' if quoted => match chars.next() {
                Some('n') => cur.push('\n'),
                Some(x) => cur.push(x),
                None => {}
            },
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if quoted {
        return Err(format!("unclosed quote in {s:?}"));
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// `sh`, `root`, `wait sh` and `assert sh` keep their command exactly as written (quotes and all);
/// only a last `timeout=...` word is the runner's.
fn shell_words(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    let prefix = ["wait sh ", "assert sh ", "sh ", "root "].into_iter().find(|p| line.starts_with(p))?;
    let mut cmd = line[prefix.len()..].trim().to_string();
    let mut out: Vec<String> = prefix.split_whitespace().map(String::from).collect();
    if let Some((head, last)) = cmd.rsplit_once(char::is_whitespace) {
        if last.starts_with("timeout=") {
            out.push(last.to_string());
            cmd = head.trim_end().to_string();
        }
    }
    out.insert(prefix.split_whitespace().count(), cmd);
    Some(out)
}

const OPTIONS: [&str; 6] = ["timeout", "region", "mask", "tolerance", "button", "count"];

/// Splits a step's words into plain ones and options (timeout=5s, mask=..., ...).
fn split_opts(ws: &[String]) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let (mut plain, mut opts) = (Vec::new(), BTreeMap::<String, Vec<String>>::new());
    for w in ws {
        match w.split_once('=') {
            Some((k, v)) if OPTIONS.contains(&k) => opts.entry(k.into()).or_default().push(v.into()),
            _ => plain.push(w.clone()),
        }
    }
    (plain, opts)
}

fn parse_dur(s: &str) -> Res<Duration> {
    let bad = || format!("bad duration {s:?} (500ms, 5s, 2m)");
    let num = |t: &str| t.parse::<f64>().map_err(|_| bad());
    Ok(if let Some(v) = s.strip_suffix("ms") {
        Duration::from_secs_f64(num(v)? / 1000.0)
    } else if let Some(v) = s.strip_suffix('s') {
        Duration::from_secs_f64(num(v)?)
    } else if let Some(v) = s.strip_suffix('m') {
        Duration::from_secs_f64(num(v)? * 60.0)
    } else {
        return Err(bad());
    })
}

fn fmt_dur(d: Duration) -> String {
    if d.as_secs() >= 60 { format!("{}m{:02}s", d.as_secs() / 60, d.as_secs() % 60) } else { format!("{:.1}s", d.as_secs_f64()) }
}

/// A window filter: app_id=X, app_id~=x (contains, any case), title!=X, active, minimized=true...
struct Filter(Vec<(String, &'static str, String)>);

impl Filter {
    fn parse(ws: &[String]) -> Res<Filter> {
        let mut out = Vec::new();
        for w in ws {
            let (k, op, v) = if let Some((k, v)) = w.split_once("~=") {
                (k, "~=", v)
            } else if let Some((k, v)) = w.split_once("!=") {
                (k, "!=", v)
            } else if let Some((k, v)) = w.split_once('=') {
                (k, "=", v)
            } else {
                (w.as_str(), "=", "true")
            };
            if !["id", "app_id", "title", "active", "minimized", "maximized", "fullscreen"].contains(&k) {
                return Err(format!("unknown window field {k:?}"));
            }
            out.push((k.to_string(), op, v.to_string()));
        }
        Ok(Filter(out))
    }

    fn matches(&self, w: &Value) -> bool {
        self.0.iter().all(|(k, op, v)| {
            let field = match &w[k] {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            match *op {
                "~=" => field.to_lowercase().contains(&v.to_lowercase()),
                "!=" => field != *v,
                _ => field == *v,
            }
        })
    }
}

fn describe(windows: &[Value]) -> String {
    if windows.is_empty() {
        return "no windows".into();
    }
    let list: Vec<String> = windows.iter().map(|w| {
        let mut s = format!("{} {:?}", w["app_id"].as_str().unwrap_or("?"), w["title"].as_str().unwrap_or(""));
        for f in ["active", "minimized"] {
            if w[f] == true {
                s += &format!(" {f}");
            }
        }
        s
    }).collect();
    format!("windows: {}", list.join("; "))
}

// ---------------------------------------------------------------- running

struct Run<'a> {
    vm: &'a Vm,
    suite_dir: PathBuf,
    masks: &'a BTreeMap<String, String>,
    logical_w: Option<u32>,
    out: PathBuf,
    update_golden: bool,
    ai: bool,
    notes: Vec<String>,
}

impl Run<'_> {
    fn step(&mut self, line: &str) -> Res<()> {
        let ws = match shell_words(line) {
            Some(ws) => ws,
            None => words(line)?,
        };
        let (plain, opts) = split_opts(&ws);
        let opt = |k: &str| opts.get(k).and_then(|v| v.first()).map(String::as_str);
        let timeout = opt("timeout").map(parse_dur).transpose()?.unwrap_or(Duration::from_secs(5));
        let (verb, rest) = plain.split_first().ok_or("empty step")?;
        let text = || rest.join(" ");
        let every = Duration::from_millis(200);
        let vm = self.vm;
        match verb.as_str() {
            "launch" => {
                let params = match rest.iter().find_map(|w| w.strip_prefix("command=")) {
                    Some(c) => json!({"command": c}),
                    None => json!({"name": text()}),
                };
                vm.agent("launch_app", params)?;
            }
            "press" => drop(vm.agent("press_keys", json!({"keys": text()}))?),
            "type" => drop(vm.agent("type_text", json!({"text": text()}))?),
            "clipboard_set" => drop(vm.agent("clipboard_set", json!({"text": text()}))?),
            "sleep" => std::thread::sleep(parse_dur(rest.first().ok_or("sleep how long?")?)?),
            "click" | "move" => {
                let n = |i: usize| rest.get(i).and_then(|v| v.parse::<i64>().ok()).ok_or(format!("{verb} X Y"));
                let mut p = json!({"x": n(0)?, "y": n(1)?});
                if verb == "click" {
                    p["button"] = json!(opt("button").unwrap_or("left"));
                    p["count"] = json!(opt("count").map_or(Ok(1), str::parse::<i64>).map_err(|e| e.to_string())?);
                }
                vm.agent(if verb == "click" { "pointer_click" } else { "pointer_move" }, p)?;
            }
            // window minimize app_id~=files
            "window" => {
                let (action, f) = rest.split_first().ok_or("window ACTION FILTER...")?;
                let f = Filter::parse(f)?;
                let all = vm.windows()?;
                let w = all.iter().find(|w| f.matches(w)).ok_or_else(|| format!("no window matches; {}", describe(&all)))?;
                vm.agent("window_action", json!({"id": w["id"], "action": action}))?;
            }
            "sh" | "root" => {
                let (code, out) = if verb == "sh" { vm.sh(&text())? } else { vm.root(&text())? };
                if code != 0 {
                    return Err(format!("exit {code}: {}", out.trim()));
                }
                if !out.trim().is_empty() {
                    self.notes.push(out.trim().to_string());
                }
            }
            // agent volume set=40
            "agent" => {
                let (tool, kv) = rest.split_first().ok_or("agent TOOL k=v...")?;
                let mut p = Map::new();
                for item in kv {
                    let (k, v) = item.split_once('=').unwrap_or((item, "true"));
                    let v = serde_json::from_str::<Value>(v).ok().filter(|v| !v.is_string()).unwrap_or_else(|| json!(v));
                    p.insert(k.into(), v);
                }
                vm.agent(tool, Value::Object(p))?;
            }
            "wait" | "assert" => {
                let (what, args) = rest.split_first().ok_or(format!("{verb} what?"))?;
                let wait = verb == "wait";
                let timeout = if wait { timeout } else { Duration::ZERO };
                let check: Box<dyn FnMut() -> Res<Option<()>>> = match what.as_str() {
                    "window" | "no" => {
                        let none = what == "no";
                        let f = Filter::parse(if none { args.get(1..).unwrap_or_default() } else { args })?;
                        Box::new(move || {
                            let all = vm.windows()?;
                            let found = all.iter().any(|w| f.matches(w));
                            if found != none { Ok(Some(())) } else { Err(describe(&all)) }
                        })
                    }
                    "sh" => {
                        let cmd = args.join(" ");
                        Box::new(move || {
                            let (code, out) = vm.sh(&cmd)?;
                            if code == 0 { Ok(Some(())) } else { Err(format!("exit {code}: {}", out.trim())) }
                        })
                    }
                    "agent" => Box::new(move || vm.agent("desktop_state", json!({})).map(|_| Some(()))),
                    // assert clipboard == "text" / ~= "part"
                    "clipboard" => {
                        let (op, want) = args.split_first().ok_or("clipboard == TEXT")?;
                        let (op, want) = (op.clone(), want.join(" "));
                        Box::new(move || {
                            let got = vm.agent("clipboard_get", json!({}))?["text"].as_str().unwrap_or_default().to_string();
                            let ok = if op == "~=" { got.contains(&want) } else { got == want };
                            if ok { Ok(Some(())) } else { Err(format!("clipboard is {got:?}, wanted {op} {want:?}")) }
                        })
                    }
                    w => return Err(format!("{verb} {w}: unknown (window, no window, sh, agent, clipboard)")),
                };
                poll(timeout, every, { let mut c = check; move || c() })?;
            }
            "screenshot" => self.screenshot(rest, &opts)?,
            "ai" => self.ai(&text())?,
            v => return Err(format!("unknown step {v:?}")),
        }
        Ok(())
    }

    /// screenshot NAME [region=x,y,w,h] [mask=x,y,w,h|name ...] [tolerance=0.5%]
    fn screenshot(&mut self, rest: &[String], opts: &BTreeMap<String, Vec<String>>) -> Res<()> {
        let name = rest.first().ok_or("screenshot NAME")?;
        let mut img = image::decode(&self.vm.screenshot()?)?;
        let f = self.logical_w.map_or(1.0, |w| img.w as f64 / w as f64);
        if let Some(r) = opts.get("region").and_then(|v| v.first()) {
            img = image::crop(&img, Rect::parse(r)?.scaled(f))?;
        }
        let masks: Vec<Rect> = opts.get("mask").into_iter().flatten()
            .map(|m| Rect::parse(self.masks.get(m).map_or(m.as_str(), String::as_str)).map(|r| r.scaled(f)))
            .collect::<Res<_>>()?;
        let tolerance = match opts.get("tolerance").and_then(|v| v.first()) {
            Some(t) => t.trim_end_matches('%').parse::<f64>().map_err(|_| format!("bad tolerance {t}"))? / 100.0,
            None => 0.005,
        };
        let golden_path = self.suite_dir.join("golden").join(format!("{name}.png"));
        let png = image::encode(&img);
        if self.update_golden || !golden_path.exists() {
            std::fs::create_dir_all(golden_path.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(&golden_path, &png).map_err(|e| e.to_string())?;
            self.notes.push(format!("recorded golden image {}", golden_path.display()));
            return Ok(());
        }
        let golden = image::decode(&std::fs::read(&golden_path).map_err(|e| e.to_string())?)?;
        let fail = |this: &Self, diff: Option<&image::Img>, why: String| -> Res<()> {
            std::fs::create_dir_all(&this.out).map_err(|e| e.to_string())?;
            let _ = std::fs::write(this.out.join(format!("{name}.actual.png")), &png);
            if let Some(d) = diff {
                let _ = std::fs::write(this.out.join(format!("{name}.diff.png")), image::encode(d));
            }
            Err(why)
        };
        match image::compare(&golden, &img, &masks) {
            Err(e) => fail(self, None, format!("screenshot {name}: {e}")),
            Ok((share, diff)) if share > tolerance => {
                fail(self, Some(&diff), format!("screenshot {name}: {:.2}% of pixels differ (tolerance {:.2}%)", share * 100.0, tolerance * 100.0))
            }
            Ok((share, _)) => {
                self.notes.push(format!("{name}: {:.3}% differ", share * 100.0));
                Ok(())
            }
        }
    }

    /// Opt-in (--ai and ANTHROPIC_API_KEY): asks Claude whether the screen shows what the question says.
    fn ai(&mut self, question: &str) -> Res<()> {
        let key = std::env::var("ANTHROPIC_API_KEY").unwrap_or_default();
        if !self.ai || key.is_empty() {
            self.notes.push(format!("skipped AI check {question:?} (needs --ai and ANTHROPIC_API_KEY)"));
            return Ok(());
        }
        let png = self.vm.screenshot()?;
        let body = json!({
            "model": MODEL,
            "max_tokens": 4000,
            "output_config": {"effort": "low"},
            "fallbacks": "default",
            "system": "You check screenshots of a Linux desktop for an automated test. Answer with YES or NO \
                       as the first word, then one short sentence on what you see that decides it.",
            "messages": [{"role": "user", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png",
                    "data": base64::engine::general_purpose::STANDARD.encode(&png)}},
                {"type": "text", "text": question}
            ]}]
        });
        let resp = ureq::post("https://api.anthropic.com/v1/messages")
            .set("x-api-key", &key)
            .set("anthropic-version", "2026-10-21")
            .set("anthropic-beta", "server-side-fallback-2026-07-01")
            .timeout(Duration::from_secs(180))
            .send_json(body);
        let reply: Value = match resp {
            Ok(r) => r.into_json().map_err(|e| e.to_string())?,
            Err(ureq::Error::Status(code, r)) => return Err(format!("Claude API {code}: {}", r.into_string().unwrap_or_default())),
            Err(e) => return Err(format!("Claude API: {e}")),
        };
        if reply["stop_reason"] == "refusal" {
            return Err(format!("Claude declined to judge the screenshot: {}", reply["stop_details"]));
        }
        let answer: String = reply["content"].as_array().into_iter().flatten()
            .filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join(" ");
        let answer = answer.trim();
        std::fs::create_dir_all(&self.out).ok();
        if answer.to_uppercase().starts_with("YES") {
            self.notes.push(format!("AI: {answer}"));
            Ok(())
        } else {
            let _ = std::fs::write(self.out.join("ai.png"), &png);
            Err(format!("AI check {question:?}: {answer}"))
        }
    }
}

/// Before each test: no windows left from the last one, no popup open.
fn reset(vm: &Vm) -> Res<()> {
    vm.agent("desktop_state", json!({}))?;
    for w in vm.windows()? {
        let _ = vm.agent("window_action", json!({"id": w["id"], "action": "close"}));
    }
    poll(Duration::from_secs(5), Duration::from_millis(200), || {
        let all = vm.windows()?;
        if all.is_empty() { Ok(Some(())) } else { Err(format!("windows still open; {}", describe(&all))) }
    })?;
    vm.agent("press_keys", json!({"keys": "Escape"}))?;
    std::thread::sleep(Duration::from_millis(300));
    Ok(())
}

fn slug(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

struct Opts {
    vm: String,
    keep: bool,
    persistent: bool,
    update_golden: bool,
    ai: bool,
    only: Option<String>,
    files: Vec<PathBuf>,
}

fn run(o: Opts) -> Res<bool> {
    let t0 = Instant::now();
    let suites: Vec<(PathBuf, Suite)> = o.files.iter().map(|f| {
        let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        Ok((f.clone(), toml::from_str(&text).map_err(|e| format!("{}: {e}", f.display()))?))
    }).collect::<Res<_>>()?;

    let status = vm_status(&o.vm)?;
    let started = status != "started";
    if started {
        let mut args = vec!["start", "--hide"];
        if !o.persistent {
            args.push("--disposable");
        }
        args.push(&o.vm);
        utmctl(&args)?;
        println!("started {} ({}), waiting for the desktop", o.vm, if o.persistent { "changes kept" } else { "disposable" });
    } else {
        println!("{} was already running; using it as it is", o.vm);
    }
    let result = (|| {
        let vm = Vm::connect(&o.vm, Duration::from_secs(240))?;
        poll(Duration::from_secs(120), Duration::from_millis(500), || vm.agent("desktop_state", json!({})).map(|_| Some(())))
            .map_err(|e| format!("the desktop never came up: {e}"))?;
        let boot = t0.elapsed();
        println!("desktop up after {}\n", fmt_dur(boot));
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let results = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/results").join(stamp.to_string());
        let (mut passed, mut failed) = (Vec::new(), Vec::new());
        for (file, suite) in &suites {
            for test in &suite.test {
                if o.only.as_ref().is_some_and(|s| !test.name.to_lowercase().contains(&s.to_lowercase())) {
                    continue;
                }
                let out = results.join(slug(&test.name));
                let mut r = Run { vm: &vm, suite_dir: file.parent().unwrap_or(Path::new(".")).to_path_buf(), masks: &suite.masks,
                                  logical_w: suite.screen.as_deref().and_then(|s| s.split('x').next()?.parse().ok()),
                                  out: out.clone(), update_golden: o.update_golden, ai: o.ai, notes: Vec::new() };
                let t = Instant::now();
                let mut log = String::new();
                let mut outcome = reset(&vm).map_err(|e| format!("reset before the test: {e}"));
                for (i, step) in test.steps.iter().enumerate() {
                    if outcome.is_err() {
                        break;
                    }
                    let ts = Instant::now();
                    outcome = r.step(step).map_err(|e| format!("step {} `{step}`: {e}", i + 1));
                    log += &format!("{:>7} {} {step}\n", fmt_dur(ts.elapsed()), if outcome.is_ok() { "ok  " } else { "FAIL" });
                }
                let took = fmt_dur(t.elapsed());
                match outcome {
                    Ok(()) => {
                        println!("PASS {} ({took})", test.name);
                        for n in &r.notes {
                            println!("       {}", n.replace('\n', "\n       "));
                        }
                        passed.push(test.name.clone());
                    }
                    Err(e) => {
                        println!("FAIL {} ({took})\n       {}", test.name, e.replace('\n', "\n       "));
                        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                        if let Ok(png) = vm.screenshot() {
                            let _ = std::fs::write(out.join("screen.png"), png);
                        }
                        if let Ok((_, text)) = vm.sh("cat ~/.local/state/iskra-session.log") {
                            let _ = std::fs::write(out.join("iskra-session.log"), text);
                        }
                        let _ = std::fs::write(out.join("steps.log"), format!("{log}\n{e}\n\nnotes:\n{}\n", r.notes.join("\n")));
                        println!("       → {}", out.display());
                        failed.push(test.name.clone());
                    }
                }
            }
        }
        vm.close();
        println!("\n{} passed, {} failed, boot {}, total {}", passed.len(), failed.len(), fmt_dur(boot), fmt_dur(t0.elapsed()));
        for f in &failed {
            println!("  failed: {f}");
        }
        Ok(failed.is_empty())
    })();
    if started && !o.keep {
        let how = if o.persistent { "--request" } else { "--force" };
        if let Err(e) = utmctl(&["stop", how, &o.vm]) {
            eprintln!("stopping {}: {e}", o.vm);
        }
    }
    result
}

/// Once: clone the VM if there is none, install and start sshd in it and give it the runner's key.
/// Uses UTM's guest agent (qemu-guest-agent runs in the image), as root.
fn setup(vm: &str, from: &str) -> Res<()> {
    let key = ssh_key()?;
    let pubkey = std::fs::read_to_string(key.with_extension("pub")).map_err(|e| e.to_string())?;
    if !utmctl(&["list"])?.lines().any(|l| l.split_whitespace().skip(2).collect::<Vec<_>>().join(" ") == vm) {
        println!("cloning {from:?} as {vm:?} (stop {from:?} first if UTM refuses)");
        utmctl(&["clone", from, "--name", vm])?;
    }
    if vm_status(vm)? != "started" {
        utmctl(&["start", "--hide", vm])?;
    }
    println!("waiting for the guest agent");
    poll(Duration::from_secs(240), Duration::from_secs(3), || Ok(utmctl(&["exec", vm, "--cmd", "/bin/true"]).ok()))?;
    let script = format!(
        "set -e; exec >/root/iskra-desktop-test-setup.log 2>&1; \
         pacman -Q openssh || pacman -Sy --noconfirm --needed openssh; \
         install -d -o iskra -g iskra -m 700 /home/iskra/.ssh; \
         grep -qF {k} /home/iskra/.ssh/authorized_keys 2>/dev/null || echo {k} >> /home/iskra/.ssh/authorized_keys; \
         chown iskra:iskra /home/iskra/.ssh/authorized_keys; chmod 600 /home/iskra/.ssh/authorized_keys; \
         systemctl enable --now sshd",
        k = sh_quote(pubkey.trim())
    );
    // utmctl exec waits for the exit code but may drop the output of slow commands: hence the log.
    utmctl(&["exec", vm, "--cmd", "/bin/sh", "-c", &script])
        .map_err(|e| format!("{e}\n(the guest's /root/iskra-desktop-test-setup.log has the details)"))?;
    let vmc = Vm::connect(vm, Duration::from_secs(120))?;
    println!("ssh works: {}", vmc.sh("uname -a")?.1.trim());
    vmc.close();
    println!("{vm} is ready; `iskra-desktop-test run` boots it disposable, so it stays as it is now");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: iskra-desktop-test run [--vm NAME] [--keep] [--persistent] [--update-golden] [--ai] [--only TEXT] FILE...\n       \
                 iskra-desktop-test setup [--vm NAME] [--from VM]\n       iskra-desktop-test sh [--vm NAME] 'command'";
    let mut o = Opts { vm: DEFAULT_VM.into(), keep: false, persistent: false, update_golden: false, ai: false, only: None, files: Vec::new() };
    let mut from = SOURCE_VM.to_string();
    let mut rest = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--vm" => o.vm = it.next().cloned().unwrap_or_default(),
            "--from" => from = it.next().cloned().unwrap_or_default(),
            "--only" => o.only = it.next().cloned(),
            "--keep" => o.keep = true,
            "--persistent" => o.persistent = true,
            "--update-golden" => o.update_golden = true,
            "--ai" => o.ai = true,
            _ => rest.push(a.clone()),
        }
    }
    let result = match args.first().map(String::as_str) {
        Some("run") if !rest.is_empty() => {
            o.files = rest.iter().map(PathBuf::from).collect();
            run(o).map(|ok| if ok { 0 } else { 1 })
        }
        Some("setup") => setup(&o.vm, &from).map(|_| 0),
        Some("sh") if !rest.is_empty() => Vm::connect(&o.vm, Duration::from_secs(30)).and_then(|vm| {
            let r = vm.sh(&rest.join(" "));
            vm.close();
            r.map(|(code, out)| {
                print!("{out}");
                code
            })
        }),
        _ => {
            eprintln!("{usage}");
            Ok(2)
        }
    };
    match result {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("iskra-desktop-test: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_parse() {
        assert_eq!(words(r#"type "zażółć \"gęślą\" jaźń""#).unwrap(), ["type", "zażółć \"gęślą\" jaźń"]);
        assert_eq!(words(r#"wait window title~="Hello world" timeout=5s"#).unwrap(), ["wait", "window", "title~=Hello world", "timeout=5s"]);
        assert_eq!(words(r#"clipboard_set """#).unwrap(), ["clipboard_set", ""]);
        assert!(words(r#"type "oops"#).is_err());
        assert_eq!(shell_words(r#"wait sh awk '{print "a b"}' x timeout=9s"#).unwrap(), ["wait", "sh", r#"awk '{print "a b"}' x"#, "timeout=9s"]);
        assert_eq!(shell_words("sh ls").unwrap(), ["sh", "ls"]);
        assert!(shell_words("shout x").is_none());
        let (plain, opts) = split_opts(&words("screenshot desk mask=clock mask=1,2,3,4 timeout=2s").unwrap());
        assert_eq!(plain, ["screenshot", "desk"]);
        assert_eq!(opts["mask"], ["clock", "1,2,3,4"]);
        assert_eq!(parse_dur("500ms").unwrap(), Duration::from_millis(500));
        assert_eq!(parse_dur("2m").unwrap(), Duration::from_secs(120));
        let f = Filter::parse(&words("app_id~=Term active").unwrap()).unwrap();
        assert!(f.matches(&json!({"app_id": "com.system76.CosmicTerm", "active": true})));
        assert!(!f.matches(&json!({"app_id": "com.system76.CosmicTerm", "active": false})));
        assert!(Filter::parse(&["bogus=1".into()]).is_err());
    }
}
