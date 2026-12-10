//! Transitions and click animations, kept simple.
//!
//! A slide's `p:transition` and `p:timing` are read from its XML into small values, and written
//! back only when the user changes them. Anything else a deck holds (other transition types,
//! emphasis and exit effects, motion paths) stays in the XML untouched, and plays as a cut or as
//! "appear".

use crate::xml::{El, Node};
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TKind {
    Fade,
    Push,
    Wipe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trans {
    pub kind: TKind,
    pub ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eff {
    Appear,
    Fade,
}

/// The effects that play together on one click: (shape id, effect).
pub type Step = Vec<(u32, Eff)>;

pub const FADE_MS: u32 = 500;

fn kind_of(e: &El) -> Option<TKind> {
    e.els().find_map(|c| match c.tag() {
        "fade" => Some(TKind::Fade),
        "push" => Some(TKind::Push),
        "wipe" => Some(TKind::Wipe),
        _ => None,
    })
}

/// The slide's transition, when it is a fade, push or wipe. PowerPoint wraps newer ones in
/// `mc:AlternateContent`; the first `p:transition` found is the one played.
pub fn read_transition(root: &El) -> Option<Trans> {
    let t = root.find("transition")?;
    let ms = t
        .attrs
        .iter()
        .find(|(k, _)| k.ends_with(":dur"))
        .and_then(|(_, v)| v.parse::<u32>().ok())
        .unwrap_or(match t.attr("spd") {
            Some("fast") => 500,
            Some("slow") => 1000,
            _ => 750,
        });
    Some(Trans { kind: kind_of(t)?, ms: ms.clamp(100, 5000) })
}

fn is_extra(n: &Node) -> bool {
    match n {
        Node::El(e) => e.tag() == "transition" || e.tag() == "timing" || (e.tag() == "AlternateContent" && e.find("transition").is_some()),
        _ => false,
    }
}

/// The transition and timing nodes of a slide root, in file order.
pub fn extras(root: &El) -> Vec<Node> {
    root.kids.iter().filter(|n| is_extra(n)).cloned().collect()
}

/// Replaces the slide's transition and timing nodes (after `clrMapOvr`, where the schema wants them).
pub fn set_extras(root: &mut El, nodes: Vec<Node>) {
    root.kids.retain(|n| !is_extra(n));
    let at = root.kids.iter().rposition(|n| matches!(n, Node::El(e) if e.tag() == "clrMapOvr" || e.tag() == "cSld")).map(|i| i + 1).unwrap_or(root.kids.len());
    root.kids.splice(at..at, nodes);
}

fn el(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() }
}

/// The extras with the transition set (or removed), the timing kept.
pub fn with_transition(root: &El, t: Option<Trans>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    if let Some(t) = t {
        let spd = if t.ms <= 500 { "fast" } else if t.ms >= 1000 { "slow" } else { "med" };
        let (tag, attrs): (&str, Vec<(&str, &str)>) = match t.kind {
            TKind::Fade => ("p:fade", vec![]),
            TKind::Push => ("p:push", vec![("dir", "l")]),
            TKind::Wipe => ("p:wipe", vec![("dir", "l")]),
        };
        out.push(Node::El(el("p:transition", &[("spd", spd)], vec![el(tag, &attrs, vec![])])));
    }
    out.extend(extras(root).into_iter().filter(|n| matches!(n, Node::El(e) if e.tag() == "timing")));
    out
}

/// The extras with the click effects set, the transition kept. An empty list removes the timing.
pub fn with_steps(root: &El, steps: &[Step]) -> Vec<Node> {
    let mut out: Vec<Node> = extras(root).into_iter().filter(|n| !matches!(n, Node::El(e) if e.tag() == "timing")).collect();
    if !steps.is_empty() {
        out.push(Node::El(timing_el(steps)));
    }
    out
}

/// The click effects: every entrance effect in the main sequence, grouped by click. "With" and
/// "after previous" effects join the click they follow. Presets other than Fade (10) play as appear.
pub fn read_steps(root: &El) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    let Some(timing) = root.child("timing") else { return steps };
    let mut all = Vec::new();
    timing.find_all("cTn", &mut all);
    for c in all {
        if c.attr("presetClass") != Some("entr") {
            continue;
        }
        let Some(id) = c.find("spTgt").and_then(|t| t.attr("spid")).and_then(|v| v.parse::<u32>().ok()) else { continue };
        let eff = if c.attr("presetID") == Some("10") { Eff::Fade } else { Eff::Appear };
        match (c.attr("nodeType"), steps.last_mut()) {
            (Some("withEffect" | "afterEffect"), Some(last)) => last.push((id, eff)),
            _ => steps.push(vec![(id, eff)]),
        }
    }
    steps
}

