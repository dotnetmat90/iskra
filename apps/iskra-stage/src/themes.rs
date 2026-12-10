//! The built-in master, six layouts and the Iskra themes, written as the same XML a pptx holds,
//! so a new deck is read by the code that reads every deck.

use crate::io::pptx::page_from_xml;
use crate::model::*;

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

/// dk1 lt1 dk2 lt2 accent1..6 hlink folHlink
struct Palette {
    name: &'static str,
    dk1: u32,
    lt1: u32,
    dk2: u32,
    lt2: u32,
    accent: [u32; 6],
    hlink: u32,
    /// The background is dk1 (dark theme): the master maps bg1 to dk1.
    dark: bool,
}

const GRAPHITE: Palette = Palette { name: "Iskra Graphite", dk1: 0x101216, lt1: 0xECEDEF, dk2: 0x1A1D23, lt2: 0xC9CCD3, accent: [0xFF7A2F, 0x8C6BFF, 0x3DC9A0, 0xE8A23D, 0x5B8DEF, 0xC4453A], hlink: 0xFFB27F, dark: true };

const DAYLIGHT: Palette = Palette { name: "Iskra Daylight", dk1: 0x1A1D23, lt1: 0xFFFFFF, dk2: 0x4A4F5A, lt2: 0xEEF0F3, accent: [0xE0561A, 0x6B4FD8, 0x1F9E7A, 0xC98310, 0x3A6FDB, 0xB83A2E], hlink: 0xB8430F, dark: false };
const PAPER: Palette = Palette { name: "Iskra Paper", dk1: 0x2A2622, lt1: 0xF4F1EC, dk2: 0x5A524A, lt2: 0xE6E0D6, accent: [0xC2541A, 0x6F55C9, 0x2E8A6C, 0xB27712, 0x3F67C4, 0xA83A30], hlink: 0xA5430F, dark: false };

/// The three Iskra themes: dark, light and paper (DESIGN.md's palette, paper as the document colour).
const PALETTES: [&Palette; 3] = [&GRAPHITE, &DAYLIGHT, &PAPER];
pub const THEME_COUNT: usize = 3;
/// Their names for the UI (translated by the caller).
pub const THEME_LABELS: [&str; 3] = ["Dark", "Light", "Paper"];

pub fn theme(i: usize) -> Theme {
    theme_of(PALETTES[i.min(2)], "ppt/theme/theme1.xml")
}

fn theme_of(p: &Palette, part: &str) -> Theme {
    let mut colors = std::collections::BTreeMap::new();
    for (k, v) in [("dk1", p.dk1), ("lt1", p.lt1), ("dk2", p.dk2), ("lt2", p.lt2), ("accent1", p.accent[0]), ("accent2", p.accent[1]), ("accent3", p.accent[2]), ("accent4", p.accent[3]), ("accent5", p.accent[4]), ("accent6", p.accent[5]), ("hlink", p.hlink), ("folHlink", p.hlink)] {
        colors.insert(k.to_string(), v);
    }
    Theme { part: part.into(), name: p.name.into(), colors, major: "Inter Display".into(), minor: "Inter".into() }
}

