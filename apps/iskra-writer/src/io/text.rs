//! Plain text and Markdown, both ways.

use crate::doc::*;

fn level_of(doc: &Document, p: &Para) -> Option<u8> {
    doc.resolve_para(p).0.outline
}

fn md_inline(doc: &Document, p: &Para) -> String {
    let (_, base) = doc.resolve_para(p);
    let mut s = String::new();
    for (start, r) in p.spans() {
        let c = doc.resolve_char(&base, &r.props);
        if c.rev != 0 && doc.set.revisions.get(c.rev as usize - 1).is_some_and(|r| r.kind == RevKind::Delete) {
            continue;
        }
        let t = &p.text[start..start + r.len];
        let t = match &r.obj {
            Some(Inline::Image(img)) => format!("![{}]({})", img.descr.as_deref().unwrap_or(""), img.media),
            Some(Inline::Shape(sh)) => doc.shape_text(sh),
            Some(Inline::Math(m)) => m.tree.linear(),
            Some(Inline::Note(n)) => format!("[^{n}]"),
            Some(Inline::Ref { name, page: false }) => doc.bookmark_text(name),
            Some(_) => String::new(),
            None => t.replace(LINE_BREAK, "  \n").replace(PAGE_BREAK, "\n\n").replace('*', "\\*").replace('_', "\\_"),
        };
        let (lead, core, trail) = split_ws(&t);
        let mut core = core.to_string();
        if !core.is_empty() && r.obj.is_none() {
            if c.strike == Some(true) {
                core = format!("~~{core}~~");
            }
            if c.italic == Some(true) {
                core = format!("*{core}*");
            }
            if c.bold == Some(true) {
                core = format!("**{core}**");
            }
            if let Some(l) = &c.link {
                core = format!("[{core}]({l})");
            }
        }
        s.push_str(lead);
        s.push_str(&core);
        s.push_str(trail);
    }
    s
}

fn split_ws(t: &str) -> (&str, &str, &str) {
    let a = t.len() - t.trim_start().len();
    let b = t.trim_end().len();
    if a >= b { (t, "", "") } else { (&t[..a], &t[a..b], &t[b..]) }
}

pub fn markdown(doc: &Document) -> String {
    let mut out = String::new();
    let mut counters: std::collections::HashMap<u32, u32> = Default::default();
    for b in doc.body() {
        match b {
            Block::Para(p) => {
                let (pp, _) = doc.resolve_para(p);
                let text = md_inline(doc, p);
                if let Some(l) = level_of(doc, p) {
                    out += &format!("{} {}\n\n", "#".repeat(l as usize + 1), text.trim());
                } else if p.props.style.as_deref() == Some("Title") {
                    out += &format!("# {}\n\n", text.trim());
                } else if let Some((id, lvl)) = pp.num.filter(|n| n.0 != 0) {
                    let bullet = doc.num_level(id, lvl).is_none_or(|l| l.format == NumFormat::Bullet);
                    let ind = "  ".repeat(lvl as usize);
                    if bullet {
                        out += &format!("{ind}- {text}\n");
                    } else {
                        let c = counters.entry(id * 10 + lvl as u32).or_insert(0);
                        *c += 1;
                        out += &format!("{ind}{c}. {text}\n");
                    }
                    continue;
                } else if p.props.style.as_deref() == Some("Quote") {
                    out += &format!("> {text}\n\n");
                } else {
                    out += &format!("{text}\n\n");
                }
            }
            Block::Table(t) => {
                for (i, r) in t.rows.iter().enumerate() {
                    let cells: Vec<String> = r.cells.iter().map(|c| c.blocks.iter().filter_map(|b| b.para()).map(|p| md_inline(doc, p).replace('|', "\\|")).collect::<Vec<_>>().join(" ")).collect();
                    out += &format!("| {} |\n", cells.join(" | "));
                    if i == 0 {
                        out += &format!("|{}\n", "---|".repeat(cells.len()));
                    }
                }
                out += "\n";
            }
        }
    }
    // Footnotes at the end.
    for (i, s) in doc.stories.iter().enumerate() {
        if matches!(s.kind, StoryKind::Footnote | StoryKind::Endnote) {
            let t: Vec<String> = s.blocks.iter().filter_map(|b| b.para()).map(|p| md_inline(doc, p)).collect();
            out += &format!("[^{i}]: {}\n", t.join(" "));
        }
    }
    out.trim_end().to_string() + "\n"
}

pub fn plain(doc: &Document) -> String {
    let mut out = String::new();
    for b in doc.body() {
        match b {
            Block::Para(p) => {
                out += &p.plain().replace('\u{FFFC}', "");
                out += "\n";
            }
            Block::Table(t) => {
                for r in &t.rows {
                    let cells: Vec<String> = r.cells.iter().map(|c| c.blocks.iter().filter_map(|b| b.para()).map(|p| p.plain()).collect::<Vec<_>>().join(" ")).collect();
                    out += &cells.join("\t");
                    out += "\n";
                }
            }
        }
    }
    out
}