fn timing_el(steps: &[Step]) -> El {
    let mut n = 2u32;
    let mut next = || {
        n += 1;
        n.to_string()
    };
    let mut clicks = Vec::new();
    for step in steps {
        let mut effects = Vec::new();
        for (k, (id, eff)) in step.iter().enumerate() {
            let sp = id.to_string();
            let tgt = |_: ()| el("p:tgtEl", &[], vec![el("p:spTgt", &[("spid", &sp)], vec![])]);
            let set = el(
                "p:set",
                &[],
                vec![
                    el("p:cBhvr", &[], vec![el("p:cTn", &[("id", &next()), ("dur", "1"), ("fill", "hold")], vec![el("p:stCondLst", &[], vec![el("p:cond", &[("delay", "0")], vec![])])]), tgt(()), el("p:attrNameLst", &[], vec![El { name: "p:attrName".into(), attrs: vec![], kids: vec![Node::Text("style.visibility".into())] }])]),
                    el("p:to", &[], vec![el("p:strVal", &[("val", "visible")], vec![])]),
                ],
            );
            let mut kids = vec![set];
            if *eff == Eff::Fade {
                kids.push(el("p:animEffect", &[("transition", "in"), ("filter", "fade")], vec![el("p:cBhvr", &[], vec![el("p:cTn", &[("id", &next()), ("dur", &FADE_MS.to_string())], vec![]), tgt(())])]));
            }
            let (preset, node) = (if *eff == Eff::Fade { "10" } else { "1" }, if k == 0 { "clickEffect" } else { "withEffect" });
            effects.push(el("p:par", &[], vec![el("p:cTn", &[("id", &next()), ("presetID", preset), ("presetClass", "entr"), ("presetSubtype", "0"), ("fill", "hold"), ("grpId", "0"), ("nodeType", node)], vec![el("p:stCondLst", &[], vec![el("p:cond", &[("delay", "0")], vec![])]), el("p:childTnLst", &[], kids)])]));
        }
        let inner = el("p:par", &[], vec![el("p:cTn", &[("id", &next()), ("fill", "hold")], vec![el("p:stCondLst", &[], vec![el("p:cond", &[("delay", "0")], vec![])]), el("p:childTnLst", &[], effects)])]);
        clicks.push(el("p:par", &[], vec![el("p:cTn", &[("id", &next()), ("fill", "hold")], vec![el("p:stCondLst", &[], vec![el("p:cond", &[("delay", "indefinite")], vec![])]), el("p:childTnLst", &[], vec![inner])])]));
    }
    let seq = el(
        "p:seq",
        &[("concurrent", "1"), ("nextAc", "seek")],
        vec![
            el("p:cTn", &[("id", "2"), ("dur", "indefinite"), ("nodeType", "mainSeq")], vec![el("p:childTnLst", &[], clicks)]),
            el("p:prevCondLst", &[], vec![el("p:cond", &[("evt", "onPrev"), ("delay", "0")], vec![el("p:tgtEl", &[], vec![el("p:sldTgt", &[], vec![])])])]),
            el("p:nextCondLst", &[], vec![el("p:cond", &[("evt", "onNext"), ("delay", "0")], vec![el("p:tgtEl", &[], vec![el("p:sldTgt", &[], vec![])])])]),
        ],
    );
    el("p:timing", &[], vec![el("p:tnLst", &[], vec![el("p:par", &[], vec![el("p:cTn", &[("id", "1"), ("dur", "indefinite"), ("restart", "never"), ("nodeType", "tmRoot")], vec![el("p:childTnLst", &[], vec![seq])])])])])
}

