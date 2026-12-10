//! pptx writing. An unedited page is written back byte for byte; an edited one is reserialised
//! from the model into a copy of its original XML, so everything Stage does not model (and
//! every part it never touches) survives.

use super::pptx::{parse_rels, rels_part, resolve};
use crate::model::*;
use crate::xml::{self, El, Node};

const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn el(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() }
}

fn set_attr(e: &mut El, k: &str, v: &str) {
    match e.attrs.iter_mut().find(|(n, _)| n == k) {
        Some(a) => a.1 = v.to_string(),
        None => e.attrs.push((k.to_string(), v.to_string())),
    }
}

fn del_attr(e: &mut El, k: &str) {
    e.attrs.retain(|(n, _)| n != k);
}

fn child_mut<'a>(e: &'a mut El, tag: &str) -> Option<&'a mut El> {
    e.kids.iter_mut().find_map(|n| match n {
        Node::El(c) if c.tag() == tag => Some(c),
        _ => None,
    })
}

fn find_mut<'a>(e: &'a mut El, tag: &str) -> Option<&'a mut El> {
    if e.tag() == tag {
        return Some(e);
    }
    for n in &mut e.kids {
        if let Node::El(c) = n {
            if let Some(f) = find_mut(c, tag) {
                return Some(f);
            }
        }
    }
    None
}

// ---- shapes ------------------------------------------------------------------------------

fn text_el(name: &str, t: &TextBody) -> El {
    let mut kids = vec![t.body.clone()];
    if let Some(l) = &t.lst {
        kids.push(l.clone());
    }
    for p in &t.paras {
        let mut pk: Vec<El> = Vec::new();
        if let Some(pr) = &p.ppr {
            pk.push(pr.clone());
        }
        for r in &p.runs {
            match r.kind {
                RunKind::Text => {
                    let mut rk = Vec::new();
                    if let Some(rp) = &r.rpr {
                        rk.push(rp.clone());
                    }
                    rk.push(El { name: "a:t".into(), attrs: vec![], kids: if r.text.is_empty() { vec![] } else { vec![Node::Text(r.text.clone())] } });
                    pk.push(el("a:r", &[], rk));
                }
                RunKind::Break => pk.push(el("a:br", &[], r.rpr.iter().cloned().collect())),
                RunKind::Field => {
                    if let Some(raw) = &r.raw {
                        pk.push(raw.clone());
                    }
                }
            }
        }
        if let Some(e) = &p.end {
            pk.push(e.clone());
        }
        kids.push(el("a:p", &[], pk));
    }
    el(name, &[], kids)
}

