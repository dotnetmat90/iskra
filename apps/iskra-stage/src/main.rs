//! Iskra Stage: presentations. `iskra-stage [FILE.pptx]`. AI agents drive it through
//! $XDG_RUNTIME_DIR/iskra-stage.sock (ipc.rs), which iskra-agent's stage_* tools will use.
#[path = "../../iskra-photos/src/ai.rs"]
#[allow(dead_code)]
mod ai;
#[path = "../../iskra-photos/src/ipc.rs"]
mod ipc;
#[path = "../../iskra-photos/src/style.rs"]
#[allow(dead_code)]
mod style;

mod anim;
mod chart;
mod draft;
mod fonts;
mod i18n;
mod io;
mod layout;
mod model;
mod pdf;
mod present;
mod render;
mod templates;
mod themes;
mod ui;
mod xml;

fn main() {
    let arg = std::env::args().nth(1).filter(|a| !a.starts_with('-')).map(|a| ipc::expand(&a));
    if std::env::args().nth(1).is_some_and(|a| a == "-h" || a == "--help") {
        eprintln!("usage: iskra-stage [FILE.pptx]");
        return;
    }
    if let Err(e) = ui::run(arg) {
        eprintln!("iskra-stage: {e}");
        std::process::exit(1);
    }
}
