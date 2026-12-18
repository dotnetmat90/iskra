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
        (WrapText(0), "Wrap: in line with text"),
        (WrapText(1), "Wrap: square"),
        (WrapText(2), "Wrap: tight"),
        (WrapText(3), "Wrap: top and bottom"),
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
        (Ruler, "Ruler"),
        (TextBox, "Text box"),
        (Rectangle, "Rectangle"),
        (Ellipse, "Ellipse"),
        (Accept, "Accept"),
        (Reject, "Reject"),
        (AcceptAll, "Accept all"),
        (RejectAll, "Reject all"),
        (Review, "Comments and changes"),
        (AskIskra, "Ask Iskra"),
        (Share, "Share"),
        (Templates, "New from template"),
        (SaveTemplate, "Save as template"),
        (FormatPainter, "Format painter"),
        (ChangeCase, "Change case"),
        (LineSpace, "Line spacing"),
        (Symbol, "Symbol"),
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

// Lucide "square", "circle" and a text box (ISC), in the kit's outline style.
macro_rules! outline {
    ($name:ident, $body:literal) => {
        const $name: &str = concat!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"##, $body, "</svg>");
    };
}
outline!(SQUARE, r#"<rect width="18" height="18" x="3" y="3" rx="2"/>"#);
outline!(CIRCLE, r#"<circle cx="12" cy="12" r="10"/>"#);
outline!(WRAP_INLINE, r#"<path d="M3 6h18"/><rect width="6" height="6" x="9" y="9" rx="1"/><path d="M3 18h18"/>"#);
outline!(WRAP_SQUARE, r#"<rect width="8" height="8" x="13" y="8" rx="1"/><path d="M3 6h18"/><path d="M3 10h8"/><path d="M3 14h8"/><path d="M3 18h18"/>"#);
outline!(WRAP_TIGHT, r#"<circle cx="16" cy="12" r="4"/><path d="M3 6h18"/><path d="M3 10h9"/><path d="M3 14h9"/><path d="M3 18h18"/>"#);
outline!(WRAP_TOP_BOTTOM, r#"<path d="M3 5h18"/><path d="M3 8h18"/><rect width="6" height="4" x="9" y="10" rx="1"/><path d="M3 16h18"/><path d="M3 19h18"/>"#);
outline!(BOX_TEXT, r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M8 8h8"/><path d="M12 8v8"/>"#);

/// Lucide "sparkle" (ISC), in the ember tint: the spark that marks Iskra's AI.
const SPARK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#FFD2B3" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z"/></svg>"##;

fn spark<'a>() -> Element<'a, Message> {
    widget::icon::icon(widget::icon::from_svg_bytes(SPARK)).size(18).into()
}

fn tool_tip<'a>(content: impl Into<Element<'a, Message>>, a: Action, keys: &str) -> Element<'a, Message> {
    let t = if keys.is_empty() { tr(label(a)).to_string() } else { format!("{}   {keys}", tr(label(a))) };
    tooltip(content, text::body(t), tooltip::Position::Bottom).into()
}

/// A 44 px icon tool.
fn icon_tool<'a>(svg: &'static str, a: Action, on: bool, keys: &str) -> Element<'a, Message> {
    icon_tool_if(svg, a, on, keys, true)
}

/// An icon tool that does nothing (and is not pressable) while `enabled` is false.
fn icon_tool_if<'a>(svg: &'static str, a: Action, on: bool, keys: &str, enabled: bool) -> Element<'a, Message> {
    tool_tip(button::custom(style::icon(svg).size(20)).padding(12).class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON)).on_press_maybe(enabled.then_some(Message::Act(a))), a, keys)
}

/// A 44 px tool showing a letter (B, I, list marks).
fn letter_tool<'a>(l: &'static str, a: Action, on: bool, keys: &str, font: cosmic::iced::Font) -> Element<'a, Message> {
    let t = text(l).font(font).size(16).width(Length::Fixed(20.0)).height(Length::Fixed(20.0)).align_x(Alignment::Center).align_y(Alignment::Center);
    tool_tip(button::custom(t).padding(12).class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON)).on_press(Message::Act(a)), a, keys)
}

