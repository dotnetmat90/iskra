//! What a shape looks like after inheritance: position, colours and text properties come from
//! the slide, its layout's placeholder, the master's, the master's text styles, and the deck's
//! default text style, in that order.

use crate::model::*;
use crate::xml::El;

pub struct Ctx<'a> {
    pub deck: &'a Deck,
    pub slide: &'a Page,
}

fn norm(t: &str) -> &str {
    match t {
        "ctrTitle" => "title",
        "subTitle" | "obj" | "" => "body",
        t => t,
    }
}

/// The placeholder of `shapes` that `ph` points at: same idx, else same (normalised) type.
pub fn find_ph<'a>(shapes: &'a [Shape], ph: &Ph, by_idx: bool) -> Option<&'a Shape> {
    let mut it = shapes.iter().filter(|s| s.ph.is_some());
    if by_idx {
        if let Some(i) = ph.idx {
            if let Some(s) = shapes.iter().find(|s| s.ph.as_ref().is_some_and(|p| p.idx == Some(i) && (norm(&p.typ) == norm(&ph.typ) || p.typ == "obj" || ph.typ == "obj"))) {
                return Some(s);
            }
        }
    }
    it.find(|s| norm(&s.ph.as_ref().unwrap().typ) == norm(&ph.typ))
}

