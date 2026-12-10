//! pptx reading: the package into a `Deck`. Parts Stage does not model stay as bytes in
//! `Deck::parts`; shapes keep their original XML (`Shape::raw`).

use crate::model::*;
use crate::xml::{self, El, Node};
use std::collections::BTreeMap;
use std::io::Read;

/// A zip bomb guard: the whole package may expand to at most this much.
const MAX_TOTAL: u64 = 1 << 30;

pub fn read_zip(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut total = 0u64;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().map_err(|e| e.to_string())?.trim_start_matches('/').to_string();
        total += f.size();
        if total > MAX_TOTAL {
            return Err("the file expands to more than 1 GiB".into());
        }
        let mut v = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut v).map_err(|e| e.to_string())?;
        out.push((name, v));
    }
    Ok(out)
}

/// `target` of a relationship in the part `base`, as a part name.
pub fn resolve(base: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut v: Vec<&str> = base.split('/').collect();
    v.pop();
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                v.pop();
            }
            s => v.push(s),
        }
    }
    v.join("/")
}

pub fn rels_part(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((d, f)) => format!("{d}/_rels/{f}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

pub fn parse_rels(bytes: &[u8]) -> Vec<Rel> {
    let Ok(root) = xml::parse(bytes) else { return vec![] };
    root.children("Relationship")
        .map(|r| Rel {
            id: r.attr("Id").unwrap_or("").into(),
            typ: r.attr("Type").unwrap_or("").rsplit('/').next().unwrap_or("").into(),
            full: r.attr("Type").unwrap_or("").into(),
            target: r.attr("Target").unwrap_or("").into(),
            external: r.attr("TargetMode") == Some("External"),
        })
        .collect()
}

fn part<'a>(parts: &'a [(String, Vec<u8>)], name: &str) -> Option<&'a Vec<u8>> {
    parts.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn rels_of(parts: &[(String, Vec<u8>)], name: &str) -> Vec<Rel> {
    part(parts, &rels_part(name)).map(|b| parse_rels(b)).unwrap_or_default()
}

pub fn open(bytes: &[u8]) -> Result<Deck, String> {
    let parts = read_zip(bytes)?;
    let root_rels = rels_of(&parts, "");
    let root_rels = part(&parts, "_rels/.rels").map(|b| parse_rels(b)).unwrap_or(root_rels);
    let pres_name = root_rels.iter().find(|r| r.typ == "officeDocument").map(|r| resolve("", &r.target)).or_else(|| part(&parts, "ppt/presentation.xml").map(|_| "ppt/presentation.xml".to_string())).ok_or("not a presentation: no presentation.xml")?;
    let pres = xml::parse(part(&parts, &pres_name).ok_or("presentation.xml is missing")?)?;
    let prels = rels_of(&parts, &pres_name);
    let target = |rid: &str| prels.iter().find(|r| r.id == rid).map(|r| resolve(&pres_name, &r.target));

    let size = pres.child("sldSz").map(|s| (s.attr("cx").and_then(|v| v.parse().ok()).unwrap_or(WIDE.0), s.attr("cy").and_then(|v| v.parse().ok()).unwrap_or(WIDE.1))).unwrap_or(WIDE);
    let mut deck = Deck {
        new_charts: vec![],
        size,
        slides: vec![],
        layouts: vec![],
        masters: vec![],
        master_info: vec![],
        themes: vec![],
        default_text: pres.child("defaultTextStyle").cloned(),
        parts: parts.clone(),
        orig_slides: vec![],
        orig_size: size,
        history: Default::default(),
        version: 0,
        saved_version: 0,
        next_id: 100,
    };

    // Masters, their layouts and themes.
    let mut theme_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut layout_idx: BTreeMap<String, usize> = BTreeMap::new();
    if let Some(l) = pres.child("sldMasterIdLst") {
        for m in l.children("sldMasterId") {
            let Some(mname) = m.qattr("r:id").and_then(&target) else { continue };
            let Some(mb) = part(&parts, &mname) else { continue };
            let mrels = rels_of(&parts, &mname);
            let mut page = page_from_xml(&mname, mb, &mrels).unwrap_or_else(|_| unreadable(&mname, mb));
            page.rels = mrels.clone();
            let mi = deck.masters.len();
            let tn = mrels.iter().find(|r| r.typ == "theme").map(|r| resolve(&mname, &r.target));
            if let Some(tn) = tn {
                let ti = *theme_idx.entry(tn.clone()).or_insert_with(|| {
                    deck.themes.push(part(&parts, &tn).map(|b| read_theme(&tn, b)).unwrap_or_default());
                    deck.themes.len() - 1
                });
                page.link = Some(ti);
            }
            let mut info = MasterInfo::default();
            if let Some(cm) = page.root.find("clrMap") {
                info.clr_map = cm.attrs.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            }
            // Layouts, in the master's own order.
            let lids: Vec<String> = page.root.child("sldLayoutIdLst").map(|l| l.children("sldLayoutId").filter_map(|i| i.qattr("r:id").map(String::from)).collect()).unwrap_or_default();
            deck.masters.push(page);
            deck.master_info.push(info);
            for rid in lids {
                let Some(r) = mrels.iter().find(|r| r.id == rid) else { continue };
                let ln = resolve(&mname, &r.target);
                if layout_idx.contains_key(&ln) {
                    continue;
                }
                let Some(lb) = part(&parts, &ln) else { continue };
                let lrels = rels_of(&parts, &ln);
                let mut lp = page_from_xml(&ln, lb, &lrels).unwrap_or_else(|_| unreadable(&ln, lb));
                lp.rels = lrels;
                lp.link = Some(mi);
                layout_idx.insert(ln, deck.layouts.len());
                deck.layouts.push(lp);
            }
        }
    }

    // Slides.
    if let Some(l) = pres.child("sldIdLst") {
        for s in l.children("sldId") {
            let rid = s.qattr("r:id").unwrap_or("").to_string();
            let Some(sname) = target(&rid) else { continue };
            let Some(sb) = part(&parts, &sname) else { continue };
            let srels = rels_of(&parts, &sname);
            let mut page = page_from_xml(&sname, sb, &srels).unwrap_or_else(|_| unreadable(&sname, sb));
            page.rels = srels.clone();
            attach_charts(&mut page, &parts);
            page.sld_id = s.attr("id").and_then(|v| v.parse().ok()).unwrap_or(0);
            page.rid = rid;
            page.link = srels.iter().find(|r| r.typ == "slideLayout").and_then(|r| layout_idx.get(&resolve(&sname, &r.target)).copied());
            if let Some(nr) = srels.iter().find(|r| r.typ == "notesSlide") {
                let nn = resolve(&sname, &nr.target);
                if let Some(nb) = part(&parts, &nn) {
                    let text = xml::parse(nb).ok().map(|r| notes_text(&r)).unwrap_or_default();
                    page.notes = Notes { part: Some(nn), orig: text.clone(), text };
                }
            }
            deck.orig_slides.push(sname);
            deck.slides.push(page);
        }
    }
    deck.bump_ids();
    Ok(deck)
}

/// Gives the charts of a slide the values their parts hold.
fn attach_charts(page: &mut Page, parts: &[(String, Vec<u8>)]) {
    for sh in &mut page.shapes {
        if !matches!(sh.kind, Kind::Chart(None)) {
            continue;
        }
        let rid = sh.raw.find("chart").and_then(|c| c.qattr("r:id")).map(str::to_string);
        let target = rid.and_then(|r| page.rels.iter().find(|x| x.id == r).map(|x| resolve(&page.part, &x.target)));
        sh.kind = Kind::Chart(target.and_then(|t| part(parts, &t)).and_then(|b| crate::chart::read(b)).map(Box::new));
    }
}

/// The text of a notes page's body placeholder.
fn notes_text(root: &El) -> String {
    let mut sps = Vec::new();
    root.find_all("sp", &mut sps);
    for sp in sps {
        let is_body = sp.find("ph").is_some_and(|p| p.attr("type") == Some("body"));
        if is_body {
            if let Some(tb) = sp.child("txBody") {
                return read_text(tb).plain();
            }
        }
    }
    String::new()
}

fn unreadable(name: &str, bytes: &[u8]) -> Page {
    let mut p = Page::new(name, vec![]);
    p.readonly = true;
    p.orig = Some(bytes.to_vec());
    p
}

/// One slide, layout or master from its XML. Its shapes come out of the tree (the writer puts
/// them back); everything else stays in `root`.
pub fn page_from_xml(name: &str, bytes: &[u8], rels: &[Rel]) -> Result<Page, String> {
    let mut root = xml::parse(bytes)?;
    let mut shapes = Vec::new();
    if let Some(Node::El(csld)) = root.kids.iter_mut().find(|n| matches!(n, Node::El(e) if e.tag() == "cSld")) {
        if let Some(Node::El(tree)) = csld.kids.iter_mut().find(|n| matches!(n, Node::El(e) if e.tag() == "spTree")) {
            let kids = std::mem::take(&mut tree.kids);
            for k in kids {
                match k {
                    Node::El(e) if is_shape_tag(e.tag()) => shapes.push(read_shape(&e, name, rels)),
                    other => tree.kids.push(other),
                }
            }
        }
    }
    let mut p = Page::new(name, shapes);
    p.root = root;
    p.orig = Some(bytes.to_vec());
    Ok(p)
}

fn is_shape_tag(t: &str) -> bool {
    !matches!(t, "nvGrpSpPr" | "grpSpPr" | "extLst")
}

fn num<T: std::str::FromStr>(e: &El, k: &str) -> Option<T> {
    e.attr(k).and_then(|v| v.trim().parse().ok())
}

fn xfrm_of(x: &El) -> Xfrm {
    let off = x.child("off");
    let ext = x.child("ext");
    Xfrm {
        x: off.and_then(|o| num(o, "x")).unwrap_or(0),
        y: off.and_then(|o| num(o, "y")).unwrap_or(0),
        cx: ext.and_then(|o| num(o, "cx")).unwrap_or(0),
        cy: ext.and_then(|o| num(o, "cy")).unwrap_or(0),
        rot: num(x, "rot").unwrap_or(0),
        flip_h: matches!(x.attr("flipH"), Some("1" | "true")),
        flip_v: matches!(x.attr("flipV"), Some("1" | "true")),
    }
}

pub fn read_shape(e: &El, part: &str, rels: &[Rel]) -> Shape {
    let nv = e.els().find(|c| c.tag().starts_with("nv"));
    let cnv = nv.and_then(|n| n.child("cNvPr"));
    let ph = nv.and_then(|n| n.child("nvPr")).and_then(|n| n.child("ph")).map(|p| Ph { typ: p.attr("type").unwrap_or("obj").to_string(), idx: num(p, "idx") });
    let sppr = match e.tag() {
        "grpSp" => e.child("grpSpPr"),
        "graphicFrame" => None,
        _ => e.child("spPr"),
    };
    let xfrm = match e.tag() {
        "graphicFrame" => e.child("xfrm"),
        _ => sppr.and_then(|s| s.child("xfrm")),
    }
    .map(xfrm_of);
    let mut text = e.child("txBody").map(read_text);
    let kind = match e.tag() {
        "sp" | "cxnSp" => match sppr.and_then(|s| s.child("prstGeom")).and_then(|g| g.attr("prst")) {
            Some(p) => Kind::Prst(p.to_string()),
            None if sppr.is_some_and(|s| s.child("custGeom").is_some()) => Kind::Cust,
            None if e.tag() == "cxnSp" => Kind::Prst("line".into()),
            None => Kind::Text,
        },
        "pic" => {
            let rid = e.find("blip").and_then(|b| b.qattr("r:embed").or_else(|| b.qattr("r:link")));
            Kind::Pic { media: rid.and_then(|r| rels.iter().find(|x| x.id == r)).map(|r| resolve(part, &r.target)) }
        }
        "grpSp" => Kind::Group { kids: e.els().filter(|c| is_shape_tag(c.tag())).map(|c| read_shape(c, part, rels)).collect() },
        "graphicFrame" => {
            if let Some(t) = e.find("tbl") {
                Kind::Table(read_table(t))
            } else if e.find("chart").is_some() {
                Kind::Chart(None)
            } else {
                Kind::Unknown
            }
        }
        _ => Kind::Unknown,
    };
    if matches!(kind, Kind::Table(_) | Kind::Group { .. }) {
        text = None;
    }
    let mut raw = e.clone();
    if let Kind::Group { .. } = kind {
        // Children are in `kind`; the writer puts them back.
        raw.kids.retain(|n| !matches!(n, Node::El(c) if is_shape_tag(c.tag())));
    }
    Shape { id: cnv.and_then(|c| num(c, "id")).unwrap_or(0), name: cnv.and_then(|c| c.attr("name")).unwrap_or("").to_string(), xfrm, kind, ph, text, raw }
}

fn read_table(t: &El) -> Table {
    let mut tb = Table { cols: t.child("tblGrid").map(|g| g.children("gridCol").map(|c| num(c, "w").unwrap_or(0)).collect()).unwrap_or_default(), ..Default::default() };
    for r in t.children("tr") {
        tb.row_h.push(num(r, "h").unwrap_or(0));
        tb.rows.push(r.children("tc").map(|c| c.child("txBody").map(read_text)).collect());
    }
    tb
}

pub fn read_text(tx: &El) -> TextBody {
    let mut t = TextBody { body: tx.child("bodyPr").cloned().unwrap_or_default(), lst: tx.child("lstStyle").cloned(), paras: vec![] };
    for p in tx.children("p") {
        let mut para = Para { ppr: p.child("pPr").cloned(), runs: vec![], end: p.child("endParaRPr").cloned() };
        for c in p.els() {
            match c.tag() {
                "r" => para.runs.push(Run { kind: RunKind::Text, rpr: c.child("rPr").cloned(), text: c.child("t").map(|t| t.text()).unwrap_or_default(), raw: None }),
                "br" => para.runs.push(Run { kind: RunKind::Break, rpr: c.child("rPr").cloned(), text: String::new(), raw: None }),
                "fld" => para.runs.push(Run { kind: RunKind::Field, rpr: c.child("rPr").cloned(), text: c.child("t").map(|t| t.text()).unwrap_or_default(), raw: Some(c.clone()) }),
                _ => {}
            }
        }
        t.paras.push(para);
    }
    if t.paras.is_empty() {
        t.paras.push(Para::default());
    }
    t
}

fn rgb(e: &El) -> Option<u32> {
    match e.tag() {
        "srgbClr" => u32::from_str_radix(e.attr("val")?, 16).ok(),
        "sysClr" => u32::from_str_radix(e.attr("lastClr")?, 16).ok().or(match e.attr("val")? {
            "windowText" => Some(0),
            "window" => Some(0xFFFFFF),
            _ => None,
        }),
        _ => None,
    }
}

pub fn read_theme(part: &str, bytes: &[u8]) -> Theme {
    let Ok(root) = xml::parse(bytes) else { return Theme { part: part.into(), ..Default::default() } };
    let mut t = Theme { part: part.into(), name: root.attr("name").unwrap_or("").into(), ..Default::default() };
    if let Some(cs) = root.find("clrScheme") {
        for c in cs.els() {
            if let Some(v) = c.els().find_map(rgb) {
                t.colors.insert(c.tag().to_string(), v);
            }
        }
    }
    let font = |k: &str| root.find(k).and_then(|f| f.child("latin")).and_then(|l| l.attr("typeface")).unwrap_or("").to_string();
    t.major = font("majorFont");
    t.minor = font("minorFont");
    t
}
