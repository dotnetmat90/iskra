//! One-click local AI (docs/AI.md): the pinned files, their download, the engine's systemd --user
//! unit and the first test message. Only the button in Settings › AI calls this; no agent tool does.
//! The download has its own rules and does not use http.rs's provider gate (which follows no
//! redirect): HTTPS only, redirects only to the hosts below, and every file's size and SHA-256 are
//! checked before it is unpacked, made executable or run.
use crate::{keys, probe, Config, Provider};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const PROVIDER: &str = "mistralrs";
pub const UNIT: &str = "iskra-local-ai.service";

#[derive(Debug, Clone, Copy)]
pub struct Asset {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

macro_rules! engine {
    ($name:literal, $size:literal, $sha:literal) => {
        Asset { name: $name, url: concat!("https://github.com/EricLBuehler/mistral.rs/releases/download/v0.9.5/", $name), size: $size, sha256: $sha }
    };
}
macro_rules! model {
    ($repo:literal, $rev:literal, $name:literal, $size:literal, $sha:literal) => {
        Asset { name: $name, url: concat!("https://huggingface.co/", $repo, "/resolve/", $rev, "/", $name), size: $size, sha256: $sha }
    };
}

// The ONE table of what may be downloaded: mistral.rs v0.9.5 (MIT), the Qwen3.5 GGUFs (Apache 2.0).
// Sizes and hashes are the ones GitHub and Hugging Face publish for these files (2026-12-13).
pub const CPU_X86_64: Asset = engine!("mistralrs-cpu-x86_64-unknown-linux-gnu.tar.gz", 36346799, "9b542da90b6541abd599ff275e3246fa6e144885bdcd67d1f0aefdba1729f7b5");
/// The ARMv8.0 build: runs on every 64-bit ARM.
pub const CPU_AARCH64: Asset = engine!("mistralrs-cpu-aarch64-unknown-linux-gnu-v8_0.tar.gz", 36307919, "9419764cb21c990b7778de62a3a9e23c16bd6c9ee33e7ac5149cf4bd720ecd98");
/// (compute capability ×10, build). CUDA 12.8: the oldest driver requirement these cards share.
pub const CUDA_X86_64: &[(u32, Asset)] = &[
    (80, engine!("mistralrs-cuda128-sm80-x86_64-unknown-linux-gnu.tar.gz", 1118932624, "c27d7b94d981349866453e0048187cc770cbdd40dd3d21e81229601c95ba667a")),
    (86, engine!("mistralrs-cuda128-sm86-x86_64-unknown-linux-gnu.tar.gz", 1118171934, "b41878c584d55b3eaa84fee519b8a5bcb88836a602674a62d2931272470875f4")),
    (89, engine!("mistralrs-cuda128-sm89-x86_64-unknown-linux-gnu.tar.gz", 1095777871, "17141ed28b8e4467852e5aa8d5ed829cfffe7cb1a03849bf0faee47e03e6a342")),
    (90, engine!("mistralrs-cuda128-sm90-x86_64-unknown-linux-gnu.tar.gz", 1103591704, "91b32d81fc94fc340307986ab426fe64310812487b855c6c244cd68fcc5ce1dc")),
    (100, engine!("mistralrs-cuda128-sm100-x86_64-unknown-linux-gnu.tar.gz", 1121140220, "55332a462d755951e6d5e298182d78df768e80b608853cf4350f83ca17b696a8")),
    (120, engine!("mistralrs-cuda128-sm120-x86_64-unknown-linux-gnu.tar.gz", 1118113102, "748bace041e639576a2b034cc38e8d536de7135de96d34de6600cebc4bbd9cad")),
];
pub const QWEN_2B: Asset = model!("unsloth/Qwen3.5-2B-GGUF", "f6d5376be1edb4d416d56da11e5397a961aca8ae", "Qwen3.5-2B-Q4_K_M.gguf", 1280835840, "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223");
pub const QWEN_4B: Asset = model!("unsloth/Qwen3.5-4B-GGUF", "e87f176479d0855a907a41277aca2f8ee7a09523", "Qwen3.5-4B-Q4_K_M.gguf", 2740937888, "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4");

/// What this computer has, for the choice of engine and models.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hw {
    pub ram: u64,
    /// The NVIDIA card's compute capability ×10 (8.6 -> 86) and its memory.
    pub nvidia: Option<(u32, u64)>,
}

