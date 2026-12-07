//! Built-in templates (File → New) and the user's own in `~/Templates/Iskra`.
//!
//! All of our own design (no Microsoft template content). Placeholders are in [square brackets];
//! fonts are ones the Iskra image ships: Carlito, Caladea, Liberation Serif/Sans, Inter.

use crate::doc::*;
use std::path::PathBuf;

pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub build: fn() -> Document,
}

pub const CATEGORIES: &[&str] = &["Blank", "Letters", "CV", "Reports", "Business", "School", "Design"];

static ALL: &[Template] = &[
    Template { id: "blank", name: "Blank document", category: "Blank", description: "An empty A4 page.", build: Document::new },
    Template { id: "letter", name: "Letter (formal)", category: "Letters", description: "A formal business letter with sender, recipient and subject line.", build: letter },
    Template { id: "cover-letter", name: "Cover letter", category: "Letters", description: "A job application letter with a name banner and contact line.", build: cover_letter },
    Template { id: "cv-modern", name: "CV — modern", category: "CV", description: "Two-column CV with a tinted sidebar for contact details and skills.", build: cv_modern },
    Template { id: "cv-classic", name: "CV — classic", category: "CV", description: "A traditional one-column serif CV with dates aligned right.", build: cv_classic },
    Template { id: "report", name: "Report", category: "Reports", description: "Title page, headings, a data table and page numbers.", build: report },
    Template { id: "newsletter", name: "Newsletter", category: "Reports", description: "A masthead, lead story and two columns of short items.", build: newsletter },
    Template { id: "meeting-notes", name: "Meeting notes", category: "Business", description: "Details, attendees, decisions and an action-item table.", build: meeting_notes },
    Template { id: "agenda", name: "Agenda", category: "Business", description: "A timed meeting agenda with leads for each item.", build: agenda },
    Template { id: "memo", name: "Memo", category: "Business", description: "An internal memo with To / From / Date / Subject fields.", build: memo },
    Template { id: "invoice", name: "Invoice", category: "Business", description: "An invoice with line items, VAT and totals.", build: invoice },
    Template { id: "quote", name: "Quote / estimate", category: "Business", description: "A price quote with scope, line items, totals and terms.", build: quote },
    Template { id: "essay", name: "Essay", category: "School", description: "Double-spaced essay with a running header and references.", build: essay },
    Template { id: "thesis", name: "Thesis title page", category: "School", description: "A university thesis title page followed by an abstract page.", build: thesis },
    Template { id: "certificate", name: "Certificate", category: "Design", description: "A landscape certificate with a framed, centred layout.", build: certificate },
];

pub fn all() -> &'static [Template] {
    ALL
}

/// `~/Templates/Iskra`.
pub fn user_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Templates/Iskra")
}

/// User templates: *.dotx and *.docx in [`user_dir`] (empty if it is missing), as (name, path), sorted.
pub fn user() -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(user_dir()) else { return Vec::new() };
    let mut v: Vec<_> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("dotx" | "docx")))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p)))
        .collect();
    v.sort();
    v
}

// ---- helpers ----

const INK: Color = 0x262B33;
const MUTED: Color = 0x5B6470;
const RULE: Color = 0xD5D9DE;
const WHITE: Color = 0xFFFFFF;
const W: f32 = 453.5; // A4 text width with the default 2.5 cm margins

/// A new document with the body font, graphite text and one accent for titles and headings.
fn base(font: &str, accent: Color) -> Document {
    let mut d = Document::new();
    d.set.defaults_char.font = Some(font.into());
    d.set.defaults_char.color = Some(INK);
    for s in &mut d.set.styles {
        match &*s.id {
            "Title" | "Heading1" | "Heading2" | "TOCHeading" => s.chr.color = Some(accent),
            "Subtitle" | "Heading3" => s.chr.color = Some(MUTED),
            _ => {}
        }
    }
    d
}

fn style(d: &mut Document, id: &str, f: impl FnOnce(&mut Style)) {
    match d.set.styles.iter_mut().find(|s| &*s.id == id) {
        Some(s) => f(s),
        None => d.set.styles.push(quick_style(id, id, f)),
    }
}

fn body(d: &mut Document, blocks: Vec<Block>) {
    d.stories[0].blocks = blocks;
}

/// A paragraph; `**` toggles bold.
fn p(style: &str, text: &str) -> Block {
    let mut para = Para::styled(style, "");
    for (i, part) in text.split("**").enumerate() {
        let at = para.text.len();
        para.insert(at, part, CharProps { bold: (i % 2 == 1).then_some(true), ..Default::default() });
    }
    Block::Para(para)
}

fn pp_mut(b: &mut Block, f: &dyn Fn(&mut ParaProps)) {
    if let Block::Para(p) = b {
        f(&mut p.props);
    }
}

fn cp_mut(b: &mut Block, f: &dyn Fn(&mut CharProps)) {
    if let Block::Para(p) = b {
        p.runs.iter_mut().for_each(|r| f(&mut r.props));
        if p.runs.is_empty() {
            f(p.props.mark.get_or_insert_with(Default::default));
        }
        p.normalize();
    }
}

