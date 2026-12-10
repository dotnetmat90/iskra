//! Conditional formatting: cell rules (greater, less, equal, between, text contains, ...),
//! colour scales and data bars. Read from and written to xlsx; rules Grid does not evaluate
//! (formulas, icon sets, top 10, ...) are kept as the file's own XML and not drawn.

use crate::model::{Pos, Range, Sheet, Value};
use iskra_office_core::xml::{self, El, Node};
use std::collections::HashMap;
use std::sync::Mutex;

/// What a matching rule changes about a cell (Excel's "dxf").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dxf {
    pub fill: Option<u32>,
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmp {
    Greater,
    Less,
    GreaterEq,
    LessEq,
    Equal,
    NotEqual,
    Between,
    NotBetween,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextOp {
    Contains,
    NotContains,
    Begins,
    Ends,
}

/// Where a colour scale or bar starts and ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Vo {
    Min,
    Max,
    Num(f64),
    Percent(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Num(f64),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Cell { cmp: Cmp, a: Operand, b: Option<Operand>, fmt: Dxf },
    Text { op: TextOp, text: String, fmt: Dxf },
    /// Two or three stops, low to high.
    Scale { stops: Vec<(Vo, u32)> },
    Bar { color: u32, min: Vo, max: Vo },
    /// The `<cfRule>` element as the file had it.
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub prio: u32,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub ranges: Vec<Range>,
    pub rules: Vec<Rule>,
}

/// The min and max of a range, found once and forgotten when a cell changes.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<(usize, usize), (f64, f64)>>);

impl Clone for Cache {
    fn clone(&self) -> Self {
        Cache::default()
    }
}
impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Cache")
    }
}
impl Cache {
    pub fn clear(&self) {
        if let Ok(mut m) = self.0.lock() {
            m.clear();
        }
    }
}

// ---- reading ----

fn rgb(c: Option<&El>) -> Option<u32> {
    let v = c?.attr("rgb")?;
    u32::from_str_radix(v.get(v.len().saturating_sub(6)..)?, 16).ok()
}