fn set_xfrm(e: &mut El, x: &Xfrm, group: Option<&[Emu; 4]>) {
    let frame = e.tag() == "graphicFrame";
    let prefix_p = e.name.split(':').next().filter(|_| e.name.contains(':')).unwrap_or("p").to_string();
    let holder: &mut El = if frame {
        // `p:xfrm` is a direct child of the frame, after `p:nvGraphicFramePr`.
        if child_mut(e, "xfrm").is_none() {
            let pos = e.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "nvGraphicFramePr")).map(|i| i + 1).unwrap_or(0);
            e.kids.insert(pos, Node::El(el(&format!("{prefix_p}:xfrm"), &[], vec![])));
        }
        e
    } else {
        let tag = if e.tag() == "grpSp" { "grpSpPr" } else { "spPr" };
        if child_mut(e, tag).is_none() {
            let pos = e.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag().starts_with("nv"))).map(|i| i + 1).unwrap_or(0);
            e.kids.insert(pos, Node::El(el(&format!("{prefix_p}:{tag}"), &[], vec![])));
        }
        child_mut(e, tag).unwrap()
    };
    let name = if frame { "xfrm" } else { "xfrm" };
    let q = if frame { format!("{prefix_p}:xfrm") } else { "a:xfrm".to_string() };
    if child_mut(holder, name).is_none() {
        holder.kids.insert(0, Node::El(el(&q, &[], vec![])));
    }
    let f = child_mut(holder, name).unwrap();
    if x.rot != 0 {
        set_attr(f, "rot", &x.rot.to_string());
    } else {
        del_attr(f, "rot");
    }
    for (k, on) in [("flipH", x.flip_h), ("flipV", x.flip_v)] {
        if on {
            set_attr(f, k, "1");
        } else {
            del_attr(f, k);
        }
    }
    let mut put = |tag: &str, a: [(&str, Emu); 2]| {
        if child_mut(f, tag).is_none() {
            let pos = if tag == "off" { 0 } else { f.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "off")).map(|i| i + 1).unwrap_or(0) };
            f.kids.insert(pos, Node::El(el(&format!("a:{tag}"), &[], vec![])));
        }
        let c = child_mut(f, tag).unwrap();
        for (k, v) in a {
            set_attr(c, k, &v.to_string());
        }
    };
    put("off", [("x", x.x), ("y", x.y)]);
    put("ext", [("cx", x.cx), ("cy", x.cy)]);
    if let Some([ox, oy, cx, cy]) = group {
        put("chOff", [("x", *ox), ("y", *oy)]);
        put("chExt", [("cx", *cx), ("cy", *cy)]);
    }
}

pub fn shape_el(s: &Shape) -> El {
    let mut e = s.raw.clone();
    if let Some(x) = &s.xfrm {
        set_xfrm(&mut e, x, None);
    }
    match &s.kind {
        Kind::Group { kids } => {
            let at = e.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "extLst")).unwrap_or(e.kids.len());
            let els: Vec<Node> = kids.iter().map(|k| Node::El(shape_el(k))).collect();
            e.kids.splice(at..at, els);
        }
        Kind::Table(tb) => {
            if let Some(t) = find_mut(&mut e, "tbl") {
                let mut ri = 0;
                for n in &mut t.kids {
                    if let Node::El(tr) = n {
                        if tr.tag() != "tr" {
                            continue;
                        }
                        let mut ci = 0;
                        for n in &mut tr.kids {
                            if let Node::El(tc) = n {
                                if tc.tag() != "tc" {
                                    continue;
                                }
                                if let Some(Some(body)) = tb.rows.get(ri).and_then(|r| r.get(ci)) {
                                    let new = text_el("a:txBody", body);
                                    match tc.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "txBody")) {
                                        Some(i) => {
                                            let name = match &tc.kids[i] {
                                                Node::El(old) => old.name.clone(),
                                                _ => new.name.clone(),
                                            };
                                            let mut new = new;
                                            new.name = name;
                                            tc.kids[i] = Node::El(new);
                                        }
                                        None => tc.kids.insert(0, Node::El(new)),
                                    }
                                }
                                ci += 1;
                            }
                        }
                        ri += 1;
                    }
                }
            }
        }
        _ => {}
    }
    if let Some(t) = &s.text {
        if !matches!(s.kind, Kind::Table(_) | Kind::Group { .. }) {
            let prefix = e.name.split(':').next().filter(|_| e.name.contains(':')).unwrap_or("p");
            let new = text_el(&format!("{prefix}:txBody"), t);
            match e.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "txBody")) {
                Some(i) => e.kids[i] = Node::El(new),
                None => {
                    let at = e.kids.iter().rposition(|n| matches!(n, Node::El(c) if matches!(c.tag(), "nvSpPr" | "spPr" | "style"))).map(|i| i + 1).unwrap_or(e.kids.len());
                    e.kids.insert(at, Node::El(new));
                }
            }
        }
    }
    e
}

/// The group's child-space box, kept from the original `a:xfrm`.
fn page_el(p: &Page) -> El {
    let mut root = p.root.clone();
    let tree = find_mut(&mut root, "spTree");
    if let Some(tree) = tree {
        let at = tree.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "extLst")).unwrap_or(tree.kids.len());
        let els: Vec<Node> = p.shapes.iter().map(|s| Node::El(shape_el(s))).collect();
        tree.kids.splice(at..at, els);
    }
    root
}

