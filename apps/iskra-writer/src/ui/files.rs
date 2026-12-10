//! An in-app file chooser (no portal or GTK dialog: works the same everywhere).

use cosmic::Element;
use super::tr;
use cosmic::iced::Length;
use cosmic::widget::{self, button, text, text_input};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Open,
    SaveAs,
    ExportPdf,
    ExportMd,
    ExportTxt,
    Image,
    OpenPdf,
    SavePdf,
    /// Iskra Grid (it includes this file): spreadsheets.
    OpenSheet,
    SaveSheet,
}

impl Purpose {
    pub fn saving(self) -> bool {
        matches!(self, Purpose::SaveAs | Purpose::ExportPdf | Purpose::ExportMd | Purpose::ExportTxt | Purpose::SavePdf | Purpose::SaveSheet)
    }
    /// Extensions listed (lowercase); empty: all.
    fn filter(self) -> &'static [&'static str] {
        match self {
            Purpose::Open => &["docx", "odt", "rtf", "md", "markdown", "txt", "pdf"],
            Purpose::SaveAs => &["docx", "odt", "rtf", "md", "txt"],
            Purpose::ExportPdf | Purpose::OpenPdf | Purpose::SavePdf => &["pdf"],
            Purpose::ExportMd => &["md"],
            Purpose::ExportTxt => &["txt"],
            Purpose::Image => &["png", "jpg", "jpeg", "gif", "bmp"],
            Purpose::OpenSheet => &["xlsx", "xlsm", "xls", "ods", "csv", "tsv"],
            Purpose::SaveSheet => &["xlsx", "ods", "csv"],
        }
    }
    fn title(self) -> &'static str {
        match self {
            Purpose::Open | Purpose::OpenSheet => tr("Open"),
            Purpose::SaveAs | Purpose::SaveSheet => tr("Save as"),
            Purpose::ExportPdf => tr("Export as PDF"),
            Purpose::ExportMd => tr("Export as Markdown"),
            Purpose::ExportTxt => tr("Export as plain text"),
            Purpose::Image => tr("Insert image"),
            Purpose::OpenPdf => tr("Open PDF"),
            Purpose::SavePdf => tr("Save PDF as"),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Up,
    Home,
    Click(String, bool),
    Name(String),
    Ok,
    Cancel,
}

pub struct Browser {
    pub purpose: Purpose,
    pub dir: PathBuf,
    pub name: String,
    entries: Vec<(String, bool)>,
}

pub enum Outcome {
    None,
    Cancel,
    Chosen(PathBuf),
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

impl Browser {
    pub fn new(purpose: Purpose, dir: Option<PathBuf>, name: String) -> Browser {
        let dir = dir.filter(|d| d.is_dir()).unwrap_or_else(|| {
            let docs = home().join("Documents");
            if docs.is_dir() { docs } else { home() }
        });
        let mut b = Browser { purpose, dir, name, entries: Vec::new() };
        b.refresh();
        b
    }

    fn refresh(&mut self) {
        let filter = self.purpose.filter();
        let mut v: Vec<(String, bool)> = std::fs::read_dir(&self.dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') {
                            return None;
                        }
                        let dir = e.path().is_dir();
                        let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
                        (dir || filter.is_empty() || filter.contains(&ext.as_str())).then_some((name, dir))
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        self.entries = v;
    }

    pub fn update(&mut self, m: Msg) -> Outcome {
        match m {
            Msg::Up => {
                if let Some(p) = self.dir.parent() {
                    self.dir = p.to_path_buf();
                    self.refresh();
                }
            }
            Msg::Home => {
                self.dir = home();
                self.refresh();
            }
            Msg::Click(name, true) => {
                self.dir.push(name);
                self.refresh();
            }
            Msg::Click(name, false) => {
                // A second click on the chosen file opens it.
                if self.name == name {
                    return self.update(Msg::Ok);
                }
                self.name = name;
            }
            Msg::Name(n) => self.name = n,
            Msg::Cancel => return Outcome::Cancel,
            Msg::Ok => {
                let n = self.name.trim();
                if n.is_empty() {
                    return Outcome::None;
                }
                let p = if n.starts_with('/') || n.starts_with('~') {
                    PathBuf::from(n.replacen('~', &home().to_string_lossy(), 1))
                } else {
                    self.dir.join(n)
                };
                if p.is_dir() {
                    self.dir = p;
                    self.name.clear();
                    self.refresh();
                    return Outcome::None;
                }
                let mut p = p;
                if self.purpose.saving() && p.extension().is_none() {
                    p.set_extension(self.purpose.filter()[0]);
                }
                if !self.purpose.saving() && !p.exists() {
                    return Outcome::None;
                }
                return Outcome::Chosen(p);
            }
        }
        Outcome::None
    }

    pub fn view<'a, M: Clone + 'static>(&'a self, f: impl Fn(Msg) -> M + Copy + 'a) -> Element<'a, M> {
        let mut list = widget::Column::new().spacing(2);
        for (name, dir) in &self.entries {
            let label = if *dir { format!("📁  {name}") } else { format!("     {name}") };
            let selected = !dir && *name == self.name;
            list = list.push(
                button::custom(text::body(label))
                    .width(Length::Fill)
                    .class(if selected { cosmic::theme::Button::Suggested } else { cosmic::theme::Button::MenuItem })
                    .on_press(f(Msg::Click(name.clone(), *dir))),
            );
        }
        let top = widget::Row::new()
            .spacing(8)
            .align_y(cosmic::iced::Alignment::Center)
            .push(button::standard(tr("Up")).on_press(f(Msg::Up)))
            .push(button::standard(tr("Home folder")).on_press(f(Msg::Home)))
            .push(text::body(self.dir.to_string_lossy().into_owned()).width(Length::Fill));
        let input = text_input(tr("File name"), &self.name).on_input(move |s| f(Msg::Name(s))).on_submit(move |_| f(Msg::Ok));
        let ok = if self.purpose.saving() { tr("Save") } else if self.purpose == Purpose::Image { tr("Insert") } else { tr("Open") };
        widget::dialog()
            .title(self.purpose.title())
            .control(widget::Column::new().spacing(8).push(top).push(widget::scrollable(list).height(Length::Fixed(320.0))).push(input))
            .primary_action(button::suggested(ok).on_press(f(Msg::Ok)))
            .secondary_action(button::standard(tr("Cancel")).on_press(f(Msg::Cancel)))
            .width(Length::Fixed(620.0))
            .into()
    }
}