/// Paragraph props of a block.
fn pp(mut b: Block, f: impl Fn(&mut ParaProps)) -> Block {
    pp_mut(&mut b, &f);
    b
}

/// Character props of every run of a block.
fn cp(mut b: Block, f: impl Fn(&mut CharProps)) -> Block {
    cp_mut(&mut b, &f);
    b
}

fn al(b: Block, a: Align) -> Block {
    pp(b, |x| x.align = Some(a))
}

/// No space after.
fn tight(b: Block) -> Block {
    pp(b, |x| x.space_after = Some(0.0))
}

/// An empty paragraph followed by `pt` of space.
fn gap(pt: f32) -> Block {
    pp(p("Normal", ""), |x| x.space_after = Some(pt))
}

fn small(b: Block, color: Color) -> Block {
    cp(b, |c| {
        c.size = Some(9.0);
        c.color = Some(color);
    })
}

fn tabs(b: Block, stops: &[(f32, TabKind, bool)]) -> Block {
    let v: Vec<TabStop> = stops.iter().map(|&(pos, kind, leader)| TabStop { pos, kind, leader }).collect();
    pp(b, move |x| x.tabs = Some(v.clone()))
}

fn list(d: &mut Document, bullets: bool, items: &[&str]) -> Vec<Block> {
    let id = d.new_num(bullets);
    items.iter().map(|t| pp(p("ListParagraph", t), |x| {
        x.num = Some((id, 0));
        x.space_after = Some(3.0);
    })).collect()
}

/// A borderless table; each cell is its blocks.
fn table(grid: &[f32], rows: Vec<Vec<Vec<Block>>>) -> Table {
    Table {
        grid: grid.to_vec(),
        rows: rows.into_iter().map(|r| Row { cells: r.into_iter().map(|blocks| Cell { blocks, ..Default::default() }).collect(), ..Default::default() }).collect(),
        border: Border { width: 0.0, color: 0 },
        style: None,
        indent: 0.0,
        align: Align::Left,
        pad: 5.4,
    }
}

/// A table of one paragraph per cell (`**` bold as in [`p`]).
fn grid(cols: &[f32], rows: &[&[&str]]) -> Table {
    table(cols, rows.iter().map(|r| r.iter().map(|s| vec![pp(p("Normal", s), |x| {
        x.space_before = Some(3.0);
        x.space_after = Some(3.0);
    })]).collect()).collect())
}

fn each_para(c: &mut Cell, f: &dyn Fn(&mut Block)) {
    c.blocks.iter_mut().for_each(f);
}

/// Shades the first row and writes it bold in `fg`; it repeats on every page.
fn head_row(t: &mut Table, bg: Color, fg: Color) {
    t.rows[0].header = true;
    for c in &mut t.rows[0].cells {
        c.shading = Some(bg);
        each_para(c, &|b| cp_mut(b, &|x| {
            x.bold = Some(true);
            x.color = Some(fg);
        }));
    }
}

/// A thin rule under every row.
fn rules(t: &mut Table, color: Color) {
    for c in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
        c.borders[2] = Some(Border { width: 0.5, color });
    }
}

fn col_align(t: &mut Table, col: usize, a: Align) {
    for r in &mut t.rows {
        if let Some(c) = r.cells.get_mut(col) {
            each_para(c, &|b| pp_mut(b, &|x| x.align = Some(a)));
        }
    }
}

fn page_num(prefix: &str, align: Align) -> Para {
    let mut para = Para::styled("Footer", prefix);
    para.insert_obj(para.text.len(), Inline::PageNum, CharProps::default());
    para.props.align = Some(align);
    para
}

fn header(d: &mut Document, p: Para) {
    let i = d.add_story(StoryKind::Header, vec![Block::Para(p)]);
    d.set.sections[0].header[0] = Some(i);
}

fn footer(d: &mut Document, p: Para) {
    let i = d.add_story(StoryKind::Footer, vec![Block::Para(p)]);
    d.set.sections[0].footer[0] = Some(i);
}

// ---- templates ----

fn letter() -> Document {
    const ACC: Color = 0x1F3A5F;
    let mut d = base("Caladea", ACC);
    let r = |t: &str| tight(al(p("Normal", t), Align::Right));
    let l = |t: &str| tight(p("Normal", t));
    body(&mut d, vec![
        cp(r("[Your name]"), |c| {
            c.bold = Some(true);
            c.size = Some(14.0);
            c.color = Some(ACC);
        }),
        r("[Street address]"),
        r("[Postal code] [City]"),
        pp(r("[Phone] · [Email]"), |x| x.border = Some(Border { width: 0.75, color: ACC })),
        gap(18.0),
        al(p("Normal", "[City], [DD.MM.YYYY]"), Align::Right),
        l("[Recipient name]"),
        l("[Position]"),
        l("[Company]"),
        l("[Street address]"),
        p("Normal", "[Postal code] [City]"),
        gap(6.0),
        cp(p("Normal", "Subject: [Subject of the letter]"), |c| {
            c.bold = Some(true);
            c.color = Some(ACC);
        }),
        p("Normal", "Dear [Recipient name],"),
        al(p("Normal", "[State the purpose of your letter in the first paragraph. Be direct: say what you are writing about and, if it answers earlier correspondence, refer to it by date or number.]"), Align::Justify),
        al(p("Normal", "[Give the details in one or two paragraphs: the facts, what you propose and any dates or amounts that matter. Keep each paragraph to one idea.]"), Align::Justify),
        al(p("Normal", "[Close by saying what you expect next and how you can be reached.]"), Align::Justify),
        p("Normal", "Yours sincerely,"),
        gap(28.0),
        tight(p("Normal", "**[Your name]**")),
        p("Normal", "[Your position]"),
        gap(12.0),
        small(p("Normal", "Enclosures: [list of attachments]"), MUTED),
    ]);
    d
}