/// Text or Markdown into a document (headings, lists, bold/italic for Markdown).
pub fn import(text: &str, markdown: bool) -> Document {
    let mut d = Document::new();
    let mut blocks = Vec::new();
    let mut bullets = 0;
    let mut numbers = 0;
    for line in text.lines() {
        if !markdown {
            blocks.push(Block::Para(Para::new(line)));
            continue;
        }
        let t = line.trim_end();
        if t.trim().is_empty() {
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        let mut p;
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            p = md_para(t[hashes + 1..].trim());
            p.props.style = Some(format!("Heading{}", hashes.min(3)).into());
            p.props.outline = Some(hashes.min(3) as u8 - 1);
        } else if let Some(rest) = t.trim_start().strip_prefix("- ").or_else(|| t.trim_start().strip_prefix("* ")) {
            if bullets == 0 {
                bullets = d.new_num(true);
            }
            p = md_para(rest);
            p.props.num = Some((bullets, ((t.len() - t.trim_start().len()) / 2).min(8) as u8));
        } else if let Some(rest) = t.trim_start().split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map(|x| x.1) {
            if numbers == 0 {
                numbers = d.new_num(false);
            }
            p = md_para(rest);
            p.props.num = Some((numbers, 0));
        } else if let Some(rest) = t.strip_prefix("> ") {
            p = md_para(rest);
            p.props.style = Some("Quote".into());
        } else {
            p = md_para(t);
        }
        blocks.push(Block::Para(p));
    }
    if blocks.is_empty() {
        blocks.push(Block::Para(Para::default()));
    }
    d.stories[0].blocks = blocks;
    d
}

/// **bold**, *italic* and `code` in one line.
fn md_para(t: &str) -> Para {
    let mut p = Para::default();
    let mut bold = false;
    let mut italic = false;
    let mut code = false;
    let mut buf = String::new();
    let flush = |p: &mut Para, buf: &mut String, bold: bool, italic: bool, code: bool| {
        if buf.is_empty() {
            return;
        }
        let props = CharProps { bold: bold.then_some(true), italic: italic.then_some(true), font: code.then(|| "JetBrains Mono".into()), ..Default::default() };
        p.text.push_str(buf);
        p.runs.push(Run { len: buf.len(), props, obj: None });
        buf.clear();
    };
    let cs: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '\\' && i + 1 < cs.len() {
            buf.push(cs[i + 1]);
            i += 2;
            continue;
        }
        if c == '`' {
            flush(&mut p, &mut buf, bold, italic, code);
            code = !code;
        } else if !code && c == '*' && cs.get(i + 1) == Some(&'*') {
            flush(&mut p, &mut buf, bold, italic, code);
            bold = !bold;
            i += 1;
        } else if !code && (c == '*' || c == '_') {
            flush(&mut p, &mut buf, bold, italic, code);
            italic = !italic;
        } else {
            buf.push(c);
        }
        i += 1;
    }
    flush(&mut p, &mut buf, bold, italic, code);
    p.normalize();
    p
}

/// Simple HTML (for the clipboard: other apps paste it with formatting).
pub fn html(doc: &Document) -> String {
    fn esc(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }
    fn inline(doc: &Document, p: &Para) -> String {
        let (_, base) = doc.resolve_para(p);
        let mut s = String::new();
        for (start, r) in p.spans() {
            if r.obj.is_some() {
                continue;
            }
            let c = doc.resolve_char(&base, &r.props);
            let mut t = esc(&p.text[start..start + r.len]).replace(LINE_BREAK, "<br>");
            let mut css = String::new();
            if let Some(f) = &c.font {
                css += &format!("font-family:'{f}';");
            }
            if let Some(z) = c.size {
                css += &format!("font-size:{z}pt;");
            }
            if let Some(col) = c.color.filter(|c| *c != 0) {
                css += &format!("color:#{col:06x};");
            }
            if let Some(h) = c.highlight {
                css += &format!("background:#{h:06x};");
            }
            for (on, tag) in [(c.bold, "b"), (c.italic, "i"), (c.underline, "u"), (c.strike, "s")] {
                if on == Some(true) {
                    t = format!("<{tag}>{t}</{tag}>");
                }
            }
            if let Some(l) = &c.link {
                t = format!("<a href=\"{}\">{t}</a>", esc(l));
            }
            s += &format!("<span style=\"{css}\">{t}</span>");
        }
        s
    }
    let mut out = String::from("<html><body>");
    for b in doc.body() {
        match b {
            Block::Para(p) => {
                let (pp, _) = doc.resolve_para(p);
                let align = match pp.align {
                    Some(Align::Center) => " style=\"text-align:center\"",
                    Some(Align::Right) => " style=\"text-align:right\"",
                    Some(Align::Justify) => " style=\"text-align:justify\"",
                    _ => "",
                };
                let tag = match pp.outline {
                    Some(l) if l < 6 => format!("h{}", l + 1),
                    _ if pp.num.is_some_and(|n| n.0 != 0) => "li".into(),
                    _ => "p".into(),
                };
                out += &format!("<{tag}{align}>{}</{tag}>", inline(doc, p));
            }
            Block::Table(t) => {
                out += "<table border=\"1\" style=\"border-collapse:collapse\">";
                for r in &t.rows {
                    out += "<tr>";
                    for c in &r.cells {
                        let inner: String = c.blocks.iter().filter_map(|b| b.para()).map(|p| format!("<p>{}</p>", inline(doc, p))).collect();
                        out += &format!("<td colspan=\"{}\">{inner}</td>", c.span.max(1));
                    }
                    out += "</tr>";
                }
                out += "</table>";
            }
        }
    }
    out + "</body></html>"
}
