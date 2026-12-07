//! The window around the pages, in Iskra's design (DESIGN.md): the title, the ribbon (tabs Home,
//! Insert, Layout, Review, View with Ask Iskra and Share), the 340 px side panel (Iskra's AI,
//! find, comments, page setup, properties), the 28 px status bar, and the agent socket
//! ($XDG_RUNTIME_DIR/iskra-writer.sock, iskra-agent's writer_* tools).
//!
//! Every action has one label (LABELS): the ribbon shows it and the agent calls the action by it.

use super::style;
use super::*;
use serde_json::json;

pub const TABS: [&str; 5] = ["Home", "Insert", "Layout", "Review", "View"];
pub const AI_CHIPS: [&str; 4] = ["Rewrite clearer", "Shorten", "Translate", "Fill the table"];

const LABELS: &[(Action, &str)] = {
    use Action::*;
    &[
        (New, "New"),
        (Open, "Open"),
        (Save, "Save"),
        (SaveAs, "Save as"),
        (ExportPdf, "Export PDF"),
        (ExportMd, "Export Markdown"),
        (ExportTxt, "Export plain text"),
        (Info, "Properties"),
        (Quit, "Quit"),
        (Undo, "Undo"),
        (Redo, "Redo"),
        (Cut, "Cut"),
        (Copy, "Copy"),
        (Paste, "Paste"),
        (PastePlain, "Paste as plain text"),
        (SelectAll, "Select all"),
        (Find, "Find"),
        (Replace, "Replace"),
        (ZoomIn, "Zoom in"),
        (ZoomOut, "Zoom out"),
        (ZoomReset, "Actual size"),
        (Bold, "Bold"),
        (Italic, "Italic"),
        (Underline, "Underline"),
        (Strike, "Strikethrough"),
        (Super, "Superscript"),
        (Sub, "Subscript"),
        (ClearFormat, "Clear formatting"),
        (Left, "Align left"),
        (Center, "Centre"),
        (Right, "Align right"),
        (Justify, "Justify"),
        (Bullets, "Bullets"),
        (Numbers, "Numbering"),
        (Indent, "Increase indent"),
        (Outdent, "Decrease indent"),
        (Heading(0), "Normal"),
        (Heading(1), "Heading 1"),
        (Heading(2), "Heading 2"),
        (Heading(3), "Heading 3"),
        (PageSetup, "Page setup"),
        (InsertTable, "Table"),
        (InsertImage, "Image"),
        (PageBreak, "Page break"),
        (SectionBreak(false), "Section break (next page)"),
        (SectionBreak(true), "Section break (continuous)"),
        (Footnote, "Footnote"),
        (Endnote, "Endnote"),
        (CrossRef, "Cross-reference"),
        (Comment, "Comment"),
        (Link, "Link"),
        (PageNum, "Page number"),
        (PageCount, "Page count"),
        (Toc, "Table of contents"),
        (Header, "Header"),
        (Footer, "Footer"),
        (RowAbove, "Row above"),
        (RowBelow, "Row below"),
        (ColLeft, "Column left"),
        (ColRight, "Column right"),
        (DelRow, "Delete row"),
        (DelCol, "Delete column"),
        (DelTable, "Delete table"),
        (Merge, "Merge cells"),
        (Split, "Split cell"),
        (Track, "Track changes"),
        (Spelling, "Check spelling"),
        (Markup, "Show markup"),
        (Accept, "Accept"),
        (Reject, "Reject"),
        (AcceptAll, "Accept all"),
        (RejectAll, "Reject all"),
        (Review, "Comments and changes"),
        (AskIskra, "Ask Iskra"),
        (Share, "Share"),
    ]
};

/// Every action with its label, tabs and AI chips included.
pub fn actions() -> impl Iterator<Item = (Action, &'static str)> {
    LABELS.iter().copied().chain((0..TABS.len() as u8).map(|i| (Action::Tab(i), TABS[i as usize]))).chain((0..AI_CHIPS.len() as u8).map(|i| (Action::Ai(i), AI_CHIPS[i as usize])))
}

pub fn label(a: Action) -> &'static str {
    actions().find(|(b, _)| *b == a).map_or("", |(_, l)| l)
}