fn cover_letter() -> Document {
    const ACC: Color = 0x0F6E6E;
    let mut d = base("Carlito", ACC);
    d.set.defaults_char.size = Some(11.5);
    body(&mut d, vec![
        tight(p("Title", "[Your name]")),
        pp(cp(p("Normal", "[Job title you are applying for]"), |c| {
            c.size = Some(13.0);
            c.color = Some(MUTED);
        }), |x| x.space_after = Some(4.0)),
        pp(small(p("Normal", "[Phone]   ·   [Email]   ·   [City]   ·   [LinkedIn or website]"), MUTED), |x| {
            x.border = Some(Border { width: 1.5, color: ACC });
            x.space_after = Some(24.0);
        }),
        p("Normal", "[DD.MM.YYYY]"),
        tight(p("Normal", "[Hiring manager's name]")),
        tight(p("Normal", "[Company]")),
        p("Normal", "[Address]"),
        gap(6.0),
        p("Normal", "Dear [Hiring manager's name],"),
        p("Normal", "[Open with the role you are applying for, where you saw it, and one sentence on why you are a strong fit.]"),
        p("Normal", "[Describe one or two achievements that match what the role needs. Use numbers where you can: what you did, how, and the result.]"),
        p("Normal", "[Say why this company in particular: its product, mission or team, and what you would bring to it in the first months.]"),
        p("Normal", "[Thank the reader, mention your CV is attached and that you would welcome a conversation.]"),
        p("Normal", "Kind regards,"),
        gap(20.0),
        cp(p("Normal", "[Your name]"), |c| {
            c.bold = Some(true);
            c.color = Some(ACC);
        }),
    ]);
    d
}

fn cv_modern() -> Document {
    const ACC: Color = 0x2B5D8A;
    const SIDE: Color = 0xEAF0F6;
    let mut d = base("Inter", ACC);
    d.set.defaults_char.size = Some(10.0);
    d.set.sections[0].page.margin = [36.0; 4];
    style(&mut d, "Heading2", |s| {
        s.chr.size = Some(11.0);
        s.chr.caps = Some(true);
        s.para.space_before = Some(14.0);
        s.para.space_after = Some(4.0);
        s.para.border = Some(Border { width: 0.75, color: ACC });
    });
    let job = |role: &str, place: &str| vec![
        pp(p("Normal", &format!("**{role}**")), |x| {
            x.space_after = Some(0.0);
            x.space_before = Some(6.0);
        }),
        small(tight(p("Normal", place)), MUTED),
    ];
    let side = |t: &str| pp(p("Normal", t), |x| x.space_after = Some(2.0));
    let mut left = vec![
        cp(p("Normal", "[Your name]"), |c| {
            c.size = Some(20.0);
            c.bold = Some(true);
            c.color = Some(ACC);
        }),
        cp(p("Normal", "[Profession]"), |c| c.color = Some(MUTED)),
        p("Heading2", "Contact"),
        side("[Phone]"),
        side("[Email]"),
        side("[City, Country]"),
        side("[LinkedIn / website]"),
        p("Heading2", "Skills"),
    ];
    left.extend(list(&mut d, true, &["[Skill]", "[Skill]", "[Skill]", "[Skill]", "[Tool or technology]"]));
    left.extend([p("Heading2", "Languages"), side("Polish — native"), side("English — [level]"), side("[Language] — [level]")]);
    left.extend([p("Heading2", "Interests"), side("[Two or three interests]")]);

    let mut right = vec![
        pp(p("Heading2", "Profile"), |x| x.space_before = Some(0.0)),
        p("Normal", "[Two or three sentences: who you are professionally, your strongest areas and what you are looking for next.]"),
        p("Heading2", "Experience"),
    ];
    for (role, place) in [("[Job title]", "[Company] · [City] · [MM.YYYY] – present"), ("[Job title]", "[Company] · [City] · [MM.YYYY] – [MM.YYYY]")] {
        right.extend(job(role, place));
        right.extend(list(&mut d, true, &["[Achievement with a measurable result]", "[Responsibility or project you led]", "[Tool, method or scope worth naming]"]));
    }
    right.push(p("Heading2", "Education"));
    right.extend(job("[Degree, field of study]", "[University] · [YYYY] – [YYYY]"));
    right.push(p("Heading2", "Certificates"));
    right.extend(list(&mut d, true, &["[Certificate name] — [issuer], [YYYY]", "[Course or training] — [YYYY]"]));
    right.push(gap(6.0));
    right.push(small(p("Normal", "I consent to the processing of my personal data for the purposes of the recruitment process."), MUTED));

    let mut t = table(&[170.0, 353.0], vec![vec![left, right]]);
    t.pad = 12.0;
    t.rows[0].height = Some(730.0); // fills the page, leaving room for the closing paragraph
    t.rows[0].cells[0].shading = Some(SIDE);
    body(&mut d, vec![Block::Table(t), tight(p("Normal", ""))]);
    d
}

