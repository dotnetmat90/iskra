//! A small XML tree on quick-xml: enough to read Office files and write parts of them back
//! unchanged.

use quick_xml::Reader;
use quick_xml::events::Event;

#[derive(Clone, Debug, Default)]
pub struct El {
    /// Qualified name as in the file ("w:p").
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

#[derive(Clone, Debug)]
pub enum Node {
    El(El),
    Text(String),
}

pub fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

impl El {
    pub fn tag(&self) -> &str {
        local(&self.name)
    }
    /// Attribute by local name.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| local(k) == name).map(|(_, v)| v.as_str())
    }
    /// Attribute by qualified name.
    pub fn qattr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|n| if let Node::El(e) = n { Some(e) } else { None })
    }
    pub fn child(&self, tag: &str) -> Option<&El> {
        self.els().find(|e| e.tag() == tag)
    }
    pub fn children<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.els().filter(move |e| e.tag() == tag)
    }
    /// Depth-first search for the first descendant with this tag.
    pub fn find(&self, tag: &str) -> Option<&El> {
        for e in self.els() {
            if e.tag() == tag {
                return Some(e);
            }
            if let Some(f) = e.find(tag) {
                return Some(f);
            }
        }
        None
    }
    pub fn find_all<'a>(&'a self, tag: &str, out: &mut Vec<&'a El>) {
        for e in self.els() {
            if e.tag() == tag {
                out.push(e);
            }
            e.find_all(tag, out);
        }
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        for k in &self.kids {
            match k {
                Node::Text(t) => s.push_str(t),
                Node::El(e) => s.push_str(&e.text()),
            }
        }
        s
    }
    /// `w:val` of a child, e.g. `<w:jc w:val="center"/>`.
    pub fn val(&self, tag: &str) -> Option<&str> {
        self.child(tag).and_then(|c| c.attr("val"))
    }
    /// A toggle property: present and not "0"/"false"/"none".
    pub fn flag(&self, tag: &str) -> Option<bool> {
        self.child(tag).map(|c| !matches!(c.attr("val"), Some("0" | "false" | "off" | "none")))
    }
    pub fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(&esc(v));
            out.push('"');
        }
        if self.kids.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for k in &self.kids {
            match k {
                Node::Text(t) => out.push_str(&esc(t)),
                Node::El(e) => e.write(out),
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
    pub fn to_xml(&self) -> String {
        let mut s = String::new();
        self.write(&mut s);
        s
    }
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // Characters XML 1.0 does not allow.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

/// Parses a document; returns its root element.
/// Elements nested deeper than this are dropped with their content: real documents stay far
/// below it, and every walk over the tree (reading, layout, dropping it) is recursive.
const MAX_DEPTH: usize = 200;

pub fn parse(bytes: &[u8]) -> Result<El, String> {
    let mut r = Reader::from_reader(bytes);
    r.config_mut().trim_text(false);
    let mut stack: Vec<El> = vec![El::default()];
    let mut buf = Vec::new();
    // Open elements below MAX_DEPTH being skipped.
    let mut skip = 0usize;
    let start = |e: &quick_xml::events::BytesStart| -> El {
        El {
            name: e.name().as_ref().to_string(),
            attrs: e.attributes().flatten().map(|a| (a.key.as_ref().to_string(), a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default())).collect(),
            kids: Vec::new(),
        }
    };
    let push_text = |stack: &mut Vec<El>, t: &str| {
        let top = stack.last_mut().unwrap();
        if let Some(Node::Text(s)) = top.kids.last_mut() {
            s.push_str(t);
        } else {
            top.kids.push(Node::Text(t.to_string()));
        }
    };
    loop {
        let ev = r.read_event_into(&mut buf).map_err(|e| e.to_string())?;
        if skip > 0 || (stack.len() > MAX_DEPTH && matches!(ev, Event::Start(_))) {
            match ev {
                Event::Start(_) => skip += 1,
                Event::End(_) => skip -= 1,
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
            continue;
        }
        match ev {
            Event::Start(e) => stack.push(start(&e)),
            Event::Empty(e) => {
                let el = start(&e);
                stack.last_mut().unwrap().kids.push(Node::El(el));
            }
            Event::End(_) => {
                let el = stack.pop().ok_or("unbalanced")?;
                stack.last_mut().ok_or("unbalanced")?.kids.push(Node::El(el));
            }
            Event::Text(t) => {
                let s = t.to_string();
                // Whitespace between elements carries nothing in Office XML except in w:t.
                if !s.trim().is_empty() || stack.last().is_some_and(|e| matches!(e.tag(), "t" | "delText" | "instrText")) {
                    push_text(&mut stack, &s);
                }
            }
            Event::CData(t) => push_text(&mut stack, &t),
            Event::GeneralRef(r) => {
                let s = match r.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => match &*r {
                        "amp" => "&".into(),
                        "lt" => "<".into(),
                        "gt" => ">".into(),
                        "quot" => "\"".into(),
                        "apos" => "'".into(),
                        _ => String::new(),
                    },
                };
                push_text(&mut stack, &s);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    let root = stack.pop().ok_or("empty")?;
    root.kids.into_iter().find_map(|n| if let Node::El(e) = n { Some(e) } else { None }).ok_or_else(|| "no root element".into())
}
