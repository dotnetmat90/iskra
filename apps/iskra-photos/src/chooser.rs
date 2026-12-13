//! A small in-app file chooser (Iskra Linux has no file portal). Shared by Photos, Player and PDF.

use cosmic::Element;
use cosmic::iced::Length;
use cosmic::widget::{self, button, icon, text};
use std::path::PathBuf;

pub struct Chooser {
    pub dir: PathBuf,
    exts: &'static [&'static str],
    entries: Vec<(String, bool)>,
}

#[derive(Clone, Debug)]
pub enum Pick {
    Into(String),
    Up,
    Cancel,
}

impl Chooser {
    pub fn new(dir: PathBuf, exts: &'static [&'static str]) -> Self {
        let mut c = Chooser { dir, exts, entries: vec![] };
        c.refresh();
        c
    }

    fn refresh(&mut self) {
        let ok = |n: &str| n.rsplit_once('.').is_some_and(|(_, e)| self.exts.contains(&e.to_ascii_lowercase().as_str()));
        self.entries = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let dir = e.path().is_dir();
                (!n.starts_with('.') && (dir || ok(&n))).then_some((n, dir))
            })
            .collect();
        self.entries.sort_by_key(|(n, d)| (!d, n.to_lowercase()));
    }

    /// Some(Some(file)) when a file was picked, Some(None) when cancelled.
    pub fn update(&mut self, p: Pick) -> Option<Option<PathBuf>> {
        match p {
            Pick::Cancel => return Some(None),
            Pick::Up => {
                if let Some(up) = self.dir.parent() {
                    self.dir = up.to_path_buf();
                }
            }
            Pick::Into(n) => {
                let p = self.dir.join(n);
                if !p.is_dir() {
                    return Some(Some(p));
                }
                self.dir = p;
            }
        }
        self.refresh();
        None
    }

    pub fn view<'a, M: Clone + 'static>(&'a self, title: &'a str, f: impl Fn(Pick) -> M + 'a) -> Element<'a, M> {
        let mut list = cosmic::iced::widget::Column::new().spacing(2);
        list = list.push(button::custom(cosmic::iced::widget::Row::new().spacing(8).push(icon::from_name("go-up-symbolic").size(16)).push(text("..")))
            .class(cosmic::theme::Button::MenuItem).width(Length::Fill).on_press(f(Pick::Up)));
        for (n, dir) in &self.entries {
            let ic = if *dir { "folder-symbolic" } else { "text-x-generic-symbolic" };
            list = list.push(
                button::custom(cosmic::iced::widget::Row::new().spacing(8).push(icon::from_name(ic).size(16)).push(text(n.as_str())))
                    .class(cosmic::theme::Button::MenuItem)
                    .width(Length::Fill)
                    .on_press(f(Pick::Into(n.clone()))),
            );
        }
        let body = cosmic::iced::widget::Column::new()
            .spacing(8)
            .push(text::caption(self.dir.to_string_lossy().into_owned()))
            .push(widget::scrollable(list).height(Length::Fixed(380.)));
        // Not an app's i18n.rs: several apps include this file.
        let pl = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|v| std::env::var(v).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.to_lowercase().starts_with("pl"));
        widget::dialog().title(title).control(body).secondary_action(button::standard(if pl { "Anuluj" } else { "Cancel" }).on_press(f(Pick::Cancel))).into()
    }
}