fn cv_classic() -> Document {
    const ACC: Color = 0x33373D;
    let mut d = base("Liberation Serif", ACC);
    style(&mut d, "Heading1", |s| {
        s.chr.size = Some(12.5);
        s.chr.caps = Some(true);
        s.para.space_before = Some(14.0);
        s.para.border = Some(Border { width: 0.75, color: ACC });
    });
    let right = [(W, TabKind::Right, false)];
    let entry = |what: &str, when: &str| tabs(tight(p("Normal", &format!("**{what}**\t{when}"))), &right);
    let city = |t: &str| cp(tight(p("Normal", t)), |c| c.italic = Some(true));
    let mut b = vec![
        tight(al(cp(p("Title", "[Your name]"), |c| c.color = Some(INK)), Align::Center)),
        al(small(p("Normal", "[Street address], [City]  ·  [Phone]  ·  [Email]  ·  [Website]"), MUTED), Align::Center),
        p("Heading1", "Summary"),
        al(p("Normal", "[A short summary of your experience and what you are best at, in two or three sentences.]"), Align::Justify),
        p("Heading1", "Professional experience"),
        entry("[Job title], [Company]", "[MM.YYYY] – present"),
        city("[City]"),
    ];
    b.extend(list(&mut d, true, &["[Main responsibility or achievement]", "[Another achievement, with a number if possible]"]));
    b.extend([entry("[Job title], [Company]", "[MM.YYYY] – [MM.YYYY]"), city("[City]")]);
    b.extend(list(&mut d, true, &["[Main responsibility or achievement]", "[Another achievement]"]));
    b.extend([
        p("Heading1", "Education"),
        entry("[Degree], [University]", "[YYYY] – [YYYY]"),
        p("Normal", "[Thesis topic or distinctions]"),
        p("Heading1", "Skills"),
        p("Normal", "**Languages:** [Polish (native), English (C1), ...]"),
        p("Normal", "**Software:** [Programs and tools]"),
        p("Normal", "**Other:** [Driving licence, certificates, ...]"),
        gap(10.0),
        small(p("Normal", "I consent to the processing of my personal data for the purposes of the recruitment process."), MUTED),
    ]);
    body(&mut d, b);
    d
}

fn report() -> Document {
    const ACC: Color = 0x1F4E79;
    let mut d = base("Carlito", ACC);
    style(&mut d, "Heading1", |s| s.para.border = Some(Border { width: 0.75, color: RULE }));
    d.set.sections[0].title_page = true;
    let mut h = Para::styled("Header", "[Report title]");
    h.props.align = Some(Align::Right);
    h.runs[0].props.color = Some(MUTED);
    header(&mut d, h);
    footer(&mut d, page_num("Page ", Align::Right));
    let mut t = grid(&[180.0, 91.0, 91.0, 91.5], &[
        &["Measure", "[Period 1]", "[Period 2]", "Change"],
        &["[Measure]", "[0]", "[0]", "[0%]"],
        &["[Measure]", "[0]", "[0]", "[0%]"],
        &["[Measure]", "[0]", "[0]", "[0%]"],
        &["**Total**", "**[0]**", "**[0]**", "**[0%]**"],
    ]);
    head_row(&mut t, ACC, WHITE);
    rules(&mut t, RULE);
    (1..4).for_each(|c| col_align(&mut t, c, Align::Right));
    let mut b = vec![
        pp(p("Title", "[Report title]"), |x| {
            x.space_before = Some(220.0);
            x.border = Some(Border { width: 2.0, color: ACC });
        }),
        p("Subtitle", "[Subtitle or short description of the report]"),
        pp(cp(p("Normal", "[Author name]"), |c| c.bold = Some(true)), |x| {
            x.space_before = Some(160.0);
            x.space_after = Some(0.0);
        }),
        tight(p("Normal", "[Organisation]")),
        cp(p("Normal", "[Month YYYY]"), |c| c.color = Some(MUTED)),
        pp(p("Heading1", "Executive summary"), |x| x.page_break_before = Some(true)),
        p("Normal", "[Summarise the purpose of the report, the main findings and the recommendation in one or two paragraphs. A reader who stops here should know the conclusion.]"),
        p("Heading1", "Introduction"),
        p("Normal", "[Background: why this report was written, what question it answers and its scope.]"),
        p("Heading2", "Method"),
        p("Normal", "[How the information was gathered: sources, period covered, any limits on the data.]"),
        p("Heading1", "Findings"),
        p("Normal", "[Present each finding with the evidence behind it.]"),
        Block::Table(t),
        small(p("Normal", "Table 1. [Caption describing the table]"), MUTED),
        p("Heading2", "Key observations"),
    ];
    b.extend(list(&mut d, true, &["[Observation one]", "[Observation two]", "[Observation three]"]));
    b.extend([p("Quote", "[A highlighted insight or quotation that deserves attention.]"), p("Heading1", "Recommendations")]);
    b.extend(list(&mut d, false, &["[First recommendation and who should act on it]", "[Second recommendation]", "[Third recommendation]"]));
    b.extend([p("Heading1", "Conclusion"), p("Normal", "[Restate the answer to the question the report set out to answer, and the next steps.]")]);
    body(&mut d, b);
    d
}