impl Hw {
    pub fn detect() -> Hw {
        let ram = fs::read_to_string("/proc/meminfo").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse::<u64>().ok())).unwrap_or(0) * 1024;
        let nvidia = Command::new("nvidia-smi").args(["--query-gpu=compute_cap,memory.total", "--format=csv,noheader,nounits"]).output().ok().filter(|o| o.status.success()).and_then(|o| parse_nvidia(&String::from_utf8_lossy(&o.stdout)));
        Hw { ram, nvidia }
    }

    /// The CUDA build on an Ampere or newer card that has one, else the CPU build.
    pub fn engine(&self) -> Result<Asset, String> {
        match std::env::consts::ARCH {
            "x86_64" => Ok(self.nvidia.and_then(|(sm, _)| CUDA_X86_64.iter().find(|c| c.0 == sm)).map_or(CPU_X86_64, |c| c.1)),
            "aarch64" => Ok(CPU_AARCH64),
            other => Err(format!("no local AI engine for {other}")),
        }
    }

    /// The default first. The 4B model only with 12 GB of RAM (the kernel reports a little less:
    /// 11 GiB) or an NVIDIA card with 6 GiB.
    pub fn models(&self) -> Vec<Asset> {
        const GIB: u64 = 1 << 30;
        let big = self.ram >= 11 * GIB || self.nvidia.is_some_and(|(sm, vram)| CUDA_X86_64.iter().any(|c| c.0 == sm) && vram >= 6 * GIB - GIB / 4);
        if big {
            vec![QWEN_2B, QWEN_4B]
        } else {
            vec![QWEN_2B]
        }
    }
}

/// "8.6, 8192" (MiB) -> (86, bytes). The first card.
fn parse_nvidia(out: &str) -> Option<(u32, u64)> {
    let (cap, mib) = out.lines().next()?.split_once(',')?;
    let (major, minor) = cap.trim().split_once('.')?;
    Some((major.parse::<u32>().ok()? * 10 + minor.parse::<u32>().ok()?, mib.trim().parse::<u64>().ok()? << 20))
}

pub fn dir() -> PathBuf {
    keys::home().join(".local/share/iskra/ai")
}

fn unit_path() -> PathBuf {
    keys::home().join(".config/systemd/user").join(UNIT)
}

/// Set up: the engine is unpacked and the unit exists.
pub fn installed() -> bool {
    unit_path().exists() && find_binary(&dir().join("engine")).is_some()
}

/// Shared with the UI: bytes downloaded so far, and Cancel.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub cancel: AtomicBool,
}

/// Where a download may go.
pub struct Policy {
    pub https_only: bool,
    /// A host, or ".suffix" for its subdomains.
    pub hosts: &'static [&'static str],
}

/// GitHub and Hugging Face, and the two places their file links redirect to.
pub const RELEASES: Policy = Policy { https_only: true, hosts: &["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com", "huggingface.co", ".hf.co"] };

impl Policy {
    fn allows(&self, url: &str) -> bool {
        let scheme_ok = url.starts_with("https://") || (!self.https_only && url.starts_with("http://"));
        let host = crate::providers::host(url);
        scheme_ok && self.hosts.iter().any(|h| if h.starts_with('.') { host.ends_with(h) } else { host == *h })
    }
}