/// The action an agent names, by its label (case and spacing ignored).
pub fn by_label(name: &str) -> Option<Action> {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let n = norm(name);
    actions().find(|(_, l)| norm(l) == n).map(|(a, _)| a)
}

/// Lucide "sparkle" (ISC), in the ember tint: the spark that marks Iskra's AI.
const SPARK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#FFD2B3" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z"/></svg>"##;

fn spark<'a>() -> Element<'a, Message> {
    widget::icon::icon(widget::icon::from_svg_bytes(SPARK)).size(18).into()
}

fn tool_tip<'a>(content: impl Into<Element<'a, Message>>, a: Action, keys: &str) -> Element<'a, Message> {
    let t = if keys.is_empty() { label(a).to_string() } else { format!("{}   {keys}", label(a)) };
    tooltip(content, text::body(t), tooltip::Position::Bottom).into()
}

/// A 44 px icon tool.
fn icon_tool<'a>(svg: &'static str, a: Action, on: bool, keys: &str) -> Element<'a, Message> {
    tool_tip(button::custom(style::icon(svg).size(20)).padding(12).class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON)).on_press(Message::Act(a)), a, keys)
}

/// A 44 px tool showing a letter (B, I, list marks).
fn letter_tool<'a>(l: &'static str, a: Action, on: bool, keys: &str, font: cosmic::iced::Font) -> Element<'a, Message> {
    let t = text(l).font(font).size(16).width(Length::Fixed(20.0)).height(Length::Fixed(20.0)).align_x(Alignment::Center).align_y(Alignment::Center);
    tool_tip(button::custom(t).padding(12).class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON)).on_press(Message::Act(a)), a, keys)
}

/// A 44 px labelled tool; sized by its label, so longer Polish labels fit.
fn text_tool<'a>(a: Action, on: bool, enabled: bool) -> Element<'a, Message> {
    let t = container(text(label(a)).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center);
    button::custom(t).height(Length::Fixed(style::TARGET)).padding([0, 14]).class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON)).on_press_maybe(enabled.then_some(Message::Act(a))).into()
}

/// A 44 px tool with an icon and its label (Insert's main objects, as in Word).
fn labelled_tool<'a>(svg: &'static str, a: Action) -> Element<'a, Message> {
    let row = widget::Row::new().spacing(8).align_y(Alignment::Center).push(style::icon(svg).size(20)).push(text(label(a)).size(style::FS_CONTROL));
    button::custom(container(row).height(Length::Fill).align_y(Alignment::Center)).height(Length::Fixed(style::TARGET)).padding([0, 14]).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Act(a)).into()
}

fn sep<'a>() -> Element<'a, Message> {
    let line = container(widget::space::horizontal().width(Length::Fixed(1.0)).height(Length::Fixed(24.0))).class(style::surface(style::LINE, 0.0, None));
    container(line).padding([0, 4]).into()
}

fn lang_name(tag: &str) -> String {
    let names = [("pl", "Polish"), ("en-GB", "English (UK)"), ("en", "English (US)"), ("de", "German"), ("fr", "French"), ("es", "Spanish"), ("cs", "Czech"), ("sk", "Slovak"), ("uk", "Ukrainian"), ("ru", "Russian"), ("it", "Italian")];
    names.iter().find(|(p, _)| tag.starts_with(p)).map_or_else(|| tag.to_string(), |(_, n)| n.to_string())
}