fn newsletter() -> Document {
    const ACC: Color = 0xD9622B;
    let mut d = base("Liberation Sans", ACC);
    d.set.defaults_char.size = Some(10.5);
    d.set.sections[0].page.margin = [42.5; 4];
    style(&mut d, "Heading2", |s| s.chr.size = Some(13.0));
    footer(&mut d, page_num("[Organisation] · [Website] · ", Align::Center));
    let mut mast = table(&[510.0], vec![vec![vec![
        cp(tight(p("Normal", "[NEWSLETTER NAME]")), |c| {
            c.size = Some(30.0);
            c.bold = Some(true);
            c.color = Some(WHITE);
        }),
        pp(cp(tabs(p("Normal", "[Organisation or team]\tIssue [No.] · [Month YYYY]"), &[(486.0, TabKind::Right, false)]), |c| c.color = Some(0xFBE3D6)), |x| x.space_after = Some(4.0)),
    ]]]);
    mast.pad = 12.0;
    mast.rows[0].cells[0].shading = Some(ACC);
    let item = |h: &str| vec![p("Heading2", h), p("Normal", "[Two or three short paragraphs. Lead with the news, then the details and where to find out more.]"), p("Normal", "[Add a date, a contact or a link if readers should act.]")];
    let dates = list(&mut d, true, &["**[DD.MM]** [Event]", "**[DD.MM]** [Event]", "**[DD.MM]** [Event]"]);
    let mut cols = table(&[245.0, 20.0, 245.0], vec![vec![
        [item("[Second story headline]"), item("[Third story headline]")].concat(),
        vec![p("Normal", "")],
        [item("[Fourth story headline]"), vec![p("Heading2", "Dates to remember")], dates].concat(),
    ]]);
    cols.pad = 0.0;
    body(&mut d, vec![
        Block::Table(mast),
        gap(10.0),
        pp(p("Heading1", "[Lead story headline]"), |x| x.space_before = Some(6.0)),
        cp(p("Normal", "[A one-sentence summary of the lead story that makes readers want to continue.]"), |c| {
            c.size = Some(12.0);
            c.color = Some(MUTED);
        }),
        al(p("Normal", "[The lead story: what happened, why it matters to readers and what comes next. Keep paragraphs short; quote a person involved if you can.]"), Align::Justify),
        pp(p("Quote", "\u{201E}[A short quotation from the story.]\u{201D}"), |x| x.border = Some(Border { width: 0.75, color: ACC })),
        Block::Table(cols),
        tight(p("Normal", "")),
    ]);
    d
}

fn meeting_notes() -> Document {
    const ACC: Color = 0x2E7D5B;
    let mut d = base("Inter", ACC);
    style(&mut d, "Heading2", |s| s.chr.size = Some(12.5));
    let mut info = grid(&[110.0, 343.5], &[&["Date", "[DD.MM.YYYY]"], &["Time", "[HH:MM – HH:MM]"], &["Location", "[Room or video link]"], &["Facilitator", "[Name]"], &["Note taker", "[Name]"]]);
    rules(&mut info, RULE);
    for r in &mut info.rows {
        r.cells[0].shading = Some(0xE8F3EE);
        each_para(&mut r.cells[0], &|b| cp_mut(b, &|c| {
            c.bold = Some(true);
            c.color = Some(ACC);
        }));
    }
    let mut actions = grid(&[253.5, 110.0, 90.0], &[&["Action", "Owner", "Due"], &["[What needs to be done]", "[Name]", "[DD.MM]"], &["[What needs to be done]", "[Name]", "[DD.MM]"], &["[What needs to be done]", "[Name]", "[DD.MM]"]]);
    head_row(&mut actions, ACC, WHITE);
    rules(&mut actions, RULE);
    let mut b = vec![tight(p("Title", "Meeting notes")), p("Subtitle", "[Team or project name] · [Meeting title]"), Block::Table(info), p("Heading2", "Attendees")];
    b.extend(list(&mut d, true, &["[Name], [role]", "[Name], [role]", "[Name], [role]"]));
    b.push(small(p("Normal", "Absent: [Names]"), MUTED));
    b.push(p("Heading2", "Agenda"));
    b.extend(list(&mut d, false, &["[Topic]", "[Topic]", "[Topic]"]));
    b.extend([
        p("Heading2", "Discussion"),
        p("Normal", "**[Topic]:** [Summary of what was discussed, the options considered and any open questions.]"),
        p("Normal", "**[Topic]:** [Summary of the discussion.]"),
        p("Heading2", "Decisions"),
    ]);
    b.extend(list(&mut d, true, &["[Decision made]", "[Decision made]"]));
    b.extend([p("Heading2", "Action items"), Block::Table(actions), pp(p("Normal", "**Next meeting:** [DD.MM.YYYY], [HH:MM], [Location]"), |x| x.space_before = Some(12.0))]);
    body(&mut d, b);
    d
}

