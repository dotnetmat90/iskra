//! Office Math (OMML, `m:oMath`) to the equation tree the layout draws. What it does not know
//! (spacing, sizes, boxes) is skipped, but the original XML is kept by the caller.

use super::xml::El;
use crate::doc::{Math, MathRef};

/// An `m:oMath` or `m:oMathPara` element as an inline equation.
pub fn equation(e: &El) -> MathRef {
    let display = e.tag() == "oMathPara";
    let tree = if display { Math::Row(e.children("oMath").map(row).collect()) } else { row(e) };
    MathRef { tree, display, raw: e.to_xml().into() }
}

/// The items inside an element (`m:e`, `m:num`…), as one row.
fn row(e: &El) -> Math {
    let mut v: Vec<Math> = e.els().filter_map(item).collect();
    if v.len() == 1 { v.pop().unwrap() } else { Math::Row(v) }
}

fn child_row(e: &El, tag: &str) -> Math {
    e.child(tag).map(row).unwrap_or(Math::Row(vec![]))
}

fn opt_row(e: &El, tag: &str) -> Option<Box<Math>> {
    e.child(tag).map(row).filter(|m| !matches!(m, Math::Row(v) if v.is_empty())).map(Box::new)
}

fn chr(props: Option<&El>, tag: &str) -> Option<Option<char>> {
    // Some(None): present and empty (no bracket); None: absent (the default).
    let v = props?.child(tag)?.attr("val")?;
    Some(v.chars().next())
}

fn on(props: Option<&El>, tag: &str) -> bool {
    props.and_then(|p| p.child(tag)).is_some_and(|c| !matches!(c.attr("val"), Some("0" | "false" | "off")))
}

fn item(e: &El) -> Option<Math> {
    Some(match e.tag() {
        "r" => {
            let text: String = e.children("t").map(|t| t.text()).collect();
            if text.is_empty() {
                return None;
            }
            let sty = e.child("rPr").and_then(|p| p.val("sty"));
            Math::Run { text, plain: matches!(sty, Some("p" | "b")) }
        }
        "f" => {
            let p = e.child("fPr");
            Math::Frac { num: Box::new(child_row(e, "num")), den: Box::new(child_row(e, "den")), bar: !matches!(p.and_then(|p| p.val("type")), Some("noBar")) }
        }
        "sSup" => Math::Sup { base: Box::new(child_row(e, "e")), sup: Box::new(child_row(e, "sup")) },
        "sSub" => Math::Sub { base: Box::new(child_row(e, "e")), sub: Box::new(child_row(e, "sub")) },
        "sSubSup" => Math::SubSup { base: Box::new(child_row(e, "e")), sub: Box::new(child_row(e, "sub")), sup: Box::new(child_row(e, "sup")) },
        "rad" => {
            let hide = on(e.child("radPr"), "degHide");
            Math::Rad { deg: if hide { None } else { opt_row(e, "deg") }, e: Box::new(child_row(e, "e")) }
        }
        "nary" => {
            let p = e.child("naryPr");
            let c = chr(p, "chr").map(|c| c.unwrap_or(' ')).unwrap_or('∫');
            Math::Nary {
                chr: c,
                sub: if on(p, "subHide") { None } else { opt_row(e, "sub") },
                sup: if on(p, "supHide") { None } else { opt_row(e, "sup") },
                e: Box::new(child_row(e, "e")),
            }
        }
        "d" => {
            let p = e.child("dPr");
            Math::Delim { open: chr(p, "begChr").unwrap_or(Some('(')), close: chr(p, "endChr").unwrap_or(Some(')')), sep: chr(p, "sepChr").flatten().unwrap_or('|'), items: e.children("e").map(row).collect() }
        }
        "m" => Math::Matrix { rows: e.children("mr").map(|r| r.children("e").map(row).collect()).collect() },
        "eqArr" => Math::Matrix { rows: e.children("e").map(|r| vec![row(r)]).collect() },
        "func" => Math::Func { name: Box::new(child_row(e, "fName")), e: Box::new(child_row(e, "e")) },
        "acc" => Math::Acc { chr: chr(e.child("accPr"), "chr").flatten().unwrap_or('\u{302}'), e: Box::new(child_row(e, "e")) },
        "bar" => Math::Bar { e: Box::new(child_row(e, "e")), top: !matches!(e.child("barPr").and_then(|p| p.val("pos")), Some("bot")) },
        // Boxes, borders, groups, phantoms: their content.
        "box" | "borderBox" | "groupChr" | "phant" | "e" | "oMath" => row(e),
        // Properties and anything else: nothing to draw.
        _ => return None,
    })
}
