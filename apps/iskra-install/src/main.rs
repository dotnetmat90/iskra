//! iskra-install: the window (no arguments) or the CLI for scripts, tests and iskra-agent.

mod gui;

use iskra_install::{self as ii, Config};
use serde_json::json;
use std::io::BufRead;

const HELP: &str = "iskra-install                       the installer window
iskra-install list [--json]         languages, keyboard layouts, time zones, disks
iskra-install keyboard LAYOUT       try a keyboard layout now, in this session
iskra-install detect [--json]       what this PC has (GPUs, memory, disks, Windows) and what the
                                    installer suggests; Windows is looked into only as root
iskra-install --disk /dev/vdX --user NAME [options]          show what would be done
iskra-install --disk /dev/vdX --user NAME [options] --yes    install (erases what it shows)
  --alongside            keep the disk's partitions, use its largest free space
  --encrypt              LUKS2 full-disk encryption
  --ai-eu-only           when AI is turned on later, use European AI only (writes ai.toml)
  --full-name TEXT  --hostname NAME  --language pl_PL.UTF-8|en_US.UTF-8
  --keymap pl|us|...  --timezone Europe/Warsaw
  Secrets are read from stdin, never from the command line: line 1 the user's password,
  line 2 the disk passphrase (with --encrypt).
iskra-install --config-stdin [--yes]  the whole choice as JSON on stdin (the window, iskra-agent)
iskra-install --config-stdin --early --yes  line 1 the disk choice: partitioning and the copy start
                                    at once; line 2 the whole choice finishes (EOF stops it)
--json: answers and progress as JSON lines";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    if a.is_empty() {
        return gui::run();
    }
    let json_out = a.contains(&"--json");
    if let Err(e) = cli(&a, json_out) {
        if json_out {
            println!("{}", json!({ "error": e }));
        } else {
            eprintln!("iskra-install: {e}");
        }
        std::process::exit(1);
    }
}

