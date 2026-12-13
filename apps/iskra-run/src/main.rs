//! Iskra Run: Windows apps with one click. `iskra-run` alone opens the window; `iskra-run open
//! <file>` is what a double click on an .exe/.msi runs; the rest is a JSON CLI for AI agents.

mod core;
mod i18n;
mod ui;

use serde_json::{json, Value};
use std::path::Path;

const HELP: &str = "iskra-run                         the window: your Windows apps
iskra-run open <file.exe|.msi>    ask, then install or run it (the file manager's double click)
iskra-run list                    apps as JSON
iskra-run inspect <file>          what the file is, where it came from
iskra-run install <file> [--name N] [--portable] [--silent]
                                  the user confirms in a window, then it is installed
iskra-run run <app> [entry]       start it (entry: index from list, default 0)
iskra-run logs <app>              installer and last run output
iskra-run settings <app> [winver=win10] [dpi=96] [polish=true|false]
iskra-run launcher <app> on|off   show it in the launcher or not
iskra-run uninstall <app>         delete its Wine prefix and launcher entries";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        [] => ui::run(None),
        ["open", file] => ui::run(Some(file.into())),
        ["-h" | "--help" | "help"] => println!("{HELP}"),
        _ => match cli(&a) {
            Ok(v) => println!("{}", json!({ "ok": v })),
            Err(e) => {
                println!("{}", json!({ "error": e }));
                std::process::exit(1);
            }
        },
    }
}

fn cli(a: &[&str]) -> core::Res<Value> {
    let flag = |f: &str| a.contains(&f);
    let opt = |f: &str| a.iter().position(|x| *x == f).and_then(|i| a.get(i + 1)).map(|s| s.to_string());
    match a {
        ["list"] => Ok(json!(core::list())),
        ["inspect", file] => {
            let i = core::inspect(Path::new(file))?;
            Ok(json!({
                "file": i.source.file, "url": i.source.url, "sha256": i.source.sha256, "size": i.size,
                "product": i.product, "publisher": i.publisher, "installer": i.installer,
                "approved": core::is_approved(&i.source.sha256),
            }))
        }
        ["install", file, ..] => {
            let info = core::inspect(Path::new(file))?;
            if !core::is_approved(&info.source.sha256) {
                // Never without the user: the window shows the file and where it came from, and
                // the user clicks. Then report what it made.
                let me = std::env::current_exe().map_err(|e| e.to_string())?;
                std::process::Command::new(me).arg("open").arg(&info.path).status().map_err(|e| e.to_string())?;
                let made: Vec<_> = core::list().into_iter().filter(|x| x.source.sha256 == info.source.sha256).collect();
                return if made.is_empty() { Err("the user did not install it".into()) } else { Ok(json!(made)) };
            }
            let name = opt("--name").or(info.product.clone()).unwrap_or_else(|| stem(&info.path));
            Ok(json!(core::install(&info, &name, flag("--portable"), flag("--silent"), Default::default())?))
        }
        ["run", id] | ["run", id, _] => {
            let entry = a.get(2).map(|s| s.parse().map_err(|_| "entry must be a number")).transpose()?.unwrap_or(0);
            let child = core::run(id, entry)?;
            Ok(json!({ "pid": child.id(), "log": core::log_path(id) }))
        }
        ["logs", id] => {
            core::load(id)?;
            Ok(json!(core::logs(id)))
        }
        ["settings", id, kv @ ..] => {
            let mut s = core::load(id)?.settings;
            for pair in kv {
                match pair.split_once('=') {
                    Some(("winver", v)) => s.winver = v.into(),
                    Some(("dpi", v)) => s.dpi = v.parse().map_err(|_| "dpi must be a number")?,
                    Some(("polish", v)) => s.polish = v == "true",
                    _ => return Err(format!("unknown setting '{pair}'")),
                }
            }
            Ok(json!(core::set_settings(id, s)?))
        }
        ["launcher", id, on @ ("on" | "off")] => Ok(json!(core::set_launcher(id, *on == "on")?)),
        ["uninstall", id] => core::uninstall(id).map(|_| json!({ "uninstalled": id })),
        _ => Err(format!("unknown command; usage:\n{HELP}")),
    }
}

pub fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "app".into())
}