impl<'a> Ctx<'a> {
    pub fn layout(&self) -> Option<&'a Page> {
        self.slide.link.and_then(|i| self.deck.layouts.get(i))
    }
    pub fn master(&self) -> Option<&'a Page> {
        self.layout().and_then(|l| l.link).and_then(|i| self.deck.masters.get(i))
    }
    pub fn theme(&self) -> Option<&'a Theme> {
        self.master().and_then(|m| m.link).and_then(|i| self.deck.themes.get(i))
    }
    fn map(&self) -> Option<&'a MasterInfo> {
        self.layout().and_then(|l| l.link).and_then(|i| self.deck.master_info.get(i))
    }

    /// The shape and its inherited placeholders (layout, then master).
    pub fn chain(&self, s: &'a Shape) -> Vec<&'a Shape> {
        let mut v = vec![s];
        if let Some(ph) = &s.ph {
            let l = self.layout().and_then(|l| find_ph(&l.shapes, ph, true));
            if let Some(l) = l {
                v.push(l);
            }
            // The master is found by type: the layout's placeholder tells the type when the
            // slide's own says only `idx`.
            let mph = l.and_then(|l| l.ph.clone()).unwrap_or_else(|| ph.clone());
            if let Some(m) = self.master().and_then(|m| find_ph(&m.shapes, &mph, false)) {
                v.push(m);
            }
        }
        v
    }

    pub fn xfrm(&self, s: &'a Shape) -> Option<Xfrm> {
        self.chain(s).iter().find_map(|s| s.xfrm)
    }

    /// Text style elements for paragraph level `lvl` (0-based), most specific first.
    fn lvl_chain(&self, s: &'a Shape, lvl: usize) -> Vec<&'a El> {
        let tag = format!("lvl{}pPr", lvl + 1);
        let mut v: Vec<&El> = Vec::new();
        let ch = self.chain(s);
        for sh in &ch {
            if let Some(l) = sh.text.as_ref().and_then(|t| t.lst.as_ref()).and_then(|l| l.child(&tag)) {
                v.push(l);
            }
        }
        if let Some(m) = self.master() {
            let style = match s.ph.as_ref().map(|p| norm(&p.typ)) {
                Some("title") => "titleStyle",
                Some("dt" | "ftr" | "sldNum") | None => "otherStyle",
                Some(_) => "bodyStyle",
            };
            if let Some(l) = m.root.child("txStyles").and_then(|t| t.child(style)).and_then(|t| t.child(&tag)) {
                v.push(l);
            }
        }
        if let Some(l) = self.deck.default_text.as_ref().and_then(|d| d.child(&tag)) {
            v.push(l);
        }
        v
    }

    /// Effective paragraph properties.
    pub fn para(&self, s: &'a Shape, p: &'a Para) -> ParaProps {
        let lvl = p.level();
        let mut chain: Vec<&El> = p.ppr.iter().collect();
        chain.extend(self.lvl_chain(s, lvl));
        let attr = |k: &str| chain.iter().find_map(|e| e.attr(k));
        let spc = |tag: &str| -> Option<Spacing> {
            chain.iter().find_map(|e| e.child(tag)).and_then(|e| {
                e.child("spcPct").and_then(|c| c.attr("val")).and_then(|v| v.parse::<f32>().ok()).map(|v| Spacing::Pct(v / 100_000.0)).or_else(|| e.child("spcPts").and_then(|c| c.attr("val")).and_then(|v| v.parse::<f32>().ok()).map(|v| Spacing::Pts(v / 100.0)))
            })
        };
        let bullet = chain.iter().find_map(|e| e.els().find(|c| matches!(c.tag(), "buNone" | "buChar" | "buAutoNum"))).and_then(|b| match b.tag() {
            "buChar" => b.attr("char").map(|c| Bullet::Char(c.to_string())),
            "buAutoNum" => Some(Bullet::Auto(b.attr("type").unwrap_or("arabicPeriod").to_string())),
            _ => None,
        });
        ParaProps {
            lvl,
            algn: attr("algn").unwrap_or("l").to_string(),
            mar_l: attr("marL").and_then(|v| v.parse().ok()).unwrap_or(0),
            indent: attr("indent").and_then(|v| v.parse().ok()).unwrap_or(0),
            ln_spc: spc("lnSpc").unwrap_or(Spacing::Pct(1.0)),
            spc_bef: spc("spcBef").unwrap_or(Spacing::Pts(0.0)),
            spc_aft: spc("spcAft").unwrap_or(Spacing::Pts(0.0)),
            bullet,
        }
    }

    /// Effective run properties of a run in paragraph `p`.
    pub fn run(&self, s: &'a Shape, p: &'a Para, r: Option<&'a El>) -> RunProps {
        let lvl = p.level();
        let mut chain: Vec<&El> = r.into_iter().collect();
        chain.extend(self.lvl_chain(s, lvl).into_iter().filter_map(|l| l.child("defRPr")));
        let attr = |k: &str| chain.iter().find_map(|e| e.attr(k));
        let flag = |k: &str| attr(k).map(|v| matches!(v, "1" | "true"));
        let color = chain.iter().find_map(|e| e.child("solidFill")).and_then(|f| self.color_in(f));
        let font = chain.iter().find_map(|e| e.child("latin")).and_then(|l| l.attr("typeface")).unwrap_or("+mn-lt");
        let th = self.theme();
        let font = match font {
            "+mj-lt" => th.map(|t| t.major.as_str()).unwrap_or(""),
            "+mn-lt" => th.map(|t| t.minor.as_str()).unwrap_or(""),
            f => f,
        };
        RunProps {
            size: attr("sz").and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0).unwrap_or(18.0),
            bold: flag("b").unwrap_or(false),
            italic: flag("i").unwrap_or(false),
            underline: attr("u").is_some_and(|u| u != "none"),
            strike: attr("strike").is_some_and(|u| u != "noStrike"),
            color: color.unwrap_or((self.scheme("tx1").unwrap_or(0), 255)),
            font: font.to_string(),
        }
    }

    /// The colour of a fill-like element: its first colour child.
    pub fn color_in(&self, holder: &El) -> Option<(u32, u8)> {
        holder.els().find(|c| matches!(c.tag(), "srgbClr" | "schemeClr" | "sysClr" | "prstClr" | "hslClr" | "scrgbClr")).and_then(|c| self.color(c))
    }

    pub fn scheme(&self, name: &str) -> Option<u32> {
        let th = self.theme()?;
        let mapped = self.map().and_then(|m| m.clr_map.get(name)).map(|s| s.as_str()).unwrap_or(match name {
            "bg1" => "lt1",
            "tx1" => "dk1",
            "bg2" => "lt2",
            "tx2" => "dk2",
            n => n,
        });
        th.colors.get(mapped).copied()
    }

    pub fn color(&self, c: &El) -> Option<(u32, u8)> {
        let base = match c.tag() {
            "srgbClr" => u32::from_str_radix(c.attr("val")?, 16).ok()?,
            "sysClr" => u32::from_str_radix(c.attr("lastClr")?, 16).ok().unwrap_or(0),
            "schemeClr" => match c.attr("val")? {
                "phClr" => self.scheme("tx1").unwrap_or(0),
                v => self.scheme(v)?,
            },
            "prstClr" => match c.attr("val")? {
                "black" => 0,
                "white" => 0xFFFFFF,
                "red" => 0xFF0000,
                "green" => 0x008000,
                "blue" => 0x0000FF,
                "yellow" => 0xFFFF00,
                "gray" | "grey" => 0x808080,
                _ => 0,
            },
            _ => return None,
        };
        let (mut r, mut g, mut b) = (((base >> 16) & 255) as f32 / 255.0, ((base >> 8) & 255) as f32 / 255.0, (base & 255) as f32 / 255.0);
        let mut alpha = 255u8;
        for m in c.els() {
            let v = m.attr("val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 100_000.0;
            match m.tag() {
                "lumMod" | "lumOff" => {
                    let (h, s, mut l) = rgb_hsl(r, g, b);
                    l = if m.tag() == "lumMod" { l * v } else { l + v };
                    (r, g, b) = hsl_rgb(h, s, l.clamp(0.0, 1.0));
                }
                "tint" => (r, g, b) = (r * v + (1.0 - v), g * v + (1.0 - v), b * v + (1.0 - v)),
                "shade" => (r, g, b) = (r * v, g * v, b * v),
                "alpha" => alpha = (v.clamp(0.0, 1.0) * 255.0).round() as u8,
                _ => {}
            }
        }
        let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
        Some(((q(r) << 16) | (q(g) << 8) | q(b), alpha))
    }
}

fn rgb_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if mx == mn {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r { (g - b) / d + if g < b { 6.0 } else { 0.0 } } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h / 6.0, s, l)
}