/// Downloads `a` into `dir` through a resumable `.part` file and returns the checked file's path.
/// A wrong size or hash deletes it. Cancel or a dropped connection keeps the part for next time.
pub fn fetch(a: &Asset, dir: &Path, policy: &Policy, progress: &Progress) -> Result<PathBuf, String> {
    let (path, part) = (dir.join(a.name), dir.join(format!("{}.part", a.name)));
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if path.exists() {
        if check(&path, a).is_ok() {
            progress.done.fetch_add(a.size, Ordering::Relaxed);
            return Ok(path);
        }
        let _ = fs::remove_file(&path);
    }
    let mut have = fs::metadata(&part).map_or(0, |m| m.len());
    if have > a.size {
        let _ = fs::remove_file(&part);
        have = 0;
    }
    if have < a.size {
        download(a, &part, have, policy, progress)?;
    } else {
        progress.done.fetch_add(have, Ordering::Relaxed);
    }
    if let Err(e) = check(&part, a) {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

fn download(a: &Asset, part: &Path, have: u64, policy: &Policy, progress: &Progress) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .build()
        .into();
    let mut url = a.url.to_string();
    for _ in 0..5 {
        if !policy.allows(&url) {
            return Err(format!("not downloading from {}: it is not on the list", crate::providers::host(&url)));
        }
        let mut req = agent.get(&url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let mut resp = req.call().map_err(|e| format!("{}: {e}", a.name))?;
        let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            let next = header("location").ok_or_else(|| format!("{}: a redirect with no address", a.name))?;
            // A path alone stays on the same host.
            url = match next.starts_with('/') {
                true => format!("{}{next}", &url[..url.find("://").map_or(0, |i| i + 3 + url[i + 3..].find('/').unwrap_or(url.len() - i - 3))]),
                false => next,
            };
            continue;
        }
        let resumed = status == 206;
        if status != 200 && !resumed {
            return Err(format!("{}: the server said {status}", a.name));
        }
        // The size the server says the whole file has must be the pinned one.
        let total = if resumed { header("content-range").and_then(|r| r.rsplit('/').next()?.parse().ok()) } else { header("content-length").and_then(|l| l.parse().ok()) };
        if total.is_some_and(|t: u64| t != a.size) {
            let _ = fs::remove_file(part);
            return Err(format!("{}: wrong size ({} bytes, expected {})", a.name, total.unwrap_or(0), a.size));
        }
        let mut got = if resumed { have } else { 0 };
        let mut file = fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(part).map_err(|e| format!("{}: {e}", part.display()))?;
        progress.done.fetch_add(got, Ordering::Relaxed);
        let mut body = resp.body_mut().with_config().limit(u64::MAX).reader();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            if progress.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let n = body.read(&mut buf).map_err(|e| format!("{}: {e}", a.name))?;
            if n == 0 {
                break;
            }
            got += n as u64;
            if got > a.size {
                let _ = fs::remove_file(part);
                return Err(format!("{}: wrong size (more than {} bytes)", a.name, a.size));
            }
            file.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
            progress.done.fetch_add(n as u64, Ordering::Relaxed);
        }
        return match got == a.size {
            true => Ok(()),
            false => Err(format!("{}: the download stopped at {got} of {} bytes", a.name, a.size)),
        };
    }
    Err(format!("{}: too many redirects", a.name))
}

/// Size, then SHA-256.
fn check(path: &Path, a: &Asset) -> Result<(), String> {
    let len = fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len != a.size {
        return Err(format!("{}: wrong size ({len} bytes, expected {})", a.name, a.size));
    }
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    let hex: String = ctx.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    match hex == a.sha256 {
        true => Ok(()),
        false => Err(format!("{}: wrong SHA-256, the file was deleted", a.name)),
    }
}