/// `<dxf>` elements of styles.xml.
pub fn parse_dxfs(styles: &El) -> Vec<Dxf> {
    styles
        .child("dxfs")
        .map(|d| {
            d.children("dxf")
                .map(|x| {
                    let font = x.child("font");
                    let on = |t: &str| font.and_then(|f| f.child(t)).is_some_and(|e| !matches!(e.attr("val"), Some("0" | "false")));
                    let pat = x.child("fill").and_then(|f| f.child("patternFill"));
                    Dxf { fill: pat.and_then(|p| rgb(p.child("bgColor")).or_else(|| rgb(p.child("fgColor")))), color: rgb(font.and_then(|f| f.child("color"))), bold: on("b"), italic: on("i") }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn vo(e: &El) -> Option<Vo> {
    let val = e.attr("val").and_then(|v| v.parse::<f64>().ok());
    match (e.attr("type")?, val) {
        ("min", _) => Some(Vo::Min),
        ("max", _) => Some(Vo::Max),
        ("num", Some(n)) => Some(Vo::Num(n)),
        ("percent", Some(n)) => Some(Vo::Percent(n)),
        _ => None,
    }
}

fn operand(e: &El) -> Option<Operand> {
    let t = e.text();
    let t = t.trim();
    if let Ok(n) = t.parse::<f64>() {
        return Some(Operand::Num(n));
    }
    let inner = t.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains('"')).then(|| Operand::Text(inner.to_string()))
}

fn cmp_of(s: &str) -> Option<Cmp> {
    Some(match s {
        "greaterThan" => Cmp::Greater,
        "lessThan" => Cmp::Less,
        "greaterThanOrEqual" => Cmp::GreaterEq,
        "lessThanOrEqual" => Cmp::LessEq,
        "equal" => Cmp::Equal,
        "notEqual" => Cmp::NotEqual,
        "between" => Cmp::Between,
        "notBetween" => Cmp::NotBetween,
        _ => return None,
    })
}

fn parse_rule(r: &El, dxfs: &[Dxf]) -> Rule {
    let prio = r.attr("priority").and_then(|p| p.parse().ok()).unwrap_or(0);
    let other = || Rule { prio, kind: Kind::Other(r.to_xml()) };
    let fmt = || r.attr("dxfId").and_then(|i| i.parse::<usize>().ok()).and_then(|i| dxfs.get(i)).cloned();
    let kind = match r.attr("type") {
        Some("cellIs") => (|| {
            let cmp = cmp_of(r.attr("operator")?)?;
            let mut f = r.children("formula");
            let a = operand(f.next()?)?;
            let b = if matches!(cmp, Cmp::Between | Cmp::NotBetween) { Some(operand(f.next()?)?) } else { None };
            Some(Kind::Cell { cmp, a, b, fmt: fmt()? })
        })(),
        Some(t @ ("containsText" | "notContainsText" | "beginsWith" | "endsWith")) => r.attr("text").map(|text| Kind::Text {
            op: match t {
                "containsText" => TextOp::Contains,
                "notContainsText" => TextOp::NotContains,
                "beginsWith" => TextOp::Begins,
                _ => TextOp::Ends,
            },
            text: text.to_string(),
            fmt: fmt().unwrap_or_default(),
        }),
        Some("colorScale") => r.child("colorScale").and_then(|c| {
            let vos: Vec<Vo> = c.children("cfvo").map(vo).collect::<Option<_>>()?;
            let cols: Vec<u32> = c.children("color").map(|x| rgb(Some(x))).collect::<Option<_>>()?;
            ((vos.len() == 2 || vos.len() == 3) && vos.len() == cols.len()).then(|| Kind::Scale { stops: vos.into_iter().zip(cols).collect() })
        }),
        Some("dataBar") => r.child("dataBar").and_then(|d| {
            let mut v = d.children("cfvo");
            // Extended options (negative bars, gradients off) are in an extLst we do not read.
            if r.child("extLst").is_some() {
                return None;
            }
            Some(Kind::Bar { min: vo(v.next()?)?, max: vo(v.next()?)?, color: rgb(d.child("color"))? })
        }),
        _ => None,
    };
    kind.map_or_else(other, |kind| Rule { prio, kind })
}

/// A `<conditionalFormatting>` element.
pub fn parse_block(el: &El, dxfs: &[Dxf]) -> Option<Block> {
    let ranges: Vec<Range> = el.attr("sqref")?.split_whitespace().filter_map(Range::parse).collect();
    (!ranges.is_empty()).then(|| Block { ranges, rules: el.children("cfRule").map(|r| parse_rule(r, dxfs)).collect() })
}

// ---- writing ----

fn el(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() }
}

fn vo_el(v: Vo) -> El {
    match v {
        Vo::Min => el("cfvo", &[("type", "min")], vec![]),
        Vo::Max => el("cfvo", &[("type", "max")], vec![]),
        Vo::Num(n) => el("cfvo", &[("type", "num"), ("val", &n.to_string())], vec![]),
        Vo::Percent(n) => el("cfvo", &[("type", "percent"), ("val", &n.to_string())], vec![]),
    }
}

fn color_el(c: u32) -> El {
    el("color", &[("rgb", &format!("FF{c:06X}"))], vec![])
}

fn operand_text(o: &Operand) -> String {
    match o {
        Operand::Num(n) => n.to_string(),
        Operand::Text(t) => format!("\"{t}\""),
    }
}

/// `<conditionalFormatting>` for a block; `dxf_id` gives (and if needed makes) the entry of a
/// format in styles.xml.
pub fn block_el(b: &Block, dxf_id: &mut dyn FnMut(&Dxf) -> u32) -> El {
    let sqref = b.ranges.iter().map(|r| r.a1()).collect::<Vec<_>>().join(" ");
    let tl = b.ranges[0].a.a1();
    let mut out = el("conditionalFormatting", &[("sqref", &sqref)], vec![]);
    for r in &b.rules {
        let prio = r.prio.to_string();
        let e = match &r.kind {
            Kind::Other(x) => match xml::parse(x.as_bytes()) {
                Ok(e) => e,
                Err(_) => continue,
            },
            Kind::Cell { cmp, a, b, fmt } => {
                let op = match cmp {
                    Cmp::Greater => "greaterThan",
                    Cmp::Less => "lessThan",
                    Cmp::GreaterEq => "greaterThanOrEqual",
                    Cmp::LessEq => "lessThanOrEqual",
                    Cmp::Equal => "equal",
                    Cmp::NotEqual => "notEqual",
                    Cmp::Between => "between",
                    Cmp::NotBetween => "notBetween",
                };
                let mut f = vec![formula(&operand_text(a))];
                f.extend(b.iter().map(|b| formula(&operand_text(b))));
                el("cfRule", &[("type", "cellIs"), ("dxfId", &dxf_id(fmt).to_string()), ("priority", &prio), ("operator", op)], f)
            }
            Kind::Text { op, text, fmt } => {
                let (t, o, f) = match op {
                    TextOp::Contains => ("containsText", "containsText", format!("NOT(ISERROR(SEARCH(\"{text}\",{tl})))")),
                    TextOp::NotContains => ("notContainsText", "notContains", format!("ISERROR(SEARCH(\"{text}\",{tl}))")),
                    TextOp::Begins => ("beginsWith", "beginsWith", format!("LEFT({tl},LEN(\"{text}\"))=\"{text}\"")),
                    TextOp::Ends => ("endsWith", "endsWith", format!("RIGHT({tl},LEN(\"{text}\"))=\"{text}\"")),
                };
                el("cfRule", &[("type", t), ("dxfId", &dxf_id(fmt).to_string()), ("priority", &prio), ("operator", o), ("text", text)], vec![formula(&f)])
            }
            Kind::Scale { stops } => {
                let mut kids: Vec<El> = stops.iter().map(|(v, _)| vo_el(*v)).collect();
                kids.extend(stops.iter().map(|(_, c)| color_el(*c)));
                el("cfRule", &[("type", "colorScale"), ("priority", &prio)], vec![el("colorScale", &[], kids)])
            }
            Kind::Bar { color, min, max } => el("cfRule", &[("type", "dataBar"), ("priority", &prio)], vec![el("dataBar", &[], vec![vo_el(*min), vo_el(*max), color_el(*color)])]),
        };
        out.kids.push(Node::El(e));
    }
    out
}

fn formula(t: &str) -> El {
    let mut f = el("formula", &[], vec![]);
    f.kids.push(Node::Text(t.to_string()));
    f
}

pub fn dxf_el(d: &Dxf) -> El {
    let mut kids = vec![];
    let mut font = vec![];
    if d.bold {
        font.push(el("b", &[], vec![]));
    }
    if d.italic {
        font.push(el("i", &[], vec![]));
    }
    if let Some(c) = d.color {
        font.push(color_el(c));
    }
    if !font.is_empty() {
        kids.push(el("font", &[], font));
    }
    if let Some(c) = d.fill {
        kids.push(el("fill", &[], vec![el("patternFill", &[], vec![el("bgColor", &[("rgb", &format!("FF{c:06X}"))], vec![])])]));
    }
    el("dxf", &[], kids)
}

// ---- evaluating ----

/// What the rules do to one cell.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Effect {
    pub fill: Option<u32>,
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    /// A data bar: how full (0..1) and its colour.
    pub bar: Option<(f32, u32)>,
}

fn lerp(a: u32, b: u32, t: f64) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 255) as f64, ((b >> s) & 255) as f64);
        (x + (y - x) * t).round().clamp(0.0, 255.0) as u32
    };
    ch(16) << 16 | ch(8) << 8 | ch(0)
}