fn agenda() -> Document {
    const ACC: Color = 0x6B4FA0;
    let mut d = base("Carlito", ACC);
    d.set.defaults_char.size = Some(11.5);
    let mut t = grid(&[95.0, 263.5, 95.0], &[
        &["Time", "Item", "Lead"],
        &["[09:00]", "**Welcome and introductions**", "[Name]"],
        &["[09:10]", "**Review of previous actions**", "[Name]"],
        &["[09:25]", "**[Topic]**\u{2028}[What should be decided or discussed]", "[Name]"],
        &["[09:50]", "**[Topic]**\u{2028}[What should be decided or discussed]", "[Name]"],
        &["[10:15]", "**Any other business**", "All"],
        &["[10:25]", "**Summary and next steps**", "[Name]"],
    ]);
    head_row(&mut t, ACC, WHITE);
    rules(&mut t, 0xDDD5EC);
    for r in t.rows.iter_mut().skip(2).step_by(2) {
        r.cells.iter_mut().for_each(|c| c.shading = Some(0xF4F1FA));
    }
    let info = |t: &str| tabs(tight(p("Normal", t)), &[(70.0, TabKind::Left, false)]);
    let mut b = vec![
        cp(tight(p("Normal", "AGENDA")), |c| {
            c.bold = Some(true);
            c.color = Some(MUTED);
            c.size = Some(10.0);
        }),
        p("Title", "[Meeting name]"),
        info("**Date:**\t[DD.MM.YYYY]"),
        info("**Time:**\t[HH:MM – HH:MM]"),
        info("**Place:**\t[Room or video link]"),
        pp(info("**Chair:**\t[Name]"), |x| x.space_after = Some(16.0)),
        Block::Table(t),
        p("Heading2", "Please prepare"),
    ];
    b.extend(list(&mut d, true, &["[Document to read before the meeting]", "[Figures or updates to bring]"]));
    b.extend([p("Heading2", "Invited"), p("Normal", "[Name], [Name], [Name], [Name]")]);
    body(&mut d, b);
    d
}

fn memo() -> Document {
    const ACC: Color = 0xB0452A;
    let mut d = base("Liberation Sans", ACC);
    let field = |t: &str| tabs(pp(p("Normal", t), |x| x.space_after = Some(4.0)), &[(72.0, TabKind::Left, false)]);
    body(&mut d, vec![
        cp(p("Title", "Memo"), |c| c.bold = Some(true)),
        field("**To:**\t[Names or team]"),
        field("**From:**\t[Your name, position]"),
        field("**CC:**\t[Names]"),
        field("**Date:**\t[DD.MM.YYYY]"),
        pp(field("**Subject:**\t[Subject of the memo]"), |x| {
            x.border = Some(Border { width: 1.5, color: ACC });
            x.space_after = Some(18.0);
        }),
        p("Normal", "[Open with the main point: what the reader needs to know or do, and by when.]"),
        p("Normal", "[Background and details in short paragraphs. Use a list if there are several steps or points.]"),
        p("Normal", "[Close with the next step and who to contact with questions.]"),
        gap(12.0),
        small(p("Normal", "Attachments: [list]"), MUTED),
    ]);
    d
}