fn cli(a: &[&str], json_out: bool) -> ii::R<()> {
    let flag = |f: &str| a.contains(&f);
    let opt = |f: &str| a.iter().position(|x| *x == f).and_then(|i| a.get(i + 1)).map(|s| s.to_string());
    // Install in a mount namespace of our own (before stdin is read, so the secrets pass on):
    // services that start meanwhile (polkitd, userdbd) would otherwise copy the target's mounts
    // and keep the new disk and its LUKS mapping busy after cleanup.
    if flag("--yes") && std::env::var_os("ISKRA_INSTALL_NS").is_none() {
        use std::os::unix::process::CommandExt;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let e = std::process::Command::new("unshare").args(["--mount", "--propagation", "private", "--"]).arg(me).args(a).env("ISKRA_INSTALL_NS", "1").exec();
        return Err(format!("unshare: {e}"));
    }
    match a.first().copied() {
        Some("-h" | "--help" | "help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some("list") => {
            let v = json!({
                "languages": ii::LANGUAGES.iter().map(|(id, name)| json!({"id": id, "name": name})).collect::<Vec<_>>(),
                "keymaps": ii::KEYMAPS.iter().map(|(id, _, name)| json!({"id": id, "name": name})).collect::<Vec<_>>(),
                "timezones": ii::timezones(),
                "disks": ii::disks()?,
            });
            if json_out {
                println!("{v}");
            } else {
                for d in ii::disks()? {
                    let why = d.refused.map(|r| format!("  (not usable: {r})")).unwrap_or_default();
                    println!("{}  {}  {}{why}", d.path, ii::size_text(d.size), d.model);
                    for p in d.parts {
                        println!("    {}  {}  {} {}", p.path, ii::size_text(p.size), p.fstype, p.label);
                    }
                }
            }
            return Ok(());
        }
        Some("keyboard") => return ii::preview_keyboard(a.get(1).ok_or("give a layout, e.g. pl")?),
        Some("detect") => {
            let d = ii::detect::detect();
            let v = json!({ "detected": d, "suggestion": ii::suggest::suggest(&d, None) });
            println!("{}", if json_out { v.to_string() } else { serde_json::to_string_pretty(&v).unwrap_or_default() });
            return Ok(());
        }
        _ => {}
    }
    let early = flag("--early");
    let mut lines = std::io::stdin().lock().lines();
    let mut cfg = if early {
        let l = lines.next().and_then(Result::ok).ok_or("--early: no first line")?;
        serde_json::from_str::<Config>(&l).map_err(|e| format!("configuration: {e}"))?
    } else if flag("--config-stdin") {
        // The same lock as `lines`: a second stdin() would wait for it forever.
        let s = lines.by_ref().map_while(Result::ok).collect::<Vec<_>>().join("\n");
        serde_json::from_str::<Config>(&s).map_err(|e| format!("configuration: {e}"))?
    } else {
        let mut c = Config {
            disk: opt("--disk").ok_or(format!("give --disk\n{HELP}"))?,
            alongside: flag("--alongside"),
            encrypt: flag("--encrypt"),
            ai_eu_only: flag("--ai-eu-only"),
            user: opt("--user").ok_or("give --user")?,
            full_name: opt("--full-name").unwrap_or_default(),
            hostname: opt("--hostname").unwrap_or_default(),
            language: opt("--language").unwrap_or_default(),
            keymap: opt("--keymap").unwrap_or_default(),
            timezone: opt("--timezone").unwrap_or_default(),
            ..Default::default()
        };
        if flag("--yes") {
            c.password = lines.next().and_then(Result::ok).unwrap_or_default();
            if c.encrypt {
                c.passphrase = lines.next().and_then(Result::ok).unwrap_or_default();
            }
        }
        c
    };
    if !flag("--yes") {
        // Showing the plan needs no secrets yet.
        if cfg.password.is_empty() {
            cfg.password = "-".into();
        }
        if cfg.passphrase.is_empty() {
            cfg.passphrase = "--------".into();
        }
    }
    // An early start has no account yet: stand-ins for the check (install_then does the same).
    let plan = ii::plan(&if early { Config { user: "user".into(), password: "-".into(), ..cfg.clone() } } else { cfg.clone() })?;
    if !flag("--yes") {
        if json_out {
            println!("{}", json!({ "plan": plan }));
        } else {
            print_plan(&plan);
            println!("\nNothing was written. Add --yes to install.");
        }
        return Ok(());
    }
    if !json_out {
        print_plan(&plan);
    }
    let mut last = (String::new(), u32::MAX);
    let mut rest = || -> ii::R<Config> {
        if !early {
            return Ok(cfg.clone());
        }
        // The system is copied: the rest waits for the account (scripts wait for this line).
        if json_out {
            println!("{}", json!({ "waiting": true }));
        }
        let l = lines.next().and_then(Result::ok).ok_or("cancelled")?;
        serde_json::from_str::<Config>(&l).map_err(|e| format!("configuration: {e}"))
    };
    ii::install_then(&cfg, &mut rest, &mut |p| {
        // One line per change.
        if (p.step, p.percent) == (last.0.as_str(), last.1) {
            return;
        }
        last = (p.step.to_string(), p.percent);
        if json_out {
            println!("{}", json!({ "progress": p }));
        } else {
            println!("[{:>3}%] {}", p.percent, p.step);
        }
    })?;
    if json_out {
        println!("{}", json!({ "done": true }));
    } else {
        println!("Iskra Linux is installed on {}. Remove the live medium and restart.", plan.disk.path);
    }
    Ok(())
}

fn print_plan(p: &ii::Plan) {
    let gb = ii::size_text;
    println!("Disk {} ({}, {})", p.disk.path, gb(p.disk.size), if p.disk.model.is_empty() { "?" } else { &p.disk.model });
    if p.alongside {
        println!("Alongside: these partitions stay as they are:");
        for x in &p.kept {
            println!("  {} {} {} {}", x.path, gb(x.size), x.fstype, x.label);
        }
        println!("New: Iskra boot (1 GB, FAT32) and Iskra Linux ({}, btrfs) in the free space", gb(p.root_size));
    } else {
        println!("ERASE THE WHOLE DISK. Everything on it is deleted:");
        for x in &p.erased {
            println!("  {} {} {} {}", x.path, gb(x.size), x.fstype, x.label);
        }
        if p.erased.is_empty() {
            println!("  (no partitions)");
        }
        println!("New: EFI system (1 GB) and Iskra Linux ({}, btrfs)", gb(p.root_size));
    }
    println!(
        "Encrypted: {}  User: {}  Computer: {}  Language: {}  Keyboard: {}  Time zone: {}",
        if p.encrypt { "yes (LUKS2)" } else { "no" },
        p.user,
        p.hostname,
        p.language,
        p.keymap,
        p.timezone
    );
}