fn resolve(v: Vo, lo: f64, hi: f64) -> f64 {
    match v {
        Vo::Min => lo,
        Vo::Max => hi,
        Vo::Num(n) => n,
        Vo::Percent(p) => lo + (hi - lo) * p / 100.0,
    }
}

fn matches(cmp: Cmp, a: &Operand, b: &Option<Operand>, v: &Value) -> bool {
    let num = |o: &Operand| if let Operand::Num(n) = o { Some(*n) } else { None };
    match (v, a) {
        (Value::Num(x), Operand::Num(y)) => match cmp {
            Cmp::Greater => x > y,
            Cmp::Less => x < y,
            Cmp::GreaterEq => x >= y,
            Cmp::LessEq => x <= y,
            Cmp::Equal => x == y,
            Cmp::NotEqual => x != y,
            Cmp::Between | Cmp::NotBetween => {
                let hi = b.as_ref().and_then(num).unwrap_or(*y);
                let inside = *x >= y.min(hi) && *x <= y.max(hi);
                inside == (cmp == Cmp::Between)
            }
        },
        (Value::Text(x), Operand::Text(y)) => match cmp {
            Cmp::Equal => x.to_lowercase() == y.to_lowercase(),
            Cmp::NotEqual => x.to_lowercase() != y.to_lowercase(),
            _ => false,
        },
        (_, _) => cmp == Cmp::NotEqual,
    }
}

