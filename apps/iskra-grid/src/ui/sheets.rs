//! The sheet tabs at the bottom: one button per sheet, the active one marked, a "+" at the end,
//! and a text field in place of the name while it is renamed.

use crate::i18n::tr;
use crate::style::{self, Kind};
use cosmic::iced::{Alignment, Length};
use cosmic::widget::{self, button, text, text_input};
use cosmic::Element;

pub fn tabs<'a, M: Clone + 'static>(names: &'a [String], active: usize, rename: Option<&'a str>, select: impl Fn(usize) -> M, input: impl Fn(String) -> M + 'a, done: M, add: M) -> Element<'a, M> {
    let mut input = Some(input);
    let mut row = widget::row::with_capacity(names.len() + 1).spacing(4).align_y(Alignment::Center);
    for (i, n) in names.iter().enumerate() {
        if i == active {
            if let Some(r) = rename {
                row = row.push(text_input(tr("Sheet name"), r).on_input(input.take().expect("one tab is renamed")).on_submit({ let d = done.clone(); move |_| d.clone() }).width(Length::Fixed(160.0)).style(style::input(false)).id(widget::Id::new("rename")));
                continue;
            }
        }
        let b = button::custom(text(n.as_str()).size(13)).padding([0, 16]).height(36).class(style::class(if i == active { Kind::On } else { Kind::Quiet }, style::R_SMALL)).on_press(select(i));
        row = row.push(b);
    }
    row = row.push(style::tool(style::PLUS, "", tr("Add sheet"), Kind::Quiet, Some(add)));
    widget::container(row).padding([4, 12]).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None)).into()
}