fn page_bytes(p: &Page) -> Vec<u8> {
    if !p.dirty {
        if let Some(o) = &p.orig {
            return o.clone();
        }
    }
    let mut s = String::from(DECL);
    page_el(p).write(&mut s);
    s.into_bytes()
}

// ---- relationships and content types ----------------------------------------------------

fn rels_bytes(rels: &[Rel]) -> Vec<u8> {
    let kids = rels
        .iter()
        .map(|r| {
            let full = if r.full.is_empty() { format!("{REL_BASE}{}", r.typ) } else { r.full.clone() };
            let mut a = vec![("Id", r.id.as_str()), ("Type", full.as_str()), ("Target", r.target.as_str())];
            if r.external {
                a.push(("TargetMode", "External"));
            }
            el("Relationship", &a, vec![])
        })
        .collect();
    let mut s = String::from(DECL);
    el("Relationships", &[("xmlns", REL_NS)], kids).write(&mut s);
    s.into_bytes()
}

fn mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

const SLIDE_CT: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const LAYOUT_CT: &str = "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
const MASTER_CT: &str = "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
const THEME_CT: &str = "application/vnd.openxmlformats-officedocument.theme+xml";

// ---- the package ------------------------------------------------------------------------

/// The deck as a pptx file.
pub fn save(deck: &Deck) -> Result<Vec<u8>, String> {
    let fresh = !deck.parts.iter().any(|(k, _)| k == "[Content_Types].xml");
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let has = |name: &str| deck.parts.iter().any(|(k, _)| k == name);
    let live_slides: Vec<&str> = deck.slides.iter().map(|s| s.part.as_str()).collect();
    let gone: Vec<&String> = deck.orig_slides.iter().filter(|p| !live_slides.contains(&p.as_str())).collect();

    // Parts that go with a deleted slide: its rels, and its notes page unless a kept slide uses it.
    let mut dropped: Vec<String> = Vec::new();
    for g in &gone {
        dropped.push((*g).clone());
        dropped.push(rels_part(g));
        if let Some((_, b)) = deck.parts.iter().find(|(k, _)| *k == rels_part(g)) {
            for r in parse_rels(b).iter().filter(|r| r.typ == "notesSlide") {
                let n = resolve(g, &r.target);
                if !deck.slides.iter().any(|s| s.notes.part.as_deref() == Some(n.as_str())) {
                    dropped.push(rels_part(&n));
                    dropped.push(n);
                }
            }
        }
    }

    // Chart parts made in this session that undo left without a shape.
    let unused: Vec<String> = deck
        .new_charts
        .iter()
        .filter(|c| {
            !deck.slides.iter().any(|s| {
                s.shapes.iter().any(|sh| {
                    let rid = sh.raw.find("chart").and_then(|c| c.qattr("r:id"));
                    matches!(sh.kind, Kind::Chart(_)) && s.rels.iter().any(|r| Some(r.id.as_str()) == rid && resolve(&s.part, &r.target) == **c)
                })
            })
        })
        .cloned()
        .collect();
    dropped.extend(unused.iter().cloned());

    // presentation.xml: its name, from the root relationships.
    let pres_name = if fresh {
        "ppt/presentation.xml".to_string()
    } else {
        deck.parts
            .iter()
            .find(|(k, _)| k == "_rels/.rels")
            .and_then(|(_, b)| parse_rels(b).into_iter().find(|r| r.typ == "officeDocument").map(|r| resolve("", &r.target)))
            .unwrap_or_else(|| "ppt/presentation.xml".into())
    };
    let pres_rels_name = rels_part(&pres_name);
    let plan = notes_plan(deck, fresh, &pres_name);
    let slides_changed = live_slides.iter().map(|s| s.to_string()).collect::<Vec<_>>() != deck.orig_slides || deck.slides.iter().any(|s| !has(&s.part) && !fresh);
    let size_changed = deck.size != deck.orig_size;
    let notes_added = plan.pres_rel.is_some();

    // Page bytes, by part name.
    let mut pages: Vec<(String, Vec<u8>, Option<Vec<u8>>)> = Vec::new();
    for (si, p) in deck.masters.iter().chain(&deck.layouts).chain(&deck.slides).enumerate() {
        let kept: Vec<Rel> = p.rels.iter().filter(|r| !unused.contains(&resolve(&p.part, &r.target))).cloned().collect();
        let pruned = kept.len() != p.rels.len();
        let extra = si.checked_sub(deck.masters.len() + deck.layouts.len()).and_then(|k| plan.slide_rel.get(&k));
        let rels = if let Some(r) = extra {
            let mut v = kept.clone();
            v.push(r.clone());
            Some(rels_bytes(&v))
        } else {
            (p.rels_dirty || pruned || !has(&rels_part(&p.part))).then(|| rels_bytes(&kept)).filter(|_| !kept.is_empty() || p.rels_dirty || pruned)
        };
        pages.push((p.part.clone(), page_bytes(p), rels));
    }
    // Notes pages edited in place.
    let mut notes_new: Vec<(String, Vec<u8>)> = Vec::new();
    for s in &deck.slides {
        if let (Some(part), true) = (&s.notes.part, s.notes.text != s.notes.orig) {
            if let Some((_, b)) = deck.parts.iter().find(|(k, _)| k == part) {
                let mut root = xml::parse(b)?;
                set_notes_text(&mut root, &s.notes.text);
                let mut x = String::from(DECL);
                root.write(&mut x);
                notes_new.push((part.clone(), x.into_bytes()));
            }
        }
    }

    // Walk the original parts in order.
    for (name, bytes) in &deck.parts {
        if dropped.contains(name) {
            continue;
        }
        if let Some((_, b, _)) = pages.iter().find(|(n, _, _)| n == name) {
            out.push((name.clone(), b.clone()));
        } else if let Some((_, rb)) = pages.iter().find(|(n, _, r)| rels_part(n) == *name && r.is_some()).map(|(n, _, r)| (n, r.clone().unwrap())) {
            out.push((name.clone(), rb));
        } else if let Some((_, b)) = notes_new.iter().find(|(n, _)| n == name) {
            out.push((name.clone(), b.clone()));
        } else if *name == pres_name && (slides_changed || size_changed || notes_added) {
            out.push((name.clone(), presentation_bytes(deck, bytes, plan.pres_rel.as_ref())?));
        } else if *name == pres_rels_name && (slides_changed || notes_added) {
            out.push((name.clone(), presentation_rels(deck, bytes, &pres_name, plan.pres_rel.as_ref())));
        } else if name == "[Content_Types].xml" {
            out.push((name.clone(), content_types(deck, bytes, &dropped, &plan.overrides)?));
        } else {
            out.push((name.clone(), bytes.clone()));
        }
    }
    // Pages that were not in the package (new slides, a new deck's master and layouts).
    for (n, b, r) in &pages {
        if !has(n) {
            out.push((n.clone(), b.clone()));
        }
        if let Some(r) = r {
            if !has(&rels_part(n)) {
                out.push((rels_part(n), r.clone()));
            }
        }
    }
    out.extend(plan.new_parts.iter().cloned());
    if fresh {
        out.extend(scaffold(deck, plan.pres_rel.as_ref())?);
        out.push(("[Content_Types].xml".into(), content_types(deck, b"", &dropped, &plan.overrides)?));
        // Content types first, as Office writes it.
        let last = out.len() - 1;
        out.swap(0, last);
    }
    // Images added in this session (a fresh deck has them in `parts`, which is not "fresh").
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (n, b) in &out {
        z.start_file(n.as_str(), opts).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut z, b).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

/// The notes page's body placeholder gets `text` as paragraphs.
fn set_notes_text(root: &mut El, text: &str) {
    fn body_sp(e: &mut El) -> Option<&mut El> {
        let is = e.tag() == "sp" && e.find("ph").is_some_and(|p| p.attr("type") == Some("body"));
        if is {
            return Some(e);
        }
        for n in &mut e.kids {
            if let Node::El(c) = n {
                if let Some(f) = body_sp(c) {
                    return Some(f);
                }
            }
        }
        None
    }
    if let Some(sp) = body_sp(root) {
        let mut tb = sp.child("txBody").map(super::pptx::read_text).unwrap_or_else(TextBody::empty);
        tb.set_plain(text);
        let new = text_el("p:txBody", &tb);
        match sp.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "txBody")) {
            Some(i) => sp.kids[i] = Node::El(new),
            None => sp.kids.push(Node::El(new)),
        }
    }
}