fn text_matches(op: TextOp, needle: &str, v: &Value) -> bool {
    let hay = match v {
        Value::Text(t) => t.to_lowercase(),
        Value::Num(n) => crate::numfmt::num_to_text(*n),
        _ => String::new(),
    };
    let n = needle.to_lowercase();
    match op {
        TextOp::Contains => hay.contains(&n),
        TextOp::NotContains => !hay.contains(&n),
        TextOp::Begins => hay.starts_with(&n),
        TextOp::Ends => hay.ends_with(&n),
    }
}

impl Sheet {
    fn cf_extent(&self, bi: usize, ri: usize, ranges: &[Range]) -> Option<(f64, f64)> {
        if let Some(&e) = self.cf_cache.0.lock().ok()?.get(&(bi, ri)) {
            return Some(e);
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for r in ranges {
            for (_, c) in self.range(*r) {
                if let Value::Num(n) = c.value {
                    lo = lo.min(n);
                    hi = hi.max(n);
                }
            }
        }
        (lo <= hi).then(|| {
            if let Ok(mut m) = self.cf_cache.0.lock() {
                m.insert((bi, ri), (lo, hi));
            }
            (lo, hi)
        })
    }

    /// What the conditional formats do to the cell at `p`, or None when none applies.
    pub fn cf_effect(&self, p: Pos, v: &Value) -> Option<Effect> {
        let mut e = Effect::default();
        let mut hit = false;
        // The lowest priority number wins where rules disagree.
        let mut order: Vec<(u32, usize, usize)> = vec![];
        for (bi, b) in self.cf.iter().enumerate() {
            if b.ranges.iter().any(|r| r.contains(p)) {
                order.extend(b.rules.iter().enumerate().map(|(ri, r)| (r.prio, bi, ri)));
            }
        }
        order.sort();
        for (_, bi, ri) in order {
            let b = &self.cf[bi];
            match &b.rules[ri].kind {
                Kind::Cell { cmp, a, b: bb, fmt } if matches(*cmp, a, bb, v) => apply(&mut e, fmt, &mut hit),
                Kind::Text { op, text, fmt } if text_matches(*op, text, v) => apply(&mut e, fmt, &mut hit),
                Kind::Scale { stops } => {
                    let (Value::Num(x), Some((lo, hi))) = (v, self.cf_extent(bi, ri, &b.ranges)) else { continue };
                    let pts: Vec<(f64, u32)> = stops.iter().map(|(v, c)| (resolve(*v, lo, hi), *c)).collect();
                    let c = if *x <= pts[0].0 {
                        pts[0].1
                    } else if *x >= pts[pts.len() - 1].0 {
                        pts[pts.len() - 1].1
                    } else {
                        let i = pts.windows(2).position(|w| *x <= w[1].0).unwrap_or(0);
                        let (a, z) = (pts[i], pts[i + 1]);
                        lerp(a.1, z.1, if z.0 > a.0 { (x - a.0) / (z.0 - a.0) } else { 0.0 })
                    };
                    if e.fill.is_none() {
                        e.fill = Some(c);
                    }
                    hit = true;
                }
                Kind::Bar { color, min, max } => {
                    let (Value::Num(x), Some((lo, hi))) = (v, self.cf_extent(bi, ri, &b.ranges)) else { continue };
                    let (a, z) = (resolve(*min, lo, hi), resolve(*max, lo, hi));
                    // Excel never draws an empty bar.
                    let frac = if z > a { ((x - a) / (z - a)).clamp(0.0, 1.0) } else { 1.0 };
                    e.bar = Some((frac.max(0.02) as f32, *color));
                    hit = true;
                }
                _ => {}
            }
        }
        hit.then_some(e)
    }
}

fn apply(e: &mut Effect, d: &Dxf, hit: &mut bool) {
    *hit = true;
    e.fill = e.fill.or(d.fill);
    e.color = e.color.or(d.color);
    e.bold |= d.bold;
    e.italic |= d.italic;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Cell;

    const XML: &str = r#"<conditionalFormatting xmlns="x" sqref="A1:A5 C1:C5">
<cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>10</formula></cfRule>
<cfRule type="cellIs" dxfId="1" priority="2" operator="between"><formula>3</formula><formula>5</formula></cfRule>
<cfRule type="containsText" dxfId="0" priority="3" operator="containsText" text="ab"><formula>NOT(ISERROR(SEARCH("ab",A1)))</formula></cfRule>
<cfRule type="colorScale" priority="4"><colorScale><cfvo type="min"/><cfvo type="percentile" val="50"/><cfvo type="max"/><color rgb="FFF8696B"/><color rgb="FFFFEB84"/><color rgb="FF63BE7B"/></colorScale></cfRule>
<cfRule type="dataBar" priority="5"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar></cfRule>
<cfRule type="top10" priority="6" rank="3" dxfId="0"/>
</conditionalFormatting>"#;

    fn dxfs() -> Vec<Dxf> {
        vec![Dxf { fill: Some(0xFFC7CE), color: Some(0x9C0006), ..Dxf::default() }, Dxf { fill: Some(0xC6EFCE), bold: true, ..Dxf::default() }]
    }

    #[test]
    fn reads_every_kind_and_keeps_what_it_cannot_evaluate() {
        let b = parse_block(&xml::parse(XML.as_bytes()).unwrap(), &dxfs()).unwrap();
        assert_eq!(b.ranges.len(), 2);
        assert!(matches!(b.rules[0].kind, Kind::Cell { cmp: Cmp::Greater, .. }));
        assert!(matches!(b.rules[1].kind, Kind::Cell { cmp: Cmp::Between, b: Some(_), .. }));
        assert!(matches!(b.rules[2].kind, Kind::Text { op: TextOp::Contains, .. }));
        // The 50th percentile is not one of the stops Grid draws, so the whole rule is kept as it was.
        assert!(matches!(b.rules[3].kind, Kind::Other(_)));
        assert!(matches!(b.rules[4].kind, Kind::Bar { .. }));
        assert!(matches!(b.rules[5].kind, Kind::Other(_)));
    }

    #[test]
    fn writes_what_it_reads() {
        let b = parse_block(&xml::parse(XML.as_bytes()).unwrap(), &dxfs()).unwrap();
        let ds = dxfs();
        let mut id = |d: &Dxf| ds.iter().position(|x| x == d).unwrap() as u32;
        let out = block_el(&b, &mut id);
        let again = parse_block(&xml::parse(out.to_xml().as_bytes()).unwrap(), &ds).unwrap();
        assert_eq!(again, b);
    }

    #[test]
    fn rules_colour_cells_by_priority() {
        let mut s = Sheet::new("t");
        let mut b = parse_block(&xml::parse(XML.as_bytes()).unwrap(), &dxfs()).unwrap();
        b.rules.remove(5);
        b.rules.remove(3);
        s.cf.push(b);
        s.load((0..5).map(|r| (Pos::new(r, 0), Cell { value: Value::Num([1.0, 4.0, 12.0, 20.0, 5.0][r as usize]), style: 0 })));
        let e = |r: u32| s.cf_effect(Pos::new(r, 0), s.value(Pos::new(r, 0)));
        assert_eq!(e(2).unwrap().fill, Some(0xFFC7CE), ">10");
        assert_eq!(e(1).unwrap().fill, Some(0xC6EFCE), "between 3 and 5");
        assert!(e(1).unwrap().bold);
        assert!(e(0).unwrap().bar.is_some(), "the bar applies to every number");
        assert_eq!(e(0).unwrap().bar.unwrap().0, 0.02f32.max(0.0), "the smallest value gets the least bar");
        assert!((e(3).unwrap().bar.unwrap().0 - 1.0).abs() < 1e-6);
        assert!(s.cf_effect(Pos::new(0, 1), &Value::Num(100.0)).is_none(), "outside the ranges");
    }

    #[test]
    fn a_colour_scale_blends_between_its_stops() {
        let mut s = Sheet::new("t");
        s.cf.push(Block { ranges: vec![Range::parse("A1:A3").unwrap()], rules: vec![Rule { prio: 1, kind: Kind::Scale { stops: vec![(Vo::Min, 0x000000), (Vo::Max, 0xFF0000)] } }] });
        s.load([0.0, 50.0, 100.0].iter().enumerate().map(|(r, v)| (Pos::new(r as u32, 0), Cell { value: Value::Num(*v), style: 0 })));
        let f = |r: u32| s.cf_effect(Pos::new(r, 0), s.value(Pos::new(r, 0))).unwrap().fill.unwrap();
        assert_eq!((f(0), f(1), f(2)), (0x000000, 0x800000, 0xFF0000));
        // A changed cell is noticed: the extent is not stale.
        s.load([(Pos::new(2, 0), Cell { value: Value::Num(200.0), style: 0 })]);
        s.cf_cache.clear();
        assert_eq!(s.cf_effect(Pos::new(1, 0), &Value::Num(50.0)).unwrap().fill, Some(0x400000));
    }
}