pub fn master_info(theme: usize) -> MasterInfo {
    let m = if PALETTES[theme.min(2)].dark { [("bg1", "dk1"), ("tx1", "lt1"), ("bg2", "dk2"), ("tx2", "lt2")] } else { [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")] };
    let m = m.into_iter().chain([ ("accent1", "accent1"), ("accent2", "accent2"), ("accent3", "accent3"), ("accent4", "accent4"), ("accent5", "accent5"), ("accent6", "accent6"), ("hlink", "hlink"), ("folHlink", "folHlink")]).collect::<Vec<_>>();
    MasterInfo { clr_map: m.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }
}

fn ph_sp(id: u32, name: &str, ph: &str, x: i64, y: i64, cx: i64, cy: i64, body: &str, prompt: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm></p:spPr><p:txBody>{body}<a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>{prompt}</a:t></a:r></a:p></p:txBody></p:sp>"#
    )
}

const BODY_PR: &str = r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0"><a:normAutofit/></a:bodyPr>"#;

pub fn master_xml(theme: usize) -> String {
    let clr_map = if PALETTES[theme.min(2)].dark { r#"bg1="dk1" tx1="lt1" bg2="dk2" tx2="lt2""# } else { r#"bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2""# };
    let layout_ids = format!("<p:sldLayoutIdLst>{}</p:sldLayoutIdLst>", (1..=layout_specs().len()).map(|i| format!(r#"<p:sldLayoutId id="{}" r:id="rId{i}"/>"#, 2147483648u32 + i as u32)).collect::<String>());
    let lvl = |n: u32, mar: i64, sz: u32| {
        format!(r#"<a:lvl{n}pPr marL="{mar}" indent="-228600" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:lnSpc><a:spcPct val="100000"/></a:lnSpc><a:spcBef><a:spcPts val="1000"/></a:spcBef><a:buFont typeface="Arial"/><a:buChar char="&#8226;"/><a:defRPr sz="{sz}" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl{n}pPr>"#)
    };
    let body: String = [(1, 228600, 2800), (2, 685800, 2400), (3, 1143000, 2000), (4, 1600200, 1800), (5, 2057400, 1800)].iter().map(|&(n, m, s)| lvl(n, m, s)).collect();
    let other: String = (1..=5).map(|n| format!(r#"<a:lvl{n}pPr marL="{}" algn="l" defTabSz="914400"><a:defRPr sz="1800" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl{n}pPr>"#, (n - 1) * 457200)).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{t}{b}</p:spTree></p:cSld><p:clrMap {clr_map} accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>{layout_ids}<p:txStyles><p:titleStyle><a:lvl1pPr algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:buNone/><a:defRPr sz="4400" b="1" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/><a:cs typeface="+mj-cs"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle>{body}</p:bodyStyle><p:otherStyle>{other}</p:otherStyle></p:txStyles></p:sldMaster>"#,
        t = ph_sp(2, "Title Placeholder 1", r#"type="title""#, 838200, 365125, 10515600, 1325563, &format!(r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0" anchor="ctr"><a:normAutofit/></a:bodyPr>"#), "Click to edit the title"),
        b = ph_sp(3, "Text Placeholder 2", r#"type="body" idx="1""#, 838200, 1825625, 10515600, 4351338, BODY_PR, "Click to edit the text"),
    )
}

/// (name, type attribute, placeholders (id, name, ph attributes, x, y, cx, cy, anchor, extra lstStyle, prompt))
fn layout_specs() -> Vec<(&'static str, &'static str, Vec<(&'static str, &'static str, i64, i64, i64, i64, &'static str, &'static str)>)> {
    let title = ("Title", r#"type="title""#, 838200, 365125, 10515600, 1325563, "", "");
    vec![
        (
            "Title Slide",
            "title",
            vec![
                ("Title", r#"type="ctrTitle""#, 1524000, 1122363, 9144000, 2387600, r#"anchor="b""#, r#"<a:lvl1pPr algn="ctr"><a:defRPr sz="6000"/></a:lvl1pPr>"#),
                ("Subtitle", r#"type="subTitle" idx="1""#, 1524000, 3602038, 9144000, 1655762, "", r#"<a:lvl1pPr marL="0" indent="0" algn="ctr"><a:buNone/><a:defRPr sz="2400"/></a:lvl1pPr>"#),
            ],
        ),
        ("Title and Content", "obj", vec![title, ("Content", r#"idx="1""#, 838200, 1825625, 10515600, 4351338, "", "")]),
        (
            "Section Header",
            "secHead",
            vec![
                ("Title", r#"type="title""#, 831850, 1709738, 10515600, 2852737, r#"anchor="b""#, r#"<a:lvl1pPr><a:defRPr sz="6000"/></a:lvl1pPr>"#),
                ("Text", r#"type="body" idx="1""#, 831850, 4589463, 10515600, 1500187, "", r#"<a:lvl1pPr marL="0" indent="0"><a:buNone/><a:defRPr sz="2400"/></a:lvl1pPr>"#),
            ],
        ),
        ("Two Content", "twoObj", vec![title, ("Content Left", r#"sz="half" idx="1""#, 838200, 1825625, 5181600, 4351338, "", ""), ("Content Right", r#"sz="half" idx="2""#, 6172200, 1825625, 5181600, 4351338, "", "")]),
        (
            "Picture with Caption",
            "picTx",
            vec![
                ("Title", r#"type="title""#, 839788, 457200, 3932237, 1600200, r#"anchor="b""#, r#"<a:lvl1pPr><a:defRPr sz="3200"/></a:lvl1pPr>"#),
                ("Picture", r#"type="pic" idx="1""#, 5183188, 987425, 6172200, 4873625, "", r#"<a:lvl1pPr marL="0" indent="0"><a:buNone/><a:defRPr sz="2800"/></a:lvl1pPr>"#),
                ("Caption", r#"type="body" sz="half" idx="2""#, 839788, 2057400, 3932237, 3811588, "", r#"<a:lvl1pPr marL="0" indent="0"><a:buNone/><a:defRPr sz="1600"/></a:lvl1pPr>"#),
            ],
        ),
        ("Blank", "blank", vec![]),
    ]
}

pub fn layout_xml(i: usize) -> String {
    let specs = layout_specs();
    let (name, typ, phs) = &specs[i];
    let sps: String = phs
        .iter()
        .enumerate()
        .map(|(n, (pn, ph, x, y, cx, cy, anchor, lst))| {
            let body = if anchor.is_empty() { "<a:bodyPr/>".to_string() } else { format!("<a:bodyPr {anchor}/>") };
            let prompt = if ph.contains("title") || ph.contains("ctrTitle") { "Click to edit the title" } else { "Click to edit the text" };
            // The last field is a list style (starts with `<`) or empty.
            let lst = if lst.starts_with('<') { *lst } else { "" };
            ph_sp(n as u32 + 2, pn, ph, *x, *y, *cx, *cy, &body, prompt).replace("<a:lstStyle/>", &format!("<a:lstStyle>{lst}</a:lstStyle>"))
        })
        .collect();
    format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldLayout {NS} type="{typ}" preserve="1"><p:cSld name="{name}"><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{sps}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#)
}

pub fn master_page(theme: usize) -> Page {
    let mut p = page_from_xml("ppt/slideMasters/slideMaster1.xml", master_xml(theme).as_bytes(), &[]).expect("built-in master");
    p.orig = None;
    p.dirty = true;
    p
}

pub fn layout_pages() -> Vec<Page> {
    (0..layout_specs().len())
        .map(|i| {
            let part = format!("ppt/slideLayouts/slideLayout{}.xml", i + 1);
            let mut p = page_from_xml(&part, layout_xml(i).as_bytes(), &[]).expect("built-in layout");
            p.orig = None;
            p.dirty = true;
            p
        })
        .collect()
}

pub fn layout_names() -> Vec<&'static str> {
    layout_specs().iter().map(|l| l.0).collect()
}

/// A minimal but complete DrawingML theme part for a fresh deck.
pub fn theme_xml(t: &Theme) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"",
    );
    s.push_str(&t.name);
    s.push_str("\"><a:themeElements><a:clrScheme name=\"");
    s.push_str(&t.name);
    s.push_str("\">");
    for k in ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"] {
        let v = t.colors.get(k).copied().unwrap_or(0);
        s.push_str(&format!("<a:{k}><a:srgbClr val=\"{v:06X}\"/></a:{k}>"));
    }
    s.push_str(&format!(
        "</a:clrScheme><a:fontScheme name=\"{n}\"><a:majorFont><a:latin typeface=\"{M}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"{m}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme>",
        n = t.name, M = t.major, m = t.minor
    ));
    s.push_str("<a:fmtScheme name=\"Iskra\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"12700\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"19050\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>");
    s
}