fn presentation_bytes(deck: &Deck, orig: &[u8], notes_master: Option<&Rel>) -> Result<Vec<u8>, String> {
    let mut root = xml::parse(orig)?;
    if deck.size != deck.orig_size {
        if let Some(sz) = child_mut(&mut root, "sldSz") {
            set_attr(sz, "cx", &deck.size.0.to_string());
            set_attr(sz, "cy", &deck.size.1.to_string());
            del_attr(sz, "type");
        }
    }
    if let Some(nm) = notes_master {
        if root.child("notesMasterIdLst").is_none() {
            let at = root.kids.iter().rposition(|n| matches!(n, Node::El(c) if c.tag() == "sldMasterIdLst")).map(|i| i + 1).unwrap_or(0);
            root.kids.insert(at, Node::El(el("p:notesMasterIdLst", &[], vec![el("p:notesMasterId", &[("r:id", &nm.id)], vec![])])));
        }
    }
    let list = el("p:sldIdLst", &[], deck.slides.iter().map(|s| el("p:sldId", &[("id", &s.sld_id.to_string()), ("r:id", &s.rid)], vec![])).collect());
    match root.kids.iter().position(|n| matches!(n, Node::El(c) if c.tag() == "sldIdLst")) {
        Some(i) => root.kids[i] = Node::El(list),
        None => {
            let at = root.kids.iter().rposition(|n| matches!(n, Node::El(c) if matches!(c.tag(), "sldMasterIdLst" | "notesMasterIdLst" | "handoutMasterIdLst"))).map(|i| i + 1).unwrap_or(0);
            root.kids.insert(at, Node::El(list));
        }
    }
    let mut s = String::from(DECL);
    root.write(&mut s);
    Ok(s.into_bytes())
}