impl App {
    /// Saved, unsaved edits kept (autosaved), or editing.
    pub(super) fn save_state(&self) -> &'static str {
        if !self.ed.modified() {
            "Saved"
        } else if self.autosaved == self.ed.generation {
            "Unsaved edits kept"
        } else {
            "Editing"
        }
    }

    /// The title bar's middle: the document's name and its state.
    pub(super) fn title_view(&self) -> Element<'_, Message> {
        widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(text(self.doc_name()).size(style::FS_CONTROL).font(cosmic::iced::Font { weight: cosmic::iced::font::Weight::Medium, ..cosmic::iced::Font::DEFAULT }))
            .push(text(self.save_state()).size(style::FS_META).class(cosmic::theme::Text::Color(style::TEXT_3)))
            .into()
    }

    fn caret_lang(&self) -> String {
        let p = self.ed.para(&self.ed.sel.focus);
        let (_, base) = self.ed.doc.resolve_para(p);
        let c = self.ed.doc.resolve_char(&base, &self.ed.caret_props());
        lang_name(c.lang.as_deref().unwrap_or("pl-PL"))
    }

    /// The ribbon: tabs with Ask Iskra and Share, then the tab's tools.
    pub(super) fn toolbar(&self) -> Element<'_, Message> {
        let mut tabs = widget::Row::new().spacing(4).align_y(Alignment::Center);
        for (i, t) in TABS.iter().enumerate() {
            let _ = t;
            tabs = tabs.push(text_tool(Action::Tab(i as u8), self.tab == i as u8, true));
        }
        let ask = button::custom(container(widget::Row::new().spacing(8).align_y(Alignment::Center).push(spark()).push(text(label(Action::AskIskra)).size(style::FS_CONTROL))).height(Length::Fill).align_y(Alignment::Center))
            .height(Length::Fixed(style::TARGET))
            .padding([0, 16])
            .class(style::class(style::Kind::Ai, style::R_BUTTON))
            .on_press(Message::Act(Action::AskIskra));
        let share = widget::popover(button::custom(container(text(label(Action::Share)).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center)).height(Length::Fixed(style::TARGET)).padding([0, 16]).class(style::class(style::Kind::Secondary, style::R_BUTTON)).on_press(Message::Act(Action::Share)));
        let share = if self.pop == Some(Pop::Share) { share.popup(self.share_menu()).on_close(Message::Pop(None)) } else { share };
        let top = widget::Row::new()
            .spacing(8)
            .padding([4, 8])
            .align_y(Alignment::Center)
            .push(tabs)
            .push(widget::space::horizontal())
            .push(tool_tip(ask, Action::AskIskra, "Ctrl+Shift+I"))
            .push(share);
        let tools = widget::flex_row(self.tools()).spacing(2).align_items(Alignment::Center);
        let col = widget::Column::new().push(top).push(container(tools).padding([0, 8, 4, 8]).width(Length::Fill));
        container(col).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None)).into()
    }

    fn share_menu(&self) -> Element<'_, Message> {
        let item = |a: Action| -> Element<'_, Message> { button::custom(container(text(label(a)).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center)).width(Length::Fixed(220.0)).height(Length::Fixed(style::TARGET)).padding([0, 12]).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Act(a)).into() };
        let col = widget::Column::new().spacing(2).padding(8).push(item(Action::ExportPdf)).push(item(Action::ExportMd)).push(item(Action::ExportTxt)).push(item(Action::SaveAs));
        container(col).class(style::surface(style::SURFACE_2, style::R_CARD, Some(style::LINE))).into()
    }

    /// The tools of the selected tab.
    fn tools(&self) -> Vec<Element<'_, Message>> {
        use Action::*;
        let mut v: Vec<Element<'_, Message>> = Vec::new();
        match self.tab {
            0 => {
                let cp = self.ed.caret_props();
                let pp = self.ed.doc.resolve_para(self.ed.para(&self.ed.sel.focus)).0;
                let style_id = self.ed.para(&self.ed.sel.focus).props.style.clone().or_else(|| self.ed.doc.set.normal.clone()).unwrap_or_else(|| "Normal".into());
                let style_names: Vec<String> = self.styles.iter().map(|s| s.1.clone()).collect();
                let style_sel = self.styles.iter().position(|s| s.0 == style_id);
                let font = cp.font.as_deref().unwrap_or("Inter").to_string();
                // A font the document names but this system lacks is still shown (Word does too).
                let mut fonts = self.fonts.clone();
                let font_sel = Some(fonts.iter().position(|f| f.eq_ignore_ascii_case(&font)).unwrap_or_else(|| {
                    // Last, so the indices of the installed fonts (Message::Font) stay the same.
                    fonts.push(font.clone());
                    fonts.len() - 1
                }));
                let size = cp.size.unwrap_or(11.0);
                let mut sizes: Vec<String> = SIZES.iter().map(|s| s.to_string()).collect();
                let size_sel = Some(SIZES.iter().position(|s| s.parse::<f32>().ok() == Some(size)).unwrap_or_else(|| {
                    // Last, like a missing font: Message::Size indexes SIZES.
                    sizes.push(format!("{size}"));
                    sizes.len() - 1
                }));
                let bold = cosmic::iced::Font { weight: cosmic::iced::font::Weight::Bold, ..cosmic::iced::Font::DEFAULT };
                let italic = cosmic::iced::Font { style: cosmic::iced::font::Style::Italic, ..cosmic::iced::Font::DEFAULT };
                let al = pp.align.unwrap_or_default();
                let listed = pp.num.filter(|n| n.0 != 0).map(|(id, lvl)| self.ed.doc.num_level(id, lvl).is_none_or(|l| l.format == NumFormat::Bullet));
                // "A" over a bar in the text's colour, as in Word (a dark blue "A" alone vanishes on graphite).
                let bar = cp.color.filter(|c| *c != 0).map_or(style::TEXT_2, rgb);
                let a = widget::Column::new()
                    .align_x(Alignment::Center)
                    .push(text("A").size(15).height(Length::Fixed(16.0)))
                    .push(container(widget::space::horizontal().width(Length::Fixed(18.0)).height(Length::Fixed(3.0))).class(style::surface(bar, 1.0, None)))
                    .width(Length::Fixed(20.0))
                    .height(Length::Fixed(20.0));
                let color_pop = widget::popover(tooltip(button::custom(a).padding(12).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Pop(Some(Pop::Color))), text::body("Text colour"), tooltip::Position::Bottom));
                let color_pop = if self.pop == Some(Pop::Color) { color_pop.popup(self.palette(false)).on_close(Message::Pop(None)) } else { color_pop };
                let hl = widget::popover(tooltip(button::custom(style::icon(style::HIGHLIGHT).size(20)).padding(12).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Pop(Some(Pop::Highlight))), text::body("Highlight"), tooltip::Position::Bottom));
                let hl = if self.pop == Some(Pop::Highlight) { hl.popup(self.palette(true)).on_close(Message::Pop(None)) } else { hl };
                v.extend([
                    icon_tool(style::UNDO, Undo, false, "Ctrl+Z"),
                    icon_tool(style::REDO, Redo, false, "Ctrl+Shift+Z"),
                    sep(),
                    widget::dropdown(style_names, style_sel, Message::Style).width(Length::Fixed(130.0)).into(),
                    widget::dropdown(fonts, font_sel, Message::Font).width(Length::Fixed(150.0)).into(),
                    widget::dropdown(sizes, size_sel, Message::Size).width(Length::Fixed(64.0)).into(),
                    sep(),
                    letter_tool("B", Bold, cp.bold == Some(true), "Ctrl+B", bold),
                    letter_tool("I", Italic, cp.italic == Some(true), "Ctrl+I", italic),
                    icon_tool(style::UNDERLINE, Underline, cp.underline == Some(true), "Ctrl+U"),
                    icon_tool(style::STRIKE, Strike, cp.strike == Some(true), ""),
                    color_pop.into(),
                    hl.into(),
                    sep(),
                    icon_tool(style::ALIGN_LEFT, Left, al == Align::Left, "Ctrl+L"),
                    icon_tool(style::ALIGN_CENTER, Center, al == Align::Center, "Ctrl+E"),
                    icon_tool(style::ALIGN_RIGHT, Right, al == Align::Right, "Ctrl+R"),
                    icon_tool(style::JUSTIFY, Justify, al == Align::Justify, "Ctrl+J"),
                    sep(),
                    icon_tool(style::LIST, Bullets, listed == Some(true), "Ctrl+Shift+L"),
                    icon_tool(style::LIST_ORDERED, Numbers, listed == Some(false), ""),
                    icon_tool(style::OUTDENT, Outdent, false, ""),
                    icon_tool(style::INDENT, Indent, false, ""),
                ]);
            }
            1 => {
                for (svg, a) in [(style::TABLE, InsertTable), (style::IMAGE, InsertImage), (style::LINK, Link), (style::COMMENT, Comment)] {
                    v.push(labelled_tool(svg, a));
                }
                v.push(sep());
                for a in [PageBreak, SectionBreak(false), SectionBreak(true)] {
                    v.push(text_tool(a, false, true));
                }
                v.push(sep());
                for a in [Footnote, Endnote, CrossRef, PageNum, PageCount, Toc, Header, Footer] {
                    v.push(text_tool(a, false, true));
                }
            }
            2 => {
                v.push(text_tool(PageSetup, self.panel == Some(Panel::Page) && self.core.window.show_context, true));
                v.push(text_tool(Outdent, false, true));
                v.push(text_tool(Indent, false, true));
                v.push(sep());
                let t = self.ed.table_at().is_some();
                for a in [RowAbove, RowBelow, ColLeft, ColRight, Merge, Split, DelRow, DelCol, DelTable] {
                    v.push(text_tool(a, false, t));
                }
            }
            3 => {
                v.push(text_tool(Spelling, self.spell_on, true));
                v.push(text_tool(Track, self.ed.doc.set.track_changes, true));
                v.push(text_tool(Markup, self.eng.markup(), true));
                v.push(sep());
                for a in [Accept, Reject, AcceptAll, RejectAll] {
                    v.push(text_tool(a, false, true));
                }
                v.push(sep());
                v.push(text_tool(Comment, false, true));
                v.push(text_tool(Review, self.panel == Some(Panel::Review) && self.core.window.show_context, true));
            }
            _ => {
                v.push(text_tool(ZoomOut, false, true));
                v.push(text_tool(ZoomReset, self.zoom == 1.0, true));
                v.push(text_tool(ZoomIn, false, true));
                v.push(sep());
                v.push(text_tool(Review, self.panel == Some(Panel::Review) && self.core.window.show_context, true));
                v.push(text_tool(Info, self.panel == Some(Panel::Info) && self.core.window.show_context, true));
            }
        }
        v
    }

    /// The 28 px status bar: page X of Y, words, language, track changes, zoom.
    pub(super) fn status_bar(&self) -> Element<'_, Message> {
        let (words, _) = self.ed.doc.word_count();
        let page = self.layout.caret(&self.ed.sel.focus).map(|c| c.0).unwrap_or_else(|| self.current_page());
        let where_ = match self.ed.doc.stories.get(self.story).map(|s| s.kind) {
            Some(StoryKind::Header) => "Editing header (Esc to leave)",
            Some(StoryKind::Footer) => "Editing footer (Esc to leave)",
            _ => "",
        };
        let sel_words = if self.ed.sel.is_empty() { String::new() } else { format!(" ({} selected)", self.ed.selected_text().split_whitespace().count()) };
        let meta = |s: String| text(s).size(style::FS_META).class(cosmic::theme::Text::Color(style::TEXT_3));
        // 44 px targets (DESIGN §4): the status bar is as tall as one.
        let small = |s: String, m: Message| button::custom(container(meta(s)).center(Length::Fill)).height(Length::Fill).width(Length::Shrink).padding([0, 14]).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(m);
        let row = widget::Row::new()
            .spacing(16)
            .padding([0, 12])
            .height(Length::Fixed(style::TARGET))
            .align_y(Alignment::Center)
            .push(meta(format!("Page {} of {}", page + 1, self.layout.pages.len().max(1))))
            .push(meta(format!("{words} words{sel_words}")))
            .push(meta(self.caret_lang()))
            .push(small(format!("Track changes: {}", if self.ed.doc.set.track_changes { "on" } else { "off" }), Message::Act(Action::Track)))
            .push(meta(where_.into()))
            .push(meta(self.status.clone()).width(Length::Fill))
            .push(small("−".into(), Message::Act(Action::ZoomOut)))
            .push(small(format!("{:.0} %", self.zoom * 100.0), Message::Act(Action::ZoomReset)))
            .push(small("+".into(), Message::Act(Action::ZoomIn)));
        widget::Column::new().push(container(widget::space::horizontal().height(Length::Fixed(1.0))).width(Length::Fill).class(style::surface(style::LINE, 0.0, None))).push(container(row).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None))).into()
    }

    /// The 340 px right side panel, when one is open.
    pub(super) fn side_panel(&self) -> Option<Element<'_, Message>> {
        if !self.core.window.show_context {
            return None;
        }
        let (title, content) = match self.panel? {
            Panel::Iskra => ("Iskra", self.iskra_panel()),
            Panel::Find => ("Find and replace", self.find_panel()),
            Panel::Review => ("Comments and changes", self.review_panel()),
            Panel::Page => ("Page setup", self.page_panel()),
            Panel::Info => ("Properties", self.info_panel()),
        };
        let head = widget::Row::new()
            .align_y(Alignment::Center)
            .push(text(title).size(style::FS_PANEL_TITLE).width(Length::Fill))
            .push(tooltip(button::custom(style::icon(style::CLOSE)).padding(13).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Panel(None)), text::body("Close panel   Esc"), tooltip::Position::Bottom));
        let col = widget::Column::new().spacing(16).padding([16, 20]).push(head).push(widget::scrollable(content).height(Length::Fill));
        let panel = container(col).width(Length::Fixed(style::SIDE_PANEL)).height(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None));
        let line = container(widget::space::vertical().width(Length::Fixed(1.0))).height(Length::Fill).class(style::surface(style::LINE, 0.0, None));
        Some(widget::Row::new().push(line).push(panel).into())
    }

    /// Iskra's AI: chips for the selection (or the paragraph at the caret), and the ask field.
    fn iskra_panel(&self) -> Element<'_, Message> {
        let target = if self.ed.sel.is_empty() { "the paragraph at the caret" } else { "the selected text" };
        let chips: Vec<Element<'_, Message>> = (0..AI_CHIPS.len() as u8)
            .map(|i| button::custom(text(AI_CHIPS[i as usize]).size(style::FS_CONTROL)).padding([13, 16]).class(style::class(style::Kind::Ai, style::R_CHIP)).on_press(Message::Act(Action::Ai(i))).into())
            .collect();
        let mut col = widget::Column::new()
            .spacing(16)
            .push(text(format!("Works on {target}.")).size(style::FS_META).class(cosmic::theme::Text::Color(style::TEXT_3)))
            .push(widget::flex_row(chips).spacing(8));
        let card = |t: String| container(text(t).size(style::FS_BODY)).padding(12).width(Length::Fill).class(style::surface(style::TINT, style::R_CARD, Some(style::TINT_LINE)));
        if self.ai_busy {
            col = col.push(card("Thinking…".into()));
        }
        match &self.ai_reply {
            Some(Ok(t)) => {
                col = col.push(card(t.clone()));
                if self.ai_sel.as_ref().is_some_and(|(g, _)| *g == self.ed.generation) {
                    col = col.push(button::custom(container(text("Replace").size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center)).height(Length::Fixed(style::TARGET)).padding([0, 16]).class(style::class(style::Kind::Ai, style::R_BUTTON)).on_press(Message::AiReplace));
                }
            }
            Some(Err(e)) => col = col.push(text(e.clone()).size(style::FS_BODY).class(cosmic::theme::Text::Color(style::DANGER))),
            None => {}
        }
        col.push(
            text_input("Ask Iskra about this document", &self.ai_text)
                .id(widget::Id::new("ask"))
                .leading_icon(container(spark()).padding([0, 0, 0, 12]).into())
                .padding([13, 12])
                .style(style::input(true))
                .on_input(Message::AiText)
                .on_submit(|_| Message::AiSend),
        )
        .into()
    }

    /// What an AI request works on: the selection, or the paragraph at the caret.
    fn ai_target(&self) -> (Sel, String) {
        if self.ed.sel.is_empty() {
            let path = self.ed.sel.focus.path.clone();
            let p = self.ed.para(&self.ed.sel.focus);
            (Sel { anchor: Pos { path: path.clone(), off: 0 }, focus: Pos { path, off: p.text.len() } }, p.plain())
        } else {
            (self.ed.sel.clone(), self.ed.selected_text())
        }
    }

    /// Asks Iskra through iskra-agent (its ai_ask tool holds the key and makes the HTTPS call).
    /// A chip works on the selection or paragraph and offers to replace it; a typed question
    /// gets the document as context.
    pub(super) fn ask(&mut self, prompt: String) -> Task<Message> {
        self.panel = Some(Panel::Iskra);
        self.core.window.show_context = true;
        let prompt = prompt.trim().to_string();
        if prompt.is_empty() {
            return widget::text_input::focus(widget::Id::new("ask"));
        }
        let (sel, target) = self.ai_target();
        let chip = AI_CHIPS.contains(&prompt.as_str());
        let (full, text) = if chip {
            self.ai_sel = Some((self.ed.generation, sel));
            (format!("{prompt}: the text below, in its own language. Reply with the new text only, as plain text."), target)
        } else {
            self.ai_sel = None;
            let doc: String = self.ed.doc.paras(0).iter().map(|(_, p)| p.plain()).collect::<Vec<_>>().join("\n").chars().take(100_000).collect();
            (format!("{prompt}\n\nThe user is writing the document below in Iskra Writer. The part they have selected or are at:\n{target}\n\nAnswer briefly, as plain text."), doc)
        };
        self.ai_reply = None;
        self.ai_busy = true;
        cosmic::task::future(async move { Message::AiReply(ipc::blocking(move || ai::ask(&full, Some(&text), &[], false).map(|a| a.text)).await) })
    }

    pub(super) fn ai_done(&mut self, r: Result<String, String>) {
        self.ai_busy = false;
        if let Some(w) = self.ai_waiting.take() {
            w.reply(r.clone().map(|t| json!(t)));
        }
        self.ai_reply = Some(r);
    }

    /// Puts the answer in place of the text it was asked about, if that text is unchanged.
    pub(super) fn ai_replace(&mut self) -> Task<Message> {
        if let (Some((generation, sel)), Some(Ok(t))) = (self.ai_sel.take(), self.ai_reply.clone()) {
            if generation == self.ed.generation {
                self.ed.sel = sel;
                self.ed.insert_text(t.trim());
                return self.after_edit();
            }
        }
        Task::none()
    }

    /// One call on the agent socket.
    pub(super) fn agent(&mut self, r: ipc::Req) -> Task<Message> {
        match r.tool.as_str() {
            "writer_state" => {
                let (words, chars) = self.ed.doc.word_count();
                let page = self.layout.caret(&self.ed.sel.focus).map(|c| c.0).unwrap_or_else(|| self.current_page());
                let sel: String = self.ed.selected_text().chars().take(4000).collect();
                r.reply(Ok(json!({
                    "document": self.doc_name(),
                    "path": self.path.as_ref().map(|p| p.display().to_string()),
                    "state": self.save_state(),
                    "page": page + 1,
                    "pages": self.layout.pages.len(),
                    "words": words,
                    "characters": chars,
                    "language": self.caret_lang(),
                    "track_changes": self.ed.doc.set.track_changes,
                    "tab": TABS[self.tab as usize],
                    "panel": self.panel.filter(|_| self.core.window.show_context).map(|p| format!("{p:?}")),
                    "selection": sel,
                    "zoom": self.zoom,
                })));
            }
            "writer_actions" => r.reply(Ok(json!(actions().map(|(_, l)| l).collect::<Vec<_>>()))),
            "writer_action" => {
                let name = r.str("action").unwrap_or("");
                match by_label(name) {
                    Some(a) => {
                        r.reply(Ok(json!({"done": label(a)})));
                        return self.act(a);
                    }
                    None => r.reply(Err(format!("no action “{name}”: see writer_actions"))),
                }
            }
            "writer_ask" => {
                let prompt = r.str("prompt").unwrap_or("").to_string();
                if prompt.trim().is_empty() {
                    r.reply(Err("give a prompt".into()));
                } else {
                    // Answered when Iskra's reply comes (ai_done).
                    self.ai_waiting = Some(r);
                    return self.ask(prompt);
                }
            }
            "writer_open" => match r.str("path") {
                Some(p) => {
                    r.reply(Ok(json!({"opening": p})));
                    return self.guard(Then::OpenPath(ipc::expand(p)));
                }
                None => r.reply(Err("give path".into())),
            },
            t => r.reply(Err(format!("unknown tool {t}"))),
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_unique_and_found() {
        let mut seen = std::collections::HashSet::new();
        for (a, l) in actions() {
            assert!(seen.insert(l.to_lowercase()), "label {l} twice");
            assert_eq!(by_label(l), Some(a));
        }
        assert_eq!(by_label("  rewrite   CLEARER "), Some(Action::Ai(0)));
        assert_eq!(by_label("Insert"), Some(Action::Tab(1)));
    }
}
