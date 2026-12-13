//! The Drivers window, as Ubuntu's "Additional Drivers": the GPUs, and for NVIDIA a choice of
//! NVIDIA's driver or the open one. Applying runs `pkexec iskra-hw apply --nvidia ...` (the same
//! as the CLI and iskra-agent), then offers a restart.

#[path = "../../iskra-photos/src/style.rs"]
mod style;

use crate::i18n::{tr, trf};

use cosmic::app::Task;
use cosmic::iced::Length;
use cosmic::widget::{self, button, settings, text};
use cosmic::{executor, Core, Element};
use iskra_hw::{self as hw, Gpu, Nvidia};
use std::process::Command;

pub fn run() {
    if let Err(e) = cosmic::app::run::<Ui>(style::settings(760., 700.), ()) {
        eprintln!("iskra-hw: {e}");
        std::process::exit(1);
    }
}

#[derive(Clone, Debug)]
enum Msg {
    Choose(Nvidia),
    Apply,
    Done(Result<bool, String>),
    Reboot,
}

struct Ui {
    core: Core,
    gpus: Vec<Gpu>,
    /// The driver in effect now, and the one picked.
    current: Option<Nvidia>,
    picked: Option<Nvidia>,
    busy: bool,
    result: Option<Result<bool, String>>,
}

impl cosmic::Application for Ui {
    type Executor = executor::Default;
    type Flags = ();
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Drivers";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, _: ()) -> (Self, Task<Msg>) {
        let gpus = hw::detect();
        let current = super::current(&gpus);
        (Ui { core, gpus, current, picked: current, busy: false, result: None }, Task::none())
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Choose(c) => self.picked = Some(c),
            Msg::Apply => {
                let Some(c) = self.picked else { return Task::none() };
                self.busy = true;
                self.result = None;
                let arg = if c == Nvidia::Proprietary { "proprietary" } else { "open" };
                let (tx, rx) = cosmic::iced::futures::channel::oneshot::channel();
                std::thread::spawn(move || {
                    // pkexec clears the environment: a pretended GPU (ISKRA_HW_PCI) goes as --pci.
                    let pci = std::env::var("ISKRA_HW_PCI").map(|p| vec!["--pci".to_string(), p]).unwrap_or_default();
                    let r = Command::new("pkexec")
                        .args(["iskra-hw", "apply", "--nvidia", arg])
                        .args(&pci)
                        .output()
                        .map_err(|e| trf("Could not change the driver: {}", &[&format!("pkexec: {e}")]))
                        .and_then(|o| {
                            let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap_or_default();
                            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                            match (o.status.success(), v["error"].as_str(), o.status.code()) {
                                (true, _, _) => Ok(v["reboot"].as_bool().unwrap_or(false)),
                                // The command's own words are English: say in the user's language what failed.
                                (false, Some(e), _) if e.contains("(offline?") => Err(trf("Offline? Connect to the internet, run `sudo pacman -Syu` and try again.\n{}", &[e])),
                                (false, Some(e), _) => Err(trf("Could not change the driver: {}", &[e])),
                                // pkexec: 126 the password dialog was dismissed, 127 not authorized.
                                (false, None, Some(126)) => Err(tr("Cancelled.").into()),
                                (false, None, _) if !stderr.is_empty() => Err(trf("Could not change the driver: {}", &[&stderr])),
                                (false, None, _) => Err(tr("Not authorized.").into()),
                            }
                        });
                    let _ = tx.send(r);
                });
                return cosmic::task::future(async move { Msg::Done(rx.await.unwrap_or(Err(tr("The change was interrupted.").into()))) });
            }
            Msg::Done(r) => {
                self.busy = false;
                if r.is_ok() {
                    self.current = self.picked;
                }
                self.result = Some(r);
            }
            Msg::Reboot => {
                let _ = Command::new("systemctl").arg("reboot").spawn();
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let sp = cosmic::theme::spacing();
        let mut page = widget::Column::new().spacing(sp.space_m).push(text::title2(tr("Drivers")));

        let mut list = settings::section().title(tr("Graphics"));
        for g in &self.gpus {
            let role = if hw::hybrid(&self.gpus) { if g.boot_vga { tr(" · runs the desktop") } else { tr(" · for apps you choose") } } else { "" };
            let label = g.label().replacen("Other ", &format!("{} ", tr("Other")), 1);
            list = list.add(settings::item::builder(label).description(trf(
                "Driver in use: {}{}",
                &[g.driver.as_deref().unwrap_or(tr("none")), role],
            )).control(widget::Space::new().width(1)));
        }
        page = page.push(list);

        if hw::default_nvidia(&self.gpus).is_some() {
            let turing = self.gpus.iter().any(Gpu::nvidia_turing_plus);
            let mut nv = settings::section().title("NVIDIA");
            let prop = settings::item::builder(tr("NVIDIA driver (nvidia-open, proprietary)")).description(if turing {
                tr("Recommended. Best performance and power saving, CUDA and NVENC. Graphics libraries by NVIDIA.")
            } else {
                tr("Not available: NVIDIA's current driver supports GeForce GTX 16xx / RTX 20xx (Turing) and newer.")
            });
            nv = if turing { nv.add(prop.radio(Nvidia::Proprietary, self.picked, Msg::Choose)) } else { nv.add(prop.control(widget::Space::new().width(1))) };
            nv = nv.add(
                settings::item::builder(tr("Open-source driver (Nouveau + NVK, Mesa)"))
                    .description(tr("Fully open. Slower on older cards; no CUDA."))
                    .radio(Nvidia::Open, self.picked, Msg::Choose),
            );
            page = page.push(nv);
            let label = if self.busy { tr("Applying…") } else { tr("Apply changes") };
            let can = !self.busy && self.picked != self.current;
            page = page.push(button::suggested(label).on_press_maybe(can.then_some(Msg::Apply)));
        } else {
            page = page.push(text::body(tr("AMD and Intel graphics use the open-source Mesa drivers, which are built in. There is nothing to choose.")));
        }
        match &self.result {
            Some(Ok(true)) => {
                page = page.push(text::heading(tr("Done. Restart to use the new driver."))).push(button::standard(tr("Restart now")).on_press(Msg::Reboot))
            }
            Some(Ok(false)) => page = page.push(text::heading(tr("Done. Nothing else to do."))),
            Some(Err(e)) => page = page.push(text::heading(format!("⚠ {e}"))),
            None => {}
        }
        if hw::hybrid(&self.gpus) {
            page = page.push(text::body(tr("To run an app on the discrete GPU, right-click it in the taskbar: \"Run on discrete GPU\".")));
        }
        widget::container(widget::scrollable(page).id(widget::Id::new("drivers")))
            .padding(sp.space_l)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}