/// A 44 px labelled tool; sized by its label, so longer Polish labels fit.
fn text_tool<'a>(a: Action, on: bool, enabled: bool) -> Element<'a, Message> {
    let t = container(text(tr(label(a))).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center);
    button::custom(t).height(Length::Fixed(style::TARGET)).padding([0, 14]).class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON)).on_press_maybe(enabled.then_some(Message::Act(a))).into()
}

/// A large ribbon button: the icon over the label (Word's "Paste", "Table"…), two rows tall.
fn big<'a>(svg: &'static str, a: Action, on: bool, enabled: bool) -> Element<'a, Message> {
    let col = widget::Column::new().spacing(6).align_x(Alignment::Center).push(style::icon(svg).size(24)).push(text(tr(label(a))).size(style::FS_CONTROL).align_x(Alignment::Center));
    button::custom(container(col).center_y(Length::Fill))
        .height(Length::Fixed(2.0 * style::TARGET + 4.0))
        .padding([0, 10])
        .class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON))
        .on_press_maybe(enabled.then_some(Message::Act(a)))
        .into()
}

/// A small ribbon button: icon and label in one 44 px row.
fn small<'a>(svg: &'static str, a: Action, on: bool, enabled: bool) -> Element<'a, Message> {
    let row = widget::Row::new().spacing(8).align_y(Alignment::Center).push(style::icon(svg).size(18)).push(text(tr(label(a))).size(style::FS_CONTROL));
    button::custom(container(row).height(Length::Fill).align_y(Alignment::Center))
        .height(Length::Fixed(style::TARGET))
        .padding([0, 12])
        .class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON))
        .on_press_maybe(enabled.then_some(Message::Act(a)))
        .into()
}

fn row<'a>(items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    widget::Row::with_children(items).spacing(2).align_y(Alignment::Center).into()
}

/// Two 44 px rows, one over the other.
fn rows<'a>(top: Vec<Element<'a, Message>>, bottom: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let r = |v: Vec<Element<'a, Message>>| widget::Row::with_children(v).spacing(2).height(Length::Fixed(style::TARGET)).align_y(Alignment::Center);
    widget::Column::new().spacing(4).push(r(top)).push(r(bottom)).into()
}

/// A ribbon group: its tools, its name under them, a hairline after it.
fn group<'a>(name: &'static str, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let col = widget::Column::new()
        .align_x(Alignment::Center)
        .spacing(2)
        .push(container(content).height(Length::Fixed(2.0 * style::TARGET + 4.0)).align_y(Alignment::Center))
        .push(text(name).size(style::FS_META).class(cosmic::theme::Text::Color(style::TEXT_3)));
    widget::Row::new().push(container(col).padding([0, 6])).push(container(widget::space::vertical().width(Length::Fixed(1.0))).height(Length::Fixed(96.0)).class(style::surface(style::LINE, 0.0, None))).into()
}