/// Invoice and quote share the heading, the parties, the item table and the totals.
fn billing(kind: &str, acc: Color, number: &str, to: &str, extra: &str) -> Vec<Block> {
    let mut top = table(&[260.0, 193.5], vec![vec![
        vec![
            cp(tight(p("Normal", "[Company name]")), |c| {
                c.bold = Some(true);
                c.size = Some(14.0);
                c.color = Some(acc);
            }),
            small(tight(p("Normal", "[Street address]")), MUTED),
            small(tight(p("Normal", "[Postal code] [City]")), MUTED),
            small(tight(p("Normal", "Tax ID (NIP): [000-000-00-00]")), MUTED),
            small(tight(p("Normal", "[Email] · [Phone]")), MUTED),
        ],
        vec![
            al(cp(tight(p("Normal", kind)), |c| {
                c.size = Some(24.0);
                c.bold = Some(true);
                c.color = Some(acc);
            }), Align::Right),
            al(tight(p("Normal", &format!("No. **{number}**"))), Align::Right),
            al(tight(p("Normal", "Date of issue: [DD.MM.YYYY]")), Align::Right),
            al(tight(p("Normal", extra)), Align::Right),
        ],
    ]]);
    top.pad = 0.0;
    let party = |label: &str, name: &str| vec![small(tight(p("Normal", &format!("**{label}**"))), MUTED), tight(p("Normal", name)), tight(p("Normal", "[Address]")), tight(p("Normal", "Tax ID: [Number]"))];
    let mut parties = table(&[226.75, 226.75], vec![vec![party("FROM", "[Company name]"), party(to, "[Client name]")]]);
    parties.pad = 0.0;
    let mut items = grid(&[34.0, 181.5, 50.0, 70.0, 40.0, 78.0], &[
        &["No.", "Description", "Qty", "Unit price", "VAT", "Net amount"],
        &["1", "[Product or service]", "[1]", "[0.00]", "[23%]", "[0.00]"],
        &["2", "[Product or service]", "[1]", "[0.00]", "[23%]", "[0.00]"],
        &["3", "[Product or service]", "[1]", "[0.00]", "[23%]", "[0.00]"],
    ]);
    head_row(&mut items, acc, WHITE);
    rules(&mut items, RULE);
    (2..6).for_each(|c| col_align(&mut items, c, Align::Right));
    let mut totals = grid(&[290.0, 85.5, 78.0], &[&["", "Net total", "[0.00]"], &["", "VAT", "[0.00]"], &["", "**Total due**", "**[0.00] PLN**"]]);
    (1..3).for_each(|c| col_align(&mut totals, c, Align::Right));
    for c in &mut totals.rows[2].cells[1..] {
        c.shading = Some(0xEEF1F5);
        c.borders[0] = Some(Border { width: 1.0, color: acc });
    }
    vec![Block::Table(top), gap(18.0), Block::Table(parties), gap(18.0), Block::Table(items), Block::Table(totals), gap(6.0)]
}

fn invoice() -> Document {
    const ACC: Color = 0x1F3A5F;
    let mut d = base("Inter", ACC);
    d.set.defaults_char.size = Some(10.0);
    let mut b = billing("INVOICE", ACC, "[FV/001/YYYY]", "BILL TO", "Date of sale: [DD.MM.YYYY]");
    b.extend([
        p("Normal", "**Amount in words:** [amount in words]"),
        p("Heading3", "Payment"),
        tight(p("Normal", "Method: bank transfer, due [DD.MM.YYYY]")),
        tight(p("Normal", "Bank: [Bank name]")),
        p("Normal", "Account: [Account number]"),
        gap(18.0),
        small(al(p("Normal", "Thank you for your business."), Align::Center), MUTED),
    ]);
    body(&mut d, b);
    d
}

fn quote() -> Document {
    const ACC: Color = 0x0F6E6E;
    let mut d = base("Carlito", ACC);
    let mut b = billing("QUOTE", ACC, "[Q/001/YYYY]", "PREPARED FOR", "Valid until: [DD.MM.YYYY]");
    // Scope goes before the item table.
    b.splice(4..4, [p("Heading3", "Scope of work"), p("Normal", "[Describe what is included: deliverables, quantities and any assumptions the price depends on.]")]);
    b.push(p("Heading3", "Terms"));
    b.extend(list(&mut d, true, &["[Delivery or completion time]", "[Payment terms, e.g. 30% on order, the rest on delivery]", "[What is not included]"]));
    let sig = [(300.0, TabKind::Left, false)];
    b.extend([
        gap(24.0),
        tabs(tight(p("Normal", "______________________\t______________________")), &sig),
        tabs(tight(p("Normal", "[Name, position]\t[Client signature]")), &sig),
        small(tabs(p("Normal", "[Company name]\tAccepted on [DD.MM.YYYY]"), &sig), MUTED),
    ]);
    body(&mut d, b);
    d
}

fn essay() -> Document {
    let mut d = base("Liberation Serif", INK);
    d.set.defaults_char.size = Some(12.0);
    d.set.defaults_para.line = Some(LineSpacing::Auto(2.0));
    d.set.defaults_para.space_after = Some(0.0);
    style(&mut d, "Title", |s| {
        s.chr.size = Some(14.0);
        s.chr.bold = Some(true);
        s.para.align = Some(Align::Center);
        s.para.space_after = Some(0.0);
    });
    style(&mut d, "Heading1", |s| {
        s.chr.size = Some(12.0);
        s.para.align = Some(Align::Center);
        s.para.space_before = Some(0.0);
        s.para.space_after = Some(0.0);
    });
    header(&mut d, page_num("[Surname] ", Align::Right));
    let para = |t: &str| pp(p("Normal", t), |x| x.indent_first = Some(36.0));
    let reference = |t: &str| pp(p("Normal", t), |x| {
        x.indent_left = Some(36.0);
        x.indent_first = Some(-36.0);
    });
    body(&mut d, vec![
        p("Normal", "[Your name]"),
        p("Normal", "[Teacher or lecturer]"),
        p("Normal", "[Course]"),
        p("Normal", "[DD.MM.YYYY]"),
        p("Title", "[Essay title]"),
        para("[Introduction: open with a hook, give the context and end the paragraph with your thesis — the claim the essay will argue.]"),
        para("[Body paragraph: start with a topic sentence that supports the thesis, give evidence with a citation (Author, year), and explain how it supports your claim.]"),
        para("[Body paragraph: a second argument, with its evidence and analysis.]"),
        para("[Body paragraph: consider a counter-argument and answer it.]"),
        para("[Conclusion: restate the thesis in new words, draw the arguments together and say why it matters.]"),
        pp(p("Heading1", "References"), |x| x.page_break_before = Some(true)),
        reference("[Surname, Initial.] ([Year]). [Title of the book]. [Publisher]."),
        reference("[Surname, Initial.] ([Year]). [Title of the article]. [Journal], [volume]([issue]), [pages]."),
    ]);
    d
}