/// Free bytes on the file system that holds `path` (or its nearest existing parent).
pub fn free_space(path: &Path) -> Result<u64, String> {
    let at = path.ancestors().find(|p| p.exists()).unwrap_or(Path::new("/"));
    let out = Command::new("df").args(["-Pk"]).arg(at).output().map_err(|e| format!("df: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let kib: u64 = text.lines().nth(1).and_then(|l| l.split_whitespace().nth(3)?.parse().ok()).ok_or("df: no free space figure")?;
    Ok(kib * 1024)
}

/// Bytes still needed: what is not downloaded yet, the engine unpacked (up to 4 times its archive),
/// and 500 MB to spare.
pub fn needed(engine: &Asset, model: &Asset, dir: &Path) -> u64 {
    let have = |a: &Asset| fs::metadata(dir.join(a.name)).or_else(|_| fs::metadata(dir.join(format!("{}.part", a.name)))).map_or(0, |m| m.len().min(a.size));
    (engine.size - have(engine)) + (model.size - have(model)) + engine.size * 4 + 500_000_000
}

fn ensure_space(dir: &Path, need: u64) -> Result<(), String> {
    let free = free_space(dir)?;
    match free >= need {
        true => Ok(()),
        false => Err(format!("not enough space: {:.1} GB needed, {:.1} GB free", need as f64 / 1e9, free as f64 / 1e9)),
    }
}

/// Unpacks a checked .tar.gz into `to` (replacing it) and makes the engine executable.
pub fn unpack(archive: &Path, to: &Path) -> Result<PathBuf, String> {
    let fail = |e: std::io::Error| format!("unpack: {e}");
    let tmp = to.with_extension("new");
    let _ = fs::remove_dir_all(&tmp);
    let file = fs::File::open(archive).map_err(fail)?;
    // tar refuses entries that would land outside the folder.
    tar::Archive::new(flate2::read::GzDecoder::new(file)).unpack(&tmp).map_err(fail)?;
    let _ = fs::remove_dir_all(to);
    fs::rename(&tmp, to).map_err(fail)?;
    let bin = find_binary(to).ok_or("unpack: no mistralrs program in the archive")?;
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).map_err(fail)?;
    Ok(bin)
}

fn find_binary(dir: &Path) -> Option<PathBuf> {
    let mut folders = vec![];
    for e in fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            folders.push(p);
        } else if e.file_name() == "mistralrs" {
            return Some(p);
        }
    }
    folders.iter().find_map(|d| find_binary(d))
}