fn presentation_rels(deck: &Deck, orig: &[u8], pres: &str, notes_master: Option<&Rel>) -> Vec<u8> {
    let mut rels = parse_rels(orig);
    // Keep the full type of what was read.
    if let Ok(root) = xml::parse(orig) {
        for (r, e) in rels.iter_mut().zip(root.children("Relationship")) {
            r.full = e.attr("Type").unwrap_or("").to_string();
        }
    }
    let live: Vec<String> = deck.slides.iter().map(|s| s.rid.clone()).collect();
    rels.retain(|r| r.typ != "slide" || live.contains(&r.id));
    for s in &deck.slides {
        if !rels.iter().any(|r| r.id == s.rid) {
            let target = s.part.strip_prefix(&format!("{}/", pres.rsplit_once('/').map(|(d, _)| d).unwrap_or(""))).unwrap_or(&s.part).to_string();
            rels.push(Rel { id: s.rid.clone(), typ: "slide".into(), full: String::new(), target, external: false });
        }
    }
    if let Some(nm) = notes_master {
        rels.push(nm.clone());
    }
    rels_bytes(&rels)
}

fn content_types(deck: &Deck, orig: &[u8], dropped: &[String], extra: &[(String, &'static str)]) -> Result<Vec<u8>, String> {
    let mut root = if orig.is_empty() { el("Types", &[("xmlns", CT_NS)], vec![]) } else { xml::parse(orig)? };
    root.kids.retain(|n| !matches!(n, Node::El(c) if c.tag() == "Override" && c.attr("PartName").is_some_and(|p| dropped.iter().any(|d| format!("/{d}") == p))));
    let has_override = |root: &El, part: &str| root.children("Override").any(|c| c.attr("PartName") == Some(&format!("/{part}")));
    let mut add = Vec::new();
    for (pages, ct) in [(&deck.masters, MASTER_CT), (&deck.layouts, LAYOUT_CT), (&deck.slides, SLIDE_CT)] {
        for p in pages {
            if !has_override(&root, &p.part) {
                add.push(el("Override", &[("PartName", &format!("/{}", p.part)), ("ContentType", ct)], vec![]));
            }
        }
    }
    for (part, ct) in extra {
        if !has_override(&root, part) {
            add.push(el("Override", &[("PartName", &format!("/{part}")), ("ContentType", ct)], vec![]));
        }
    }
    for (k, _) in &deck.parts {
        if k.starts_with("ppt/charts/chart") && k.ends_with(".xml") && !dropped.contains(k) && !has_override(&root, k) {
            add.push(el("Override", &[("PartName", &format!("/{k}")), ("ContentType", "application/vnd.openxmlformats-officedocument.drawingml.chart+xml")], vec![]));
        }
    }
    for t in &deck.themes {
        if !has_override(&root, &t.part) {
            add.push(el("Override", &[("PartName", &format!("/{}", t.part)), ("ContentType", THEME_CT)], vec![]));
        }
    }
    if orig.is_empty() {
        add.push(el("Override", &[("PartName", "/ppt/presentation.xml"), ("ContentType", "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml")], vec![]));
        for (e, m) in [("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml")] {
            add.push(el("Default", &[("Extension", e), ("ContentType", m)], vec![]));
        }
    }
    let mut exts: Vec<String> = deck.parts.iter().filter_map(|(k, _)| k.strip_prefix("ppt/media/")?.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())).collect();
    exts.sort();
    exts.dedup();
    for e in exts {
        let covered = root.children("Default").any(|c| c.attr("Extension").is_some_and(|x| x.eq_ignore_ascii_case(&e)));
        if let (false, Some(m)) = (covered, mime(&e)) {
            add.push(el("Default", &[("Extension", &e), ("ContentType", m)], vec![]));
        }
    }
    // Defaults come before overrides.
    let (mut defaults, others): (Vec<Node>, Vec<Node>) = add.into_iter().map(Node::El).partition(|n| matches!(n, Node::El(c) if c.tag() == "Default"));
    let at = root.kids.iter().rposition(|n| matches!(n, Node::El(c) if c.tag() == "Default")).map(|i| i + 1).unwrap_or(0);
    root.kids.splice(at..at, defaults.drain(..));
    root.kids.extend(others);
    let mut s = String::from(DECL);
    root.write(&mut s);
    Ok(s.into_bytes())
}

/// The parts a new deck needs besides its pages: root relationships, presentation.xml and its
/// relationships, and the theme.
fn scaffold(deck: &Deck, notes_master: Option<&Rel>) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut v = Vec::new();
    v.push(("_rels/.rels".to_string(), rels_bytes(&[Rel { id: "rId1".into(), typ: "officeDocument".into(), full: String::new(), target: "ppt/presentation.xml".into(), external: false }])));
    let mut rels = vec![];
    for (i, _) in deck.masters.iter().enumerate() {
        rels.push(Rel { id: format!("rId{}", i + 1), typ: "slideMaster".into(), full: String::new(), target: format!("slideMasters/slideMaster{}.xml", i + 1), external: false });
    }
    rels.push(Rel { id: "rId90".into(), typ: "theme".into(), full: String::new(), target: "theme/theme1.xml".into(), external: false });
    for s in &deck.slides {
        rels.push(Rel { id: s.rid.clone(), typ: "slide".into(), full: String::new(), target: s.part.trim_start_matches("ppt/").to_string(), external: false });
    }
    if let Some(nm) = notes_master {
        rels.push(nm.clone());
    }
    v.push(("ppt/_rels/presentation.xml.rels".to_string(), rels_bytes(&rels)));
    let masters = el("p:sldMasterIdLst", &[], deck.masters.iter().enumerate().map(|(i, _)| el("p:sldMasterId", &[("id", &(2147483648u32 + i as u32 * 100).to_string()), ("r:id", &format!("rId{}", i + 1))], vec![])).collect());
    let slides = el("p:sldIdLst", &[], deck.slides.iter().map(|s| el("p:sldId", &[("id", &s.sld_id.to_string()), ("r:id", &s.rid)], vec![])).collect());
    let pres = el(
        "p:presentation",
        &[("xmlns:a", "http://schemas.openxmlformats.org/drawingml/2006/main"), ("xmlns:r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships"), ("xmlns:p", "http://schemas.openxmlformats.org/presentationml/2006/main"), ("saveSubsetFonts", "1")],
        vec![masters].into_iter().chain(notes_master.map(|nm| el("p:notesMasterIdLst", &[], vec![el("p:notesMasterId", &[("r:id", &nm.id)], vec![])]))).chain([slides, el("p:sldSz", &[("cx", &deck.size.0.to_string()), ("cy", &deck.size.1.to_string())], vec![]), el("p:notesSz", &[("cx", "6858000"), ("cy", "9144000")], vec![])]).collect(),
    );
    let mut s = String::from(DECL);
    pres.write(&mut s);
    v.push(("ppt/presentation.xml".to_string(), s.into_bytes()));
    for t in &deck.themes {
        v.push((t.part.clone(), crate::themes::theme_xml(t).into_bytes()));
    }
    Ok(v)
}