/// Eased progress, 0 to 1.
pub fn ease(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// One frame of a transition from `a` to `b` at progress `p` (0 to 1, already eased). The
/// pictures must be the same size; premultiplied RGBA, as tiny-skia keeps them.
pub fn compose(a: &Pixmap, b: &Pixmap, kind: TKind, p: f32) -> Pixmap {
    let (w, h) = (a.width() as usize, a.height() as usize);
    let mut out = Pixmap::new(a.width(), a.height()).expect("a frame");
    if b.width() as usize != w || b.height() as usize != h {
        return a.clone();
    }
    let (pa, pb) = (a.data(), b.data());
    let o = out.data_mut();
    let p = p.clamp(0.0, 1.0);
    match kind {
        TKind::Fade => {
            let t = (p * 256.0) as u32;
            for i in 0..o.len() {
                o[i] = ((pa[i] as u32 * (256 - t) + pb[i] as u32 * t) >> 8) as u8;
            }
        }
        TKind::Push => {
            // The new slide comes in from the right and pushes the old one out to the left.
            let shift = (p * w as f32).round() as usize;
            for y in 0..h {
                let row = y * w * 4;
                let keep = w - shift;
                o[row..row + keep * 4].copy_from_slice(&pa[row + shift * 4..row + w * 4]);
                o[row + keep * 4..row + w * 4].copy_from_slice(&pb[row..row + shift * 4]);
            }
        }
        TKind::Wipe => {
            let edge = (p * w as f32).round() as usize;
            for y in 0..h {
                let row = y * w * 4;
                o[row..row + edge * 4].copy_from_slice(&pb[row..row + edge * 4]);
                o[row + edge * 4..row + w * 4].copy_from_slice(&pa[row + edge * 4..row + w * 4]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    const SLD: &str = r#"<p:sld xmlns:a="a" xmlns:p="p"><p:cSld><p:spTree/></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#;

    fn root() -> El {
        parse(SLD.as_bytes()).unwrap()
    }

    #[test]
    fn transitions_round_trip_and_unknown_ones_play_as_a_cut() {
        let mut r = root();
        assert_eq!(read_transition(&r), None);
        let t = Trans { kind: TKind::Push, ms: 750 };
        let nodes = with_transition(&r, Some(t));
        set_extras(&mut r, nodes);
        assert_eq!(read_transition(&r), Some(t));
        // After clrMapOvr, as the schema wants.
        let tags: Vec<&str> = r.els().map(|e| e.tag()).collect();
        assert_eq!(tags, ["cSld", "clrMapOvr", "transition"]);
        // Dissolve is not modelled: no transition, and it is kept until the user picks another.
        let d = parse(br#"<p:sld xmlns:p="p"><p:cSld/><p:transition spd="slow"><p:dissolve/></p:transition></p:sld>"#).unwrap();
        assert_eq!(read_transition(&d), None);
        assert_eq!(extras(&d).len(), 1);
        // Removing it.
        let mut r2 = r.clone();
        let nodes = with_transition(&r2, None);
        set_extras(&mut r2, nodes);
        assert_eq!(read_transition(&r2), None);
        // PowerPoint's alternate-content wrapper, with p14:dur.
        let ac = parse(br#"<p:sld xmlns:p="p" xmlns:mc="mc" xmlns:p14="p14"><p:cSld/><mc:AlternateContent><mc:Choice Requires="p14"><p:transition spd="med" p14:dur="2000"><p:fade/></p:transition></mc:Choice><mc:Fallback><p:transition spd="slow"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent></p:sld>"#).unwrap();
        assert_eq!(read_transition(&ac), Some(Trans { kind: TKind::Fade, ms: 2000 }));
        let mut ac2 = ac.clone();
        let nodes = with_transition(&ac2, Some(Trans { kind: TKind::Wipe, ms: 500 }));
        set_extras(&mut ac2, nodes);
        assert_eq!(read_transition(&ac2), Some(Trans { kind: TKind::Wipe, ms: 500 }));
        assert!(ac2.find("AlternateContent").is_none());
    }

    #[test]
    fn click_effects_round_trip() {
        let mut r = root();
        let steps: Vec<Step> = vec![vec![(4, Eff::Appear)], vec![(5, Eff::Fade), (6, Eff::Fade)], vec![(7, Eff::Appear)]];
        let nodes = with_steps(&r, &steps);
        set_extras(&mut r, nodes);
        assert_eq!(read_steps(&r), steps);
        // The result is XML that parses again as it was written.
        let again = parse(r.to_xml().as_bytes()).unwrap();
        assert_eq!(read_steps(&again), steps);
        // A transition set later keeps the timing, and the other way round.
        let nodes = with_transition(&r, Some(Trans { kind: TKind::Fade, ms: 750 }));
        set_extras(&mut r, nodes);
        assert_eq!(read_steps(&r), steps);
        let nodes = with_steps(&r, &[]);
        set_extras(&mut r, nodes);
        assert!(read_steps(&r).is_empty() && read_transition(&r).is_some());
    }

    #[test]
    fn other_entrance_presets_play_as_appear() {
        let r = parse(br#"<p:sld xmlns:p="p"><p:cSld/><p:timing><p:tnLst><p:par><p:cTn><p:childTnLst><p:par><p:cTn presetID="22" presetClass="entr" nodeType="clickEffect"><p:childTnLst><p:set><p:cBhvr><p:tgtEl><p:spTgt spid="9"/></p:tgtEl></p:cBhvr></p:set></p:childTnLst></p:cTn></p:par><p:par><p:cTn presetID="1" presetClass="exit" nodeType="clickEffect"><p:childTnLst><p:set><p:cBhvr><p:tgtEl><p:spTgt spid="3"/></p:tgtEl></p:cBhvr></p:set></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing></p:sld>"#).unwrap();
        assert_eq!(read_steps(&r), vec![vec![(9, Eff::Appear)]]);
    }

    fn solid(v: u8) -> Pixmap {
        let mut p = Pixmap::new(8, 2).unwrap();
        p.data_mut().iter_mut().for_each(|b| *b = v);
        p
    }

    #[test]
    fn frames_start_and_end_on_the_two_slides() {
        let (a, b) = (solid(10), solid(200));
        for k in [TKind::Fade, TKind::Push, TKind::Wipe] {
            assert_eq!(compose(&a, &b, k, 0.0).data(), a.data(), "{k:?} at 0");
            assert_eq!(compose(&a, &b, k, 1.0).data()[..4], b.data()[..4], "{k:?} at 1");
        }
        assert_eq!(compose(&a, &b, TKind::Fade, 0.5).data()[0], 105);
        // Halfway through a wipe: left half new, right half old.
        let w = compose(&a, &b, TKind::Wipe, 0.5);
        assert_eq!((w.data()[0], w.data()[7 * 4]), (200, 10));
        let pu = compose(&a, &b, TKind::Push, 0.5);
        assert_eq!((pu.data()[0], pu.data()[7 * 4]), (10, 200));
        assert!(ease(0.5) == 0.5 && ease(0.0) == 0.0 && ease(1.0) == 1.0);
    }
}