/// The systemd --user unit: the engine on this computer's loopback only, port 1235 (the preset).
pub fn unit_text(binary: &Path, model: &Path) -> String {
    let q = |p: &Path| format!("\"{}\"", p.display().to_string().replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$"));
    format!(
        "[Unit]\nDescription=Iskra local AI (mistral.rs)\n\n[Service]\nExecStart={} serve --host 127.0.0.1 -p 1235 --no-ui -f {}\nRestart=on-failure\nRestartSec=5\nNoNewPrivileges=yes\n\n[Install]\nWantedBy=default.target\n",
        q(binary),
        q(model)
    )
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let out = Command::new("systemctl").arg("--user").args(args).output().map_err(|e| format!("systemctl: {e}"))?;
    match out.status.success() {
        true => Ok(()),
        false => Err(format!("systemctl {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim())),
    }
}

/// Starts (or stops) the engine if it is set up. Settings calls this when the choice of provider changes.
pub fn run_engine(on: bool) -> Result<(), String> {
    if !unit_path().exists() {
        return Ok(());
    }
    systemctl(&[if on { "enable" } else { "disable" }, "--now", UNIT])
}

/// Is the local engine what the chosen models point at?
pub fn chosen(cfg: &Config) -> bool {
    [&cfg.use_.chat, &cfg.use_.quick].into_iter().flatten().any(|c| c.starts_with("mistralrs:"))
}

/// Stops the engine and deletes the unit, the engine and the models.
pub fn remove() -> Result<(), String> {
    let _ = run_engine(false);
    let _ = fs::remove_file(unit_path());
    let _ = systemctl(&["daemon-reload"]);
    match fs::remove_dir_all(dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", dir().display())),
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Space,
    Engine,
    Model,
    Unpack,
    Start,
    Test,
}

/// The whole button: download, check, unpack, start, one test message. Returns the model id the
/// engine reports. Changes no setting: the caller switches the provider only after Ok, so a failed
/// step leaves the previous one as it was (and the engine stopped).
pub fn setup(engine: Asset, model: Asset, progress: &Progress) -> Result<String, (Step, String)> {
    let dir = dir();
    let at = |s: Step| move |e: String| (s, e);
    ensure_space(&dir, needed(&engine, &model, &dir)).map_err(at(Step::Space))?;
    let archive = fetch(&engine, &dir, &RELEASES, progress).map_err(at(Step::Engine))?;
    let gguf = fetch(&model, &dir, &RELEASES, progress).map_err(at(Step::Model))?;
    let _ = run_engine(false);
    let bin = unpack(&archive, &dir.join("engine")).map_err(at(Step::Unpack))?;
    let started = (|| {
        let unit = unit_path();
        fs::create_dir_all(unit.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&unit, unit_text(&bin, &gguf)).map_err(|e| format!("{}: {e}", unit.display()))?;
        systemctl(&["daemon-reload"])?;
        run_engine(true)
    })();
    let tested = started.map_err(at(Step::Start)).and_then(|()| test(progress).map_err(at(Step::Test)));
    if tested.is_err() {
        // Not set up: no unit stays behind. The downloaded files do, for the next try.
        let _ = run_engine(false);
        let _ = fs::remove_file(unit_path());
        let _ = systemctl(&["daemon-reload"]);
    }
    tested
}

/// Waits for the engine to load the model (slow on a CPU), then sends one message.
fn test(progress: &Progress) -> Result<String, String> {
    let provider = Provider::from_preset(PROVIDER).ok_or("no local preset")?;
    let cfg = Config { providers: vec![provider.clone()], ..Config::default() };
    let start = Instant::now();
    let model = loop {
        match probe::models(&cfg, &provider) {
            Ok(list) if !list.is_empty() => break list[0].clone(),
            r if start.elapsed() > Duration::from_secs(300) => return Err(r.err().unwrap_or_else(|| "the engine lists no model".into())),
            _ if progress.cancel.load(Ordering::Relaxed) => return Err("cancelled".into()),
            _ => std::thread::sleep(Duration::from_secs(2)),
        }
    };
    probe::test(&cfg, &provider, &model)?;
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_picks_engine_and_models() {
        const GIB: u64 = 1 << 30;
        assert_eq!(parse_nvidia("8.6, 8192\n"), Some((86, 8 * GIB)));
        assert_eq!(parse_nvidia("[N/A], 1\n"), None);
        assert_eq!(Hw { ram: 8 * GIB, nvidia: None }.models().len(), 1);
        assert_eq!(Hw { ram: 16 * GIB, nvidia: None }.models().len(), 2);
        assert_eq!(Hw { ram: 8 * GIB, nvidia: Some((89, 8 * GIB)) }.models().len(), 2);
        assert_eq!(Hw { ram: 8 * GIB, nvidia: Some((75, 8 * GIB)) }.models().len(), 1, "a pre-Ampere card runs on the CPU");
        if std::env::consts::ARCH == "x86_64" {
            assert_eq!(Hw { ram: GIB, nvidia: Some((86, GIB)) }.engine().unwrap().name, CUDA_X86_64[1].1.name);
            assert_eq!(Hw { ram: GIB, nvidia: Some((75, GIB)) }.engine().unwrap().name, CPU_X86_64.name);
        }
    }

    #[test]
    fn every_pinned_file_is_https_on_an_allowed_host() {
        for a in [CPU_X86_64, CPU_AARCH64, QWEN_2B, QWEN_4B].iter().chain(CUDA_X86_64.iter().map(|c| &c.1)) {
            assert!(RELEASES.allows(a.url), "{}", a.url);
            assert!(a.sha256.len() == 64 && a.sha256.bytes().all(|b| b.is_ascii_hexdigit()) && a.size > 1_000_000, "{}", a.name);
        }
        for bad in ["http://github.com/x", "https://evil.example/x", "https://github.com@evil.example/x", "https://evilhf.co/x"] {
            assert!(!RELEASES.allows(bad), "{bad}");
        }
    }

    #[test]
    fn unit_binds_loopback_only() {
        let u = unit_text(Path::new("/h/a b/mistralrs"), Path::new("/h/100%/m.gguf"));
        assert!(u.contains("ExecStart=\"/h/a b/mistralrs\" serve --host 127.0.0.1 -p 1235 --no-ui -f \"/h/100%%/m.gguf\"\n"), "{u}");
        assert!(!u.contains("0.0.0.0") && u.contains("WantedBy=default.target"));
        assert!(crate::providers::preset(PROVIDER).unwrap().url.contains("127.0.0.1:1235"));
    }

    #[test]
    fn local_engine_is_allowed_with_european_ai_only() {
        let p = Provider::from_preset(PROVIDER).unwrap();
        assert!(p.local && p.is_local() && p.eu_ok() && !p.needs_key());
    }
}