// ---- notes for slides that have none -------------------------------------------------------

struct NotesPlan {
    new_parts: Vec<(String, Vec<u8>)>,
    /// Slide index -> the relationship to its new notes page.
    slide_rel: std::collections::HashMap<usize, Rel>,
    /// The notes master's relationship in presentation.xml.rels, when the package had none.
    pres_rel: Option<Rel>,
    overrides: Vec<(String, &'static str)>,
}

const NOTES_CT: &str = "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml";
const NOTES_MASTER_CT: &str = "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml";
const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

fn notes_master_xml() -> String {
    format!(
        r#"{DECL}<p:notesMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image Placeholder 1"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg" idx="2"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="1143000"/><a:ext cx="5486400" cy="3086100"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes Placeholder 2"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" sz="quarter" idx="3"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="4400550"/><a:ext cx="5486400" cy="3600450"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0"/><a:lstStyle/><a:p><a:pPr lvl="0"/><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:notesStyle><a:lvl1pPr marL="0" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:defRPr sz="1200" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/></a:defRPr></a:lvl1pPr></p:notesStyle></p:notesMaster>"#
    )
}

fn notes_slide_xml(text: &str) -> String {
    let mut tb = TextBody::empty();
    tb.set_plain(text);
    let mut body = String::new();
    text_el("p:txBody", &tb).write(&mut body);
    format!(
        r#"{DECL}<p:notes {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image Placeholder 1"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes Placeholder 2"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/>{body}</p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"#
    )
}

/// Slides with notes text but no notes page get one, and the package gets a notes master when
/// it has none: PowerPoint needs both.
fn has_part(deck: &Deck, plan: &NotesPlan, n: &str) -> bool {
    deck.parts.iter().any(|(k, _)| k == n) || plan.new_parts.iter().any(|(k, _)| k == n)
}

fn notes_plan(deck: &Deck, fresh: bool, pres_name: &str) -> NotesPlan {
    let mut plan = NotesPlan { new_parts: vec![], slide_rel: Default::default(), pres_rel: None, overrides: vec![] };
    let need: Vec<usize> = deck.slides.iter().enumerate().filter(|(_, s)| s.notes.part.is_none() && !s.notes.text.trim().is_empty() && !s.readonly).map(|(i, _)| i).collect();
    if need.is_empty() {
        return plan;
    }
    // An existing notes master?
    let existing = (!fresh).then(|| deck.parts.iter().find(|(k, _)| *k == rels_part(pres_name)).map(|(_, b)| parse_rels(b))).flatten().and_then(|r| r.into_iter().find(|r| r.typ == "notesMaster")).map(|r| resolve(pres_name, &r.target));
    let master = match existing {
        Some(m) => m,
        None => {
            let m = "ppt/notesMasters/notesMaster1.xml".to_string();
            let mut k = 1;
            let theme = loop {
                let t = format!("ppt/theme/theme{k}.xml");
                if !has_part(deck, &plan, &t) && !deck.themes.iter().any(|th| th.part == t) {
                    break t;
                }
                k += 1;
            };
            let theme_bytes = deck.themes.first().map(|t| deck.parts.iter().find(|(n, _)| *n == t.part).map(|(_, b)| b.clone()).unwrap_or_else(|| crate::themes::theme_xml(t).into_bytes())).unwrap_or_default();
            plan.new_parts.push((m.clone(), notes_master_xml().into_bytes()));
            plan.new_parts.push((rels_part(&m), rels_bytes(&[Rel { id: "rId1".into(), typ: "theme".into(), full: String::new(), target: format!("../theme/{}", theme.rsplit('/').next().unwrap()), external: false }])));
            plan.new_parts.push((theme.clone(), theme_bytes));
            plan.overrides.push((m.clone(), NOTES_MASTER_CT));
            plan.overrides.push((theme, THEME_CT));
            let dir = pres_name.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            plan.pres_rel = Some(Rel { id: "rIdNotesMaster".into(), typ: "notesMaster".into(), full: String::new(), target: m.strip_prefix(&format!("{dir}/")).unwrap_or(&m).to_string(), external: false });
            m
        }
    };
    for i in need {
        let s = &deck.slides[i];
        let n = s.part.rsplit('/').next().and_then(|f| f.strip_prefix("slide")).and_then(|f| f.strip_suffix(".xml")).and_then(|f| f.parse::<u32>().ok()).unwrap_or(i as u32 + 1);
        let mut k = n;
        let part = loop {
            let p = format!("ppt/notesSlides/notesSlide{k}.xml");
            if !has_part(deck, &plan, &p) {
                break p;
            }
            k += 1;
        };
        let rel_to = |from: &str, to: &str| -> String {
            // Both are under ppt/<dir>/: "../<dir>/<file>".
            let _ = from;
            format!("../{}", to.strip_prefix("ppt/").unwrap_or(to))
        };
        plan.new_parts.push((part.clone(), notes_slide_xml(&s.notes.text).into_bytes()));
        plan.new_parts.push((rels_part(&part), rels_bytes(&[Rel { id: "rId1".into(), typ: "notesMaster".into(), full: String::new(), target: rel_to(&part, &master), external: false }, Rel { id: "rId2".into(), typ: "slide".into(), full: String::new(), target: rel_to(&part, &s.part), external: false }])));
        plan.overrides.push((part.clone(), NOTES_CT));
        plan.slide_rel.insert(i, Rel { id: "rIdNotes1".into(), typ: "notesSlide".into(), full: String::new(), target: rel_to(&s.part, &part), external: false });
    }
    plan
}