fn thesis() -> Document {
    const ACC: Color = 0x1F3A5F;
    let mut d = base("Liberation Serif", ACC);
    d.set.defaults_char.size = Some(12.0);
    d.set.sections[0].title_page = true;
    d.set.sections[0].page.margin = [70.9, 70.9, 70.9, 85.0];
    footer(&mut d, page_num("", Align::Center));
    let c = |t: &str| al(tight(p("Normal", t)), Align::Center);
    let r = |t: &str| al(tight(p("Normal", t)), Align::Right);
    body(&mut d, vec![
        cp(c("[UNIVERSITY NAME]"), |x| {
            x.bold = Some(true);
            x.size = Some(16.0);
            x.color = Some(ACC);
        }),
        c("[Faculty of ...]"),
        pp(c("[Field of study]"), |x| x.border = Some(Border { width: 1.0, color: ACC })),
        pp(cp(c("[First name Surname]"), |x| x.size = Some(14.0)), |x| x.space_before = Some(110.0)),
        c("Student ID: [Number]"),
        pp(cp(c("[Title of the thesis]"), |x| {
            x.size = Some(20.0);
            x.bold = Some(true);
            x.color = Some(ACC);
        }), |x| {
            x.space_before = Some(48.0);
            x.space_after = Some(12.0);
        }),
        cp(c("[Title of the thesis in Polish or English]"), |x| x.italic = Some(true)),
        pp(c("[Master's / Bachelor's] thesis"), |x| x.space_before = Some(36.0)),
        pp(r("written under the supervision of"), |x| x.space_before = Some(80.0)),
        r("[dr hab. First name Surname]"),
        r("[Department]"),
        pp(c("[City], [YYYY]"), |x| x.space_before = Some(90.0)),
        pp(p("Heading1", "Abstract"), |x| x.page_break_before = Some(true)),
        al(p("Normal", "[Summarise the aim of the thesis, the methods used, the main results and the conclusions in about 200–300 words.]"), Align::Justify),
        p("Normal", "**Keywords:** [keyword], [keyword], [keyword]"),
        p("Heading1", "Streszczenie"),
        al(p("Normal", "[The abstract in Polish.]"), Align::Justify),
        p("Normal", "**Słowa kluczowe:** [słowo], [słowo], [słowo]"),
    ]);
    d
}

fn certificate() -> Document {
    const ACC: Color = 0xA07A2C;
    const NAVY: Color = 0x1F3A5F;
    let mut d = base("Caladea", NAVY);
    let s = &mut d.set.sections[0].page;
    (s.width, s.height) = (s.height, s.width);
    s.margin = [42.5; 4];
    let c = |t: &str| al(tight(p("Normal", t)), Align::Center);
    let line = |label: &str| vec![c("______________________"), small(c(label), MUTED)];
    let mut sign = table(&[230.0, 228.0, 230.0], vec![vec![line("[Name, position]"), vec![p("Normal", "")], line("[DD.MM.YYYY]")]]);
    sign.pad = 0.0;
    let mut frame = table(&[756.0], vec![vec![vec![
        pp(cp(c("CERTIFICATE"), |x| {
            x.size = Some(40.0);
            x.bold = Some(true);
            x.color = Some(NAVY);
        }), |x| x.space_before = Some(40.0)),
        pp(cp(c("OF [ACHIEVEMENT]"), |x| {
            x.size = Some(14.0);
            x.color = Some(ACC);
        }), |x| x.space_after = Some(32.0)),
        cp(c("This certificate is presented to"), |x| x.italic = Some(true)),
        pp(cp(c("[Recipient name]"), |x| {
            x.size = Some(34.0);
            x.color = Some(NAVY);
        }), |x| {
            x.space_before = Some(12.0);
            x.space_after = Some(12.0);
            x.border = Some(Border { width: 1.0, color: ACC });
            x.indent_left = Some(150.0);
            x.indent_right = Some(150.0);
        }),
        pp(c("[for completing the course / in recognition of ...]"), |x| x.space_after = Some(56.0)),
        Block::Table(sign),
        tight(p("Normal", "")), // a cell ends with a paragraph (Word needs one after a nested table)
    ]]]);
    frame.border = Border { width: 3.0, color: ACC };
    frame.pad = 24.0;
    frame.rows[0].height = Some(470.0);
    body(&mut d, vec![Block::Table(frame), tight(p("Normal", ""))]);
    d
}