fn hsl_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s == 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spacing {
    Pct(f32),
    Pts(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bullet {
    Char(String),
    Auto(String),
}

#[derive(Clone, Debug)]
pub struct ParaProps {
    pub lvl: usize,
    pub algn: String,
    pub mar_l: Emu,
    pub indent: Emu,
    pub ln_spc: Spacing,
    pub spc_bef: Spacing,
    pub spc_aft: Spacing,
    pub bullet: Option<Bullet>,
}

#[derive(Clone, Debug)]
pub struct RunProps {
    /// Points.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: (u32, u8),
    pub font: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_deck_title_inherits_from_master() {
        let d = Deck::blank();
        let ctx = Ctx { deck: &d, slide: &d.slides[0] };
        let t = d.slides[0].shapes.iter().find(|s| s.ph.as_ref().is_some_and(|p| matches!(p.typ.as_str(), "title" | "ctrTitle"))).expect("a title placeholder");
        assert!(t.xfrm.is_none());
        let x = ctx.xfrm(t).expect("inherited position");
        assert_eq!((x.x, x.y), (1524000, 1122363));
        let rp = ctx.run(t, &t.text.as_ref().unwrap().paras[0], None);
        assert_eq!(rp.size, 60.0);
        assert!(rp.bold);
        // Graphite: text is the light colour, through tx1 -> lt1.
        assert_eq!(rp.color.0, 0xECEDEF);
    }

    #[test]
    fn colour_mods() {
        let d = Deck::blank();
        let ctx = Ctx { deck: &d, slide: &d.slides[0] };
        let e = crate::xml::parse(br#"<a:schemeClr xmlns:a="x" val="bg1"><a:alpha val="50000"/></a:schemeClr>"#).unwrap();
        assert_eq!(ctx.color(&e), Some((0x101216, 128)));
        let e = crate::xml::parse(br#"<a:srgbClr xmlns:a="x" val="808080"><a:lumMod val="50000"/></a:srgbClr>"#).unwrap();
        let (c, _) = ctx.color(&e).unwrap();
        assert!(((c >> 16) & 255) < 0x45 && ((c >> 16) & 255) > 0x3b, "{c:x}");
    }
}