fn lang_name(tag: &str) -> String {
    let names = [("pl", "Polish"), ("en-GB", "English (UK)"), ("en", "English (US)"), ("de", "German"), ("fr", "French"), ("es", "Spanish"), ("cs", "Czech"), ("sk", "Slovak"), ("uk", "Ukrainian"), ("ru", "Russian"), ("it", "Italian")];
    names.iter().find(|(p, _)| tag.starts_with(p)).map_or_else(|| tag.to_string(), |(_, n)| tr(n).to_string())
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
            .push(text(tr(self.save_state())).size(style::FS_META).class(cosmic::theme::Text::Color(style::TEXT_3)))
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
        let ask = button::custom(container(widget::Row::new().spacing(8).align_y(Alignment::Center).push(spark()).push(text(tr(label(Action::AskIskra))).size(style::FS_CONTROL))).height(Length::Fill).align_y(Alignment::Center))
            .height(Length::Fixed(style::TARGET))
            .padding([0, 16])
            .class(style::class(style::Kind::Ai, style::R_BUTTON))
            .on_press(Message::Act(Action::AskIskra));
        let share = widget::popover(button::custom(container(text(tr(label(Action::Share))).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center)).height(Length::Fixed(style::TARGET)).padding([0, 16]).class(style::class(style::Kind::Secondary, style::R_BUTTON)).on_press(Message::Act(Action::Share)));
        let share = if self.pop == Some(Pop::Share) { share.popup(self.share_menu()).on_close(Message::Pop(None)) } else { share };
        let top = widget::Row::new()
            .spacing(8)
            .padding([4, 8])
            .align_y(Alignment::Center)
            .push(tabs)
            .push(widget::space::horizontal())
            .push(tool_tip(ask, Action::AskIskra, "Ctrl+Shift+I"))
            .push(share);
        // Scrolls sideways only in narrow windows; the padding keeps its bar off the group names.
        let tools = widget::scrollable::horizontal(container(widget::Row::with_children(self.tools()).spacing(4).align_y(Alignment::Center)).padding([0, 0, 10, 0]));
        let col = widget::Column::new().push(top).push(container(tools).padding([0, 8, 4, 8]).width(Length::Fill));
        container(col).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None)).into()
    }

    fn share_menu(&self) -> Element<'_, Message> {
        let item = |a: Action| -> Element<'_, Message> { button::custom(container(text(tr(label(a))).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center)).width(Length::Fixed(220.0)).height(Length::Fixed(style::TARGET)).padding([0, 12]).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Act(a)).into() };
        let col = widget::Column::new().spacing(2).padding(8).push(item(Action::ExportPdf)).push(item(Action::ExportMd)).push(item(Action::ExportTxt)).push(item(Action::SaveAs));
        container(col).class(style::surface(style::SURFACE_2, style::R_CARD, Some(style::LINE))).into()
    }

    /// The tools of the selected tab, in Word's groups: each group is two 44 px rows (or one
    /// large button) over its name.
    fn tools(&self) -> Vec<Element<'_, Message>> {
        use Action::*;
        let mut v: Vec<Element<'_, Message>> = Vec::new();
        let panel_on = |p: Panel| self.panel == Some(p) && self.core.window.show_context;
        let in_table = self.ed.table_at().is_some();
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
                let color_pop = widget::popover(tooltip(button::custom(a).padding(12).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Pop(Some(Pop::Color))), text::body(tr("Text colour")), tooltip::Position::Bottom));
                let color_pop = if self.pop == Some(Pop::Color) { color_pop.popup(self.palette(false)).on_close(Message::Pop(None)) } else { color_pop };
                let hl = widget::popover(tooltip(button::custom(style::icon(style::HIGHLIGHT).size(20)).padding(12).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Pop(Some(Pop::Highlight))), text::body(tr("Highlight")), tooltip::Position::Bottom));
                let hl = if self.pop == Some(Pop::Highlight) { hl.popup(self.palette(true)).on_close(Message::Pop(None)) } else { hl };
                let spacing = widget::popover(icon_tool(style::LINE_SPACING, LineSpace, false, ""));
                let spacing = if self.pop == Some(Pop::Spacing) { spacing.popup(self.spacing_menu(pp.line)).on_close(Message::Pop(None)) } else { spacing };

                v.push(group(tr("Clipboard"), row(vec![
                    big(style::PASTE, Paste, false, true),
                    rows(vec![icon_tool(style::SCISSORS, Cut, false, "Ctrl+X"), icon_tool(style::COPY, Copy, false, "Ctrl+C")], vec![icon_tool(style::PAINTBRUSH, FormatPainter, self.painter.is_some(), ""), icon_tool(style::UNDO, Undo, false, "Ctrl+Z")]),
                ])));
                v.push(group(tr("Font"), rows(
                    vec![
                        widget::dropdown(fonts, font_sel, Message::Font).width(Length::Fixed(150.0)).into(),
                        widget::dropdown(sizes, size_sel, Message::Size).width(Length::Fixed(68.0)).into(),
                        icon_tool(style::CASE, ChangeCase, false, ""),
                        icon_tool(style::CLEAR_FORMAT, ClearFormat, false, ""),
                    ],
                    vec![
                        letter_tool("B", Bold, cp.bold == Some(true), "Ctrl+B", bold),
                        letter_tool("I", Italic, cp.italic == Some(true), "Ctrl+I", italic),
                        icon_tool(style::UNDERLINE, Underline, cp.underline == Some(true), "Ctrl+U"),
                        icon_tool(style::STRIKE, Strike, cp.strike == Some(true), ""),
                        icon_tool(style::SUBSCRIPT, Sub, cp.valign == Some(-1), "Ctrl+="),
                        icon_tool(style::SUPERSCRIPT, Super, cp.valign == Some(1), "Ctrl+Shift++"),
                        color_pop.into(),
                        hl.into(),
                    ],
                )));
                v.push(group(tr("Paragraph"), rows(
                    vec![
                        icon_tool(style::LIST, Bullets, listed == Some(true), "Ctrl+Shift+L"),
                        icon_tool(style::LIST_ORDERED, Numbers, listed == Some(false), ""),
                        icon_tool(style::OUTDENT, Outdent, false, ""),
                        icon_tool(style::INDENT, Indent, false, ""),
                        spacing.into(),
                    ],
                    vec![
                        icon_tool(style::ALIGN_LEFT, Left, al == Align::Left, "Ctrl+L"),
                        icon_tool(style::ALIGN_CENTER, Center, al == Align::Center, "Ctrl+E"),
                        icon_tool(style::ALIGN_RIGHT, Right, al == Align::Right, "Ctrl+R"),
                        icon_tool(style::JUSTIFY, Justify, al == Align::Justify, "Ctrl+J"),
                    ],
                )));
                // The style gallery: the first quick styles drawn in their own look, then all styles.
                let tiles: Vec<Element<'_, Message>> = self.styles.iter().enumerate().take(3).map(|(i, (id, name))| self.style_tile(i, id, name, style_sel == Some(i))).collect();
                v.push(group(tr("Styles"), rows(tiles, vec![widget::dropdown(style_names, style_sel, Message::Style).width(Length::Fixed(280.0)).into()])));
                v.push(group(tr("Editing"), rows(vec![small(style::SEARCH, Find, false, true)], vec![small(style::REPLACE, Replace, false, true)])));
            }
            1 => {
                v.push(group(tr("Pages"), row(vec![big(style::PAGE_BREAK, PageBreak, false, true), big(style::TEMPLATE, Templates, false, true)])));
                v.push(group(tr("Tables"), big(style::TABLE, InsertTable, false, true)));
                v.push(group(tr("Illustrations"), row(vec![big(style::IMAGE, InsertImage, false, true), big(BOX_TEXT, TextBox, false, true), big(SQUARE, Rectangle, false, true), big(CIRCLE, Ellipse, false, true)])));
                // Wrapping applies to the picture at the caret (or selected); inactive without one.
                let wrap = self.ed.image_at().map(|(_, i)| i.float.map(|f| f.wrap));
                let wrap_on = |n: u8| match (wrap, n) {
                    (Some(None), 0) | (Some(Some(Wrap::Square)), 1) | (Some(Some(Wrap::Tight)), 2) | (Some(Some(Wrap::TopBottom)), 3) => true,
                    _ => false,
                };
                v.push(group(tr("Wrap text"), row(vec![
                    icon_tool_if(WRAP_INLINE, WrapText(0), wrap_on(0), "", wrap.is_some()),
                    icon_tool_if(WRAP_SQUARE, WrapText(1), wrap_on(1), "", wrap.is_some()),
                    icon_tool_if(WRAP_TIGHT, WrapText(2), wrap_on(2), "", wrap.is_some()),
                    icon_tool_if(WRAP_TOP_BOTTOM, WrapText(3), wrap_on(3), "", wrap.is_some()),
                ])));
                v.push(group(tr("Links"), row(vec![big(style::LINK, Link, false, true), big(style::BOOKMARK, CrossRef, false, true)])));
                v.push(group(tr("Comments"), big(style::COMMENT, Comment, false, true)));
                v.push(group(tr("Header & footer"), row(vec![
                    rows(vec![small(style::PANEL_TOP, Header, false, true)], vec![small(style::PANEL_BOTTOM, Footer, false, true)]),
                    rows(vec![small(style::HASH, PageNum, false, true)], vec![small(style::SIGMA, PageCount, false, true)]),
                ])));
                v.push(group(tr("References"), row(vec![
                    big(style::OUTLINE, Toc, false, true),
                    rows(vec![small(style::FOOTNOTE, Footnote, false, true)], vec![small(style::FILE_TEXT, Endnote, false, true)]),
                ])));
                let sym = widget::popover(big(style::OMEGA, Symbol, false, true));
                let sym = if self.pop == Some(Pop::Symbol) { sym.popup(self.symbols()).on_close(Message::Pop(None)) } else { sym };
                v.push(group(tr("Symbols"), sym));
            }
            2 => {
                v.push(group(tr("Page"), big(style::RULER, PageSetup, panel_on(Panel::Page), true)));
                v.push(group(tr("Breaks"), rows(vec![small(style::PAGE_BREAK, PageBreak, false, true)], vec![small(style::SECTION, SectionBreak(false), false, true)])));
                let spacing = widget::popover(small(style::LINE_SPACING, LineSpace, false, true));
                let spacing = if self.pop == Some(Pop::Spacing) { spacing.popup(self.spacing_menu(self.ed.doc.resolve_para(self.ed.para(&self.ed.sel.focus)).0.line)).on_close(Message::Pop(None)) } else { spacing };
                v.push(group(tr("Paragraph"), row(vec![
                    rows(vec![small(style::OUTDENT, Outdent, false, true)], vec![small(style::INDENT, Indent, false, true)]),
                    rows(vec![spacing.into()], vec![small(style::SECTION, SectionBreak(true), false, true)]),
                ])));
                v.push(group(tr("Table"), row(vec![
                    rows(vec![small(style::ROW_ABOVE, RowAbove, false, in_table)], vec![small(style::ROW_BELOW, RowBelow, false, in_table)]),
                    rows(vec![small(style::COL_LEFT, ColLeft, false, in_table)], vec![small(style::COL_RIGHT, ColRight, false, in_table)]),
                    rows(vec![small(style::MERGE, Merge, false, in_table)], vec![small(style::SPLIT, Split, false, in_table)]),
                    rows(vec![small(style::TRASH, DelRow, false, in_table)], vec![small(style::TRASH, DelCol, false, in_table)]),
                    big(style::TRASH, DelTable, false, in_table),
                ])));
            }
            3 => {
                v.push(group(tr("Proofing"), big(style::SPELL, Spelling, self.spell_on, true)));
                v.push(group(tr("Comments"), row(vec![big(style::COMMENT, Comment, false, true), big(style::PANEL_RIGHT, Review, panel_on(Panel::Review), true)])));
                v.push(group(tr("Tracking"), row(vec![big(style::TRACK, Track, self.ed.doc.set.track_changes, true), big(style::EYE, Markup, self.eng.markup(), true)])));
                v.push(group(tr("Changes"), row(vec![
                    rows(vec![small(style::CHECK, Accept, false, true)], vec![small(style::CLOSE, Reject, false, true)]),
                    rows(vec![small(style::CHECK_ALL, AcceptAll, false, true)], vec![small(style::CIRCLE_X, RejectAll, false, true)]),
                ])));
            }
            _ => {
                v.push(group(tr("Zoom"), row(vec![big(style::ZOOM_OUT, ZoomOut, false, true), big(style::FIT, ZoomReset, self.zoom == 1.0, true), big(style::ZOOM_IN, ZoomIn, false, true)])));
                v.push(group(tr("Show"), row(vec![big(style::PANEL_RIGHT, Review, panel_on(Panel::Review), true), big(style::INFO, Info, panel_on(Panel::Info), true), big(style::RULER, Ruler, self.ruler, true)])));
            }
        }
        v
    }

    /// A style gallery tile: the style's name in its own font, weight and colour (sizes kept to the tile).
    fn style_tile<'a>(&self, i: usize, id: &str, name: &'a str, on: bool) -> Element<'a, Message> {
        let (_, c) = self.ed.doc.para_style(Some(id));
        let c = self.ed.doc.resolve_char(&c, &CharProps::default());
        let font = cosmic::iced::Font {
            weight: if c.bold == Some(true) { cosmic::iced::font::Weight::Bold } else { cosmic::iced::font::Weight::Normal },
            style: if c.italic == Some(true) { cosmic::iced::font::Style::Italic } else { cosmic::iced::font::Style::Normal },
            ..cosmic::iced::Font::DEFAULT
        };
        let t = text(name.to_string()).size(c.size.unwrap_or(11.0).clamp(12.0, 15.0)).font(font).class(cosmic::theme::Text::Color(c.color.filter(|c| *c != 0).map_or(style::INK, rgb)));
        let tile = container(t).padding([0, 10]).height(Length::Fill).width(Length::Fixed(92.0)).align_y(Alignment::Center).clip(true).class(style::surface(style::PAPER, style::R_SMALL, Some(if on { style::EMBER } else { style::LINE })));
        tooltip(button::custom(tile).padding(0).height(Length::Fixed(style::TARGET)).class(style::class(style::Kind::Quiet, style::R_SMALL)).on_press(Message::Style(i)), text::body(name.to_string()), tooltip::Position::Bottom).into()
    }

    fn spacing_menu(&self, cur: Option<LineSpacing>) -> Element<'_, Message> {
        let cur = match cur {
            Some(LineSpacing::Auto(v)) => v,
            _ => 1.0,
        };
        let mut col = widget::Column::new().spacing(2).padding(8);
        for v in [1.0f32, 1.15, 1.5, 2.0, 2.5, 3.0] {
            let on = (cur - v).abs() < 0.01;
            col = col.push(button::custom(container(text(format!("{v}")).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center)).width(Length::Fixed(120.0)).height(Length::Fixed(style::TARGET)).padding([0, 12]).class(style::class(if on { style::Kind::Selected } else { style::Kind::Quiet }, style::R_BUTTON)).on_press(Message::Spacing(v)));
        }
        container(col).class(style::surface(style::SURFACE_2, style::R_CARD, Some(style::LINE))).into()
    }

    /// Symbols Word users reach for most (Insert → Symbol).
    fn symbols(&self) -> Element<'_, Message> {
        const SYMS: &str = "©®™€£$¥§¶°±×÷≠≤≥≈∞–—…„”«»•·←→↑↓✓αβπΩµ½¼¾";
        let mut col = widget::Column::new().spacing(2).padding(8);
        let chars: Vec<char> = SYMS.chars().collect();
        for chunk in chars.chunks(8) {
            let mut r = widget::Row::new().spacing(2);
            for &c in chunk {
                r = r.push(button::custom(container(text(c.to_string()).size(16)).center(Length::Fill)).width(Length::Fixed(style::TARGET)).height(Length::Fixed(style::TARGET)).padding(0).class(style::class(style::Kind::Quiet, style::R_SMALL)).on_press(Message::InsertText(c.to_string())));
            }
            col = col.push(r);
        }
        container(col).class(style::surface(style::SURFACE_2, style::R_CARD, Some(style::LINE))).into()
    }

    /// File → New from template: Word's gallery, by category, with first-page previews.
    pub(super) fn template_gallery(&self, cat: usize) -> Element<'_, Message> {
        use crate::templates;
        let cats = templates::CATEGORIES;
        let mut nav = widget::Column::new().spacing(2).width(Length::Fixed(180.0));
        for (i, c) in cats.iter().chain(std::iter::once(&tr("My templates"))).enumerate() {
            nav = nav.push(style::row(text(if i < cats.len() { tr(c).to_string() } else { tr("My templates").to_string() }).size(style::FS_CONTROL), i == cat, Some(Message::TemplateCat(i))));
        }
        let card = |thumb: Option<&cosmic::widget::image::Handle>, name: String, msg: Message| -> Element<'_, Message> {
            let img: Element<'_, Message> = match thumb {
                Some(h) => cosmic::widget::image(h.clone()).width(Length::Fixed(150.0)).into(),
                None => container(style::icon(style::FILE_TEXT).size(40)).center(Length::Fill).width(Length::Fixed(150.0)).height(Length::Fixed(212.0)).class(style::surface(style::PAPER, 2.0, None)).into(),
            };
            let col = widget::Column::new().spacing(8).align_x(Alignment::Center).push(container(img).class(style::surface(style::PAPER, 2.0, Some(style::LINE)))).push(text(name).size(style::FS_CONTROL).width(Length::Fixed(150.0)).align_x(Alignment::Center));
            button::custom(col).padding(8).class(style::class(style::Kind::Row, style::R_CARD)).on_press(msg).into()
        };
        let mut cards: Vec<Element<'_, Message>> = Vec::new();
        if cat < cats.len() {
            for (i, t) in templates::all().iter().enumerate().filter(|(_, t)| t.category == cats[cat]) {
                cards.push(tooltip(card(self.thumbs.get(t.id), tr(t.name).to_string(), Message::Template(i)), text::body(tr(t.description)), tooltip::Position::Bottom).into());
            }
        } else {
            for (i, (name, p)) in templates::user().into_iter().enumerate() {
                cards.push(card(self.thumbs.get(&p.display().to_string()), name, Message::UserTemplate(i)));
            }
        }
        let body: Element<'_, Message> = if cards.is_empty() {
            widget::Column::new()
                .spacing(8)
                .push(style::title(tr("No templates of your own yet")))
                .push(style::meta(trf("Save a document with File › Save as template; it appears here (from {}). Word .dotx files there show up too.", &[&templates::user_dir().display().to_string()])))
                .into()
        } else {
            widget::scrollable(widget::flex_row(cards).spacing(12).row_spacing(12)).height(Length::Fill).into()
        };
        let head = widget::Row::new()
            .align_y(Alignment::Center)
            .push(text(tr("New document")).size(style::FS_PANEL_TITLE).font(style::HEADING))
            .push(widget::space::horizontal())
            .push(tooltip(button::custom(style::icon(style::CLOSE)).padding(13).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::DialogCancel), text::body(tr("Close   Esc")), tooltip::Position::Bottom));
        let main = widget::Row::new().spacing(20).push(nav).push(style::hairline(true)).push(body);
        container(widget::Column::new().spacing(16).push(head).push(main))
            .padding(24)
            .width(Length::Fixed(960.0))
            .height(Length::Fixed(640.0))
            .class(style::surface(style::SURFACE_1, style::R_PANEL, Some(style::LINE)))
            .into()
    }

    /// The 28 px status bar: page X of Y, words, language, track changes, zoom.
    pub(super) fn status_bar(&self) -> Element<'_, Message> {
        let (words, _) = self.ed.doc.word_count();
        let page = self.layout.caret(&self.ed.sel.focus).map(|c| c.0).unwrap_or_else(|| self.current_page());
        let where_ = match self.ed.doc.stories.get(self.story).map(|s| s.kind) {
            Some(StoryKind::Header) => tr("Editing header (Esc to leave)"),
            Some(StoryKind::Footer) => tr("Editing footer (Esc to leave)"),
            Some(StoryKind::TextBox) => tr("Editing text box (Esc to leave)"),
            _ => "",
        };
        let sel_words = if self.ed.sel.is_empty() { 0 } else { self.ed.selected_text().split_whitespace().count() };
        let meta = |s: String| text(s).size(style::FS_META).class(cosmic::theme::Text::Color(style::TEXT_3));
        // 44 px targets (DESIGN §4): the status bar is as tall as one.
        let small = |s: String, m: Message| button::custom(container(meta(s)).center(Length::Fill)).height(Length::Fill).width(Length::Shrink).padding([0, 14]).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(m);
        let row = widget::Row::new()
            .spacing(16)
            .padding([0, 12])
            .height(Length::Fixed(style::TARGET))
            .align_y(Alignment::Center)
            .push(meta(trf("Page {} of {}", &[&(page + 1).to_string(), &self.layout.pages.len().max(1).to_string()])))
            .push(meta(if sel_words == 0 { trf("{} words", &[&words.to_string()]) } else { trf("{} words ({} selected)", &[&words.to_string(), &sel_words.to_string()]) }))
            .push(meta(self.caret_lang()))
            .push(small(tr(if self.ed.doc.set.track_changes { "Track changes: on" } else { "Track changes: off" }).to_string(), Message::Act(Action::Track)))
            .push(meta(where_.into()))
            .push(meta(self.status.clone()).width(Length::Fill))
            .push(small("−".into(), Message::Act(Action::ZoomOut)))
            .push(small(format!("{:.0} %", self.zoom * 100.0), Message::Act(Action::ZoomReset)))
            .push(small("+".into(), Message::Act(Action::ZoomIn)));
        widget::Column::new().push(container(widget::space::horizontal().height(Length::Fixed(1.0))).width(Length::Fill).class(style::surface(style::LINE, 0.0, None))).push(container(row).width(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None))).into()
    }

    /// The ruler above the pages, for the paragraph at the caret and the page it is on.
    pub(super) fn ruler(&self) -> Option<Element<'_, Message>> {
        if !self.ruler || self.layout.pages.is_empty() {
            return None;
        }
        let page = self.layout.caret(&self.ed.sel.focus).map(|c| c.0).unwrap_or_else(|| self.current_page()).min(self.layout.pages.len() - 1);
        let s = &self.layout.pages[page].setup;
        let pp = self.ed.doc.resolve_para(self.ed.para(&self.ed.sel.focus)).0;
        let r = ruler::Ruler {
            page_w: s.width,
            margin_l: s.margin[3],
            margin_r: s.margin[1],
            zoom: self.zoom,
            ind: ruler::Indents { left: pp.indent_left.unwrap_or(0.0), first: pp.indent_first.unwrap_or(0.0), right: pp.indent_right.unwrap_or(0.0) },
            tabs: pp.tabs.unwrap_or_default(),
            on_edit: Box::new(Message::Ruler),
        };
        Some(widget::Row::new().push(Element::from(r)).into())
    }

    /// The 340 px right side panel, when one is open.
    pub(super) fn side_panel(&self) -> Option<Element<'_, Message>> {
        if !self.core.window.show_context {
            return None;
        }
        let (title, content) = match self.panel? {
            Panel::Iskra => (tr("Iskra"), self.iskra_panel()),
            Panel::Find => (tr("Find and replace"), self.find_panel()),
            Panel::Review => (tr("Comments and changes"), self.review_panel()),
            Panel::Page => (tr("Page setup"), self.page_panel()),
            Panel::Info => (tr("Properties"), self.info_panel()),
        };
        let head = widget::Row::new()
            .align_y(Alignment::Center)
            .push(text(title).size(style::FS_PANEL_TITLE).width(Length::Fill))
            .push(tooltip(button::custom(style::icon(style::CLOSE)).padding(13).class(style::class(style::Kind::Quiet, style::R_BUTTON)).on_press(Message::Panel(None)), text::body(tr("Close panel   Esc")), tooltip::Position::Bottom));
        let col = widget::Column::new().spacing(16).padding([16, 20]).push(head).push(widget::scrollable(content).height(Length::Fill));
        let panel = container(col).width(Length::Fixed(style::SIDE_PANEL)).height(Length::Fill).class(style::surface(style::SURFACE_1, 0.0, None));
        let line = container(widget::space::vertical().width(Length::Fixed(1.0))).height(Length::Fill).class(style::surface(style::LINE, 0.0, None));
        Some(widget::Row::new().push(line).push(panel).into())
    }

    /// Iskra's AI: chips for the selection (or the paragraph at the caret), and the ask field.
    fn iskra_panel(&self) -> Element<'_, Message> {
        let target = if self.ed.sel.is_empty() { tr("the paragraph at the caret") } else { tr("the selected text") };
        let chips: Vec<Element<'_, Message>> = (0..AI_CHIPS.len() as u8)
            .map(|i| button::custom(text(tr(AI_CHIPS[i as usize])).size(style::FS_CONTROL)).padding([13, 16]).class(style::class(style::Kind::Ai, style::R_CHIP)).on_press(Message::Act(Action::Ai(i))).into())
            .collect();
        let mut col = widget::Column::new()
            .spacing(16)
            .push(text(trf("Works on {}.", &[target])).size(style::FS_META).class(cosmic::theme::Text::Color(style::TEXT_3)))
            .push(widget::flex_row(chips).spacing(8));
        let card = |t: String| container(text(t).size(style::FS_BODY)).padding(12).width(Length::Fill).class(style::surface(style::TINT, style::R_CARD, Some(style::TINT_LINE)));
        if self.ai_busy {
            col = col.push(card(tr("Thinking…").into()));
        }
        match &self.ai_reply {
            Some(Ok(t)) => {
                col = col.push(card(t.clone()));
                if self.ai_sel.as_ref().is_some_and(|(g, _)| *g == self.ed.generation) {
                    col = col.push(button::custom(container(text(tr("Replace")).size(style::FS_CONTROL)).height(Length::Fill).align_y(Alignment::Center)).height(Length::Fixed(style::TARGET)).padding([0, 16]).class(style::class(style::Kind::Ai, style::R_BUTTON)).on_press(Message::AiReplace));
                }
            }
            Some(Err(e)) => col = col.push(text(e.clone()).size(style::FS_BODY).class(cosmic::theme::Text::Color(style::DANGER))),
            None => {}
        }
        col.push(
            text_input(tr("Ask Iskra about this document"), &self.ai_text)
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
