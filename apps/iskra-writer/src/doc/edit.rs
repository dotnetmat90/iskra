//! Editing: positions, invertible operations, undo/redo, and the commands the UI and the agent
//! API share (they call the same methods, so an agent can do whatever the user can).
//!
//! A paragraph is found by a path: `[story, block]`, and inside tables
//! `[story, block, row, cell, block, ...]`. A position is a path and a byte offset.

use super::model::*;
use std::sync::Arc;
use std::time::Instant;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Pos {
    pub path: Vec<usize>,
    pub off: usize,
}

impl Pos {
    pub fn new(path: Vec<usize>, off: usize) -> Pos {
        Pos { path, off }
    }
    pub fn body(block: usize, off: usize) -> Pos {
        Pos { path: vec![0, block], off }
    }
    pub fn story(&self) -> usize {
        self.path[0]
    }
    /// The container's path (the paragraph path without its last index).
    pub fn container(&self) -> &[usize] {
        &self.path[..self.path.len() - 1]
    }
    pub fn block(&self) -> usize {
        *self.path.last().unwrap()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Sel {
    pub anchor: Pos,
    pub focus: Pos,
}

impl Sel {
    pub fn caret(p: Pos) -> Sel {
        Sel { anchor: p.clone(), focus: p }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
    pub fn ordered(&self) -> (Pos, Pos) {
        if self.anchor <= self.focus { (self.anchor.clone(), self.focus.clone()) } else { (self.focus.clone(), self.anchor.clone()) }
    }
}

/// One invertible change.
#[derive(Clone, Debug)]
pub enum Op {
    /// In the container at `at` (a story, or `[story, block, row, cell, ...]`), replace
    /// `remove` blocks from `start` with `insert`.
    Replace { at: Vec<usize>, start: usize, remove: usize, insert: Vec<Block> },
    Settings(Box<Settings>),
    PushStory(Story),
    PopStory,
}

pub fn container<'a>(doc: &'a Document, at: &[usize]) -> &'a Vec<Block> {
    let mut v = &doc.stories[at[0]].blocks;
    let mut i = 1;
    while i + 2 < at.len() + 1 && i < at.len() {
        match &v[at[i]] {
            Block::Table(t) => v = &t.rows[at[i + 1]].cells[at[i + 2]].blocks,
            _ => panic!("bad container path {at:?}"),
        }
        i += 3;
    }
    v
}

pub fn container_mut<'a>(doc: &'a mut Document, at: &[usize]) -> &'a mut Vec<Block> {
    let mut v = &mut doc.stories[at[0]].blocks;
    let mut i = 1;
    while i < at.len() {
        match &mut v[at[i]] {
            Block::Table(t) => v = &mut t.rows[at[i + 1]].cells[at[i + 2]].blocks,
            _ => panic!("bad container path {at:?}"),
        }
        i += 3;
    }
    v
}

pub fn para<'a>(doc: &'a Document, path: &[usize]) -> &'a Para {
    match &container(doc, &path[..path.len() - 1])[*path.last().unwrap()] {
        Block::Para(p) => p,
        _ => panic!("not a paragraph: {path:?}"),
    }
}

pub fn try_para<'a>(doc: &'a Document, path: &[usize]) -> Option<&'a Para> {
    if path.len() < 2 || path[0] >= doc.stories.len() {
        return None;
    }
    let mut v = &doc.stories[path[0]].blocks;
    let mut i = 1;
    while i + 1 < path.len() {
        match v.get(path[i])? {
            Block::Table(t) => v = &t.rows.get(path[i + 1])?.cells.get(path[i + 2])?.blocks,
            _ => return None,
        }
        i += 3;
    }
    v.get(*path.last()?)?.para()
}

pub fn apply(doc: &mut Document, op: Op) -> Op {
    match op {
        Op::Replace { at, start, remove, insert } => {
            let n = insert.len();
            // Body blocks added or removed move the section ends after them.
            if at == [0] {
                for s in &mut doc.set.sections {
                    if s.end == usize::MAX || s.end < start {
                        continue;
                    }
                    s.end = if s.end >= start + remove { s.end + n - remove } else if n > 0 { start + n - 1 } else { start.saturating_sub(1) };
                }
            }
            let c = container_mut(doc, &at);
            let old: Vec<Block> = c.splice(start..start + remove, insert).collect();
            Op::Replace { at, start, remove: n, insert: old }
        }
        Op::Settings(s) => Op::Settings(Box::new(std::mem::replace(&mut doc.set, *s))),
        Op::PushStory(s) => {
            doc.stories.push(s);
            Op::PopStory
        }
        Op::PopStory => Op::PushStory(doc.stories.pop().expect("story")),
    }
}

/// First paragraph position inside a block (descending into tables).
pub fn first_pos(doc: &Document, at: &[usize], block: usize) -> Pos {
    let mut path = at.to_vec();
    path.push(block);
    loop {
        match &container(doc, &path[..path.len() - 1])[*path.last().unwrap()] {
            Block::Para(_) => return Pos { path, off: 0 },
            Block::Table(_) => {
                path.extend([0, 0, 0]);
            }
        }
    }
}

pub fn last_pos(doc: &Document, at: &[usize], block: usize) -> Pos {
    let mut path = at.to_vec();
    path.push(block);
    loop {
        match &container(doc, &path[..path.len() - 1])[*path.last().unwrap()] {
            Block::Para(p) => return Pos { off: p.text.len(), path },
            Block::Table(t) => {
                let r = t.rows.len() - 1;
                let c = t.rows[r].cells.len() - 1;
                let b = t.rows[r].cells[c].blocks.len() - 1;
                path.extend([r, c, b]);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Typing,
    Deleting,
    Other,
}

struct Txn {
    undo: Vec<Op>,
    before: Sel,
    after: Sel,
    kind: Kind,
    at: Instant,
}

/// A document with a selection and history.
pub struct Editor {
    pub doc: Document,
    pub sel: Sel,
    undo: Vec<Txn>,
    redo: Vec<Txn>,
    cur: Option<Txn>,
    /// Bumped on every change (views redraw, autosave watches it).
    pub generation: u64,
    pub saved_generation: u64,
    /// Style for the next typed text (Ctrl+B with nothing selected).
    pub pending: Option<CharProps>,
    pub author: String,
}

impl Editor {
    pub fn new(doc: Document) -> Editor {
        let sel = Sel::caret(first_pos(&doc, &[0], 0));
        Editor {
            doc,
            sel,
            undo: Vec::new(),
            redo: Vec::new(),
            cur: None,
            generation: 0,
            saved_generation: 0,
            pending: None,
            author: std::env::var("USER").unwrap_or_else(|_| "Iskra".into()),
        }
    }

    pub fn modified(&self) -> bool {
        self.generation != self.saved_generation
    }

    fn begin(&mut self, kind: Kind) {
        let now = Instant::now();
        // Typing in a row coalesces into one undo step (until a pause or another kind of edit).
        if let Some(last) = self.undo.last() {
            if kind != Kind::Other && last.kind == kind && last.after == self.sel && now.duration_since(last.at).as_millis() < 1500 {
                let t = self.undo.pop().unwrap();
                self.cur = Some(t);
                return;
            }
        }
        self.cur = Some(Txn { undo: Vec::new(), before: self.sel.clone(), after: self.sel.clone(), kind, at: now });
    }

    fn op(&mut self, op: Op) {
        let inv = apply(&mut self.doc, op);
        self.cur.as_mut().expect("begin first").undo.push(inv);
    }

    fn end(&mut self) {
        if let Some(mut t) = self.cur.take() {
            if t.undo.is_empty() && t.before == self.sel {
                return;
            }
            t.after = self.sel.clone();
            t.at = Instant::now();
            self.undo.push(t);
            self.redo.clear();
            self.generation += 1;
            if self.undo.len() > 500 {
                self.undo.remove(0);
            }
        }
    }

    /// Runs `f` as one undo step.
    pub fn change(&mut self, f: impl FnOnce(&mut Editor)) {
        self.begin(Kind::Other);
        f(self);
        self.end();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(t) = self.undo.pop() {
            let mut redo = Vec::new();
            for op in t.undo.into_iter().rev() {
                redo.push(apply(&mut self.doc, op));
            }
            self.sel = t.before.clone();
            self.redo.push(Txn { undo: redo, before: t.before, after: t.after, kind: Kind::Other, at: t.at });
            self.generation += 1;
        }
    }

    pub fn redo(&mut self) {
        if let Some(t) = self.redo.pop() {
            let mut undo = Vec::new();
            for op in t.undo.into_iter().rev() {
                undo.push(apply(&mut self.doc, op));
            }
            self.sel = t.after.clone();
            self.undo.push(Txn { undo, before: t.before, after: t.after, kind: Kind::Other, at: Instant::now() });
            self.generation += 1;
        }
    }

    // ----- reading -----

    pub fn para(&self, p: &Pos) -> &Para {
        para(&self.doc, &p.path)
    }

    /// Replace one paragraph (as an op).
    pub fn put_para(&mut self, path: &[usize], mut p: Para) {
        p.rev = next_rev();
        self.op(Op::Replace { at: path[..path.len() - 1].to_vec(), start: *path.last().unwrap(), remove: 1, insert: vec![Block::Para(p)] });
    }

    fn set_settings(&mut self, s: Settings) {
        self.op(Op::Settings(Box::new(s)));
    }

    /// Change the document-wide settings (styles, sections, numbering...) as one undo step.
    pub fn edit_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.doc.set.clone();
        f(&mut s);
        self.change(|e| e.set_settings(s));
    }

    pub fn selected_text(&self) -> String {
        let frag = self.copy();
        frag.iter().map(|b| match b {
            Block::Para(p) => p.plain(),
            Block::Table(t) => t.rows.iter().map(|r| r.cells.iter().map(|c| c.blocks.iter().filter_map(|b| b.para()).map(|p| p.plain()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n"),
        }).collect::<Vec<_>>().join("\n")
    }

    /// The selection lifted to one container: (container, first block, start offset or None for
    /// "the whole block", last block, end offset or None).
    fn span(&self) -> (Vec<usize>, usize, Option<usize>, usize, Option<usize>) {
        let (a, b) = self.sel.ordered();
        let mut n = 0;
        while n < a.path.len() - 1 && n < b.path.len() - 1 && a.path[n] == b.path[n] {
            n += 1;
        }
        // Container paths have length 1 + 3k: cut back to the deepest common one.
        let common = if n == 0 { 1 } else { 1 + 3 * ((n - 1) / 3) };
        let c = a.path[..common].to_vec();
        let (ab, ao) = if a.path.len() == common + 1 { (a.path[common], Some(a.off)) } else { (a.path[common], None) };
        let (bb, bo) = if b.path.len() == common + 1 { (b.path[common], Some(b.off)) } else { (b.path[common], None) };
        // A selection inside one table's cells (common container is the table's parent but the
        // block is the same table): keep it whole.
        (c, ab, ao, bb, bo)
    }

    /// The selected content as blocks (for the clipboard).
    pub fn copy(&self) -> Vec<Block> {
        if self.sel.is_empty() {
            return Vec::new();
        }
        let (c, ab, ao, bb, bo) = self.span();
        let blocks = container(&self.doc, &c);
        let mut out = Vec::new();
        for i in ab..=bb {
            match &blocks[i] {
                Block::Para(p) => {
                    let s = if i == ab { ao.unwrap_or(0) } else { 0 };
                    let e = if i == bb { bo.unwrap_or(p.text.len()) } else { p.text.len() };
                    out.push(Block::Para(p.slice(s, e.max(s))));
                }
                b => out.push(b.clone()),
            }
        }
        out
    }

    // ----- deleting -----

    /// Removes the selection (no undo step of its own). Leaves the caret at its start.
    fn remove_selection(&mut self) {
        if self.sel.is_empty() {
            return;
        }
        if self.doc.set.track_changes {
            self.mark_deleted();
            return;
        }
        let (c, ab, ao, bb, bo) = self.span();
        let blocks = container(&self.doc, &c);
        let head = match (&blocks[ab], ao) {
            (Block::Para(p), Some(o)) => Some(p.slice(0, o)),
            _ => None,
        };
        let tail = match (&blocks[bb], bo) {
            (Block::Para(p), Some(o)) => Some(p.slice(o, p.text.len())),
            _ => None,
        };
        let (merged, off) = match (head, tail) {
            (Some(mut h), Some(t)) => {
                let off = h.text.len();
                h.append(&t);
                (h, off)
            }
            (Some(h), None) => {
                let off = h.text.len();
                (h, off)
            }
            (None, Some(t)) => (t, 0),
            (None, None) => (Para::default(), 0),
        };
        self.op(Op::Replace { at: c.clone(), start: ab, remove: bb - ab + 1, insert: vec![Block::Para(merged)] });
        let mut path = c;
        path.push(ab);
        self.sel = Sel::caret(Pos { path, off });
    }

    /// Track changes: mark the selected text deleted (text inserted by a tracked insertion goes
    /// for real).
    fn mark_deleted(&mut self) {
        let (a, b) = self.sel.ordered();
        let rev = self.new_rev(RevKind::Delete);
        let paths: Vec<Vec<usize>> = self.doc.paras(a.story()).into_iter().map(|(p, _)| p).filter(|p| *p >= a.path && *p <= b.path).collect();
        for path in paths {
            let mut p = para(&self.doc, &path).clone();
            let s = if path == a.path { a.off } else { 0 };
            let e = if path == b.path { b.off } else { p.text.len() };
            // Remove our own tracked insertions in range, mark the rest.
            let revs = self.doc.set.revisions.clone();
            let mut cuts = Vec::new();
            for (st, r) in p.spans() {
                let (lo, hi) = (st.max(s), (st + r.len).min(e));
                if lo < hi && r.props.rev != 0 && revs[r.props.rev as usize - 1].kind == RevKind::Insert {
                    cuts.push((lo, hi));
                }
            }
            p.apply_char(s, e, &|c| {
                if c.rev == 0 {
                    c.rev = rev;
                }
            });
            for (lo, hi) in cuts.into_iter().rev() {
                p.delete(lo, hi);
            }
            self.put_para(&path, p);
        }
        self.sel = Sel::caret(a);
    }

    fn new_rev(&mut self, kind: RevKind) -> u32 {
        let mut s = self.doc.set.clone();
        s.revisions.push(Revision { kind, author: self.author.clone(), date: now_iso() });
        let id = s.revisions.len() as u32;
        self.set_settings(s);
        id
    }

    pub fn delete_selection(&mut self) {
        self.begin(Kind::Other);
        self.remove_selection();
        self.end();
    }

    /// Backspace (`forward` false) or Delete; `word` deletes a word.
    pub fn delete(&mut self, forward: bool, word: bool) {
        self.begin(Kind::Deleting);
        if self.sel.is_empty() {
            let to = if forward { self.next_pos(&self.sel.focus, word) } else { self.prev_pos(&self.sel.focus, word) };
            match to {
                Some(to) if to.container() == self.sel.focus.container() => {
                    // Backspace at the start of a list item first ends the list.
                    let p = self.para(&self.sel.focus).clone();
                    if !forward && self.sel.focus.off == 0 && p.props.num.is_some_and(|n| n.0 != 0) {
                        let mut np = p;
                        np.props.num = None;
                        np.props.indent_left = None;
                        np.props.indent_first = None;
                        let path = self.sel.focus.path.clone();
                        self.put_para(&path, np);
                    } else {
                        self.sel.focus = to;
                        self.remove_selection();
                    }
                }
                _ => {}
            }
        } else {
            self.remove_selection();
        }
        self.end();
    }

    // ----- inserting -----

    fn typing_props(&mut self) -> CharProps {
        let pending = self.pending.take();
        let p = self.para(&self.sel.focus);
        let mut props = pending.unwrap_or_else(|| p.props_at(self.sel.focus.off));
        props.comment = 0;
        props.rev = 0;
        props.link = None;
        props
    }

    /// Types text at the caret (replacing the selection). `\n` starts a new paragraph.
    pub fn insert_text(&mut self, text: &str) {
        self.begin(if text.contains('\n') || !self.sel.is_empty() { Kind::Other } else { Kind::Typing });
        let pending = self.pending.clone();
        self.remove_selection();
        self.pending = pending;
        let mut props = self.typing_props();
        if self.doc.set.track_changes {
            props.rev = self.current_insert_rev();
        }
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.split_para();
            }
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            let path = self.sel.focus.path.clone();
            let off = self.sel.focus.off;
            let mut p = para(&self.doc, &path).clone();
            p.insert(off, line, props.clone());
            self.put_para(&path, p);
            self.sel = Sel::caret(Pos { path, off: off + line.len() });
        }
        self.end();
    }

    /// The tracked insertion revision typing joins (one per author per undo step).
    fn current_insert_rev(&mut self) -> u32 {
        if let Some((i, r)) = self.doc.set.revisions.iter().enumerate().last() {
            if r.kind == RevKind::Insert && r.author == self.author && self.cur.as_ref().is_some_and(|t| t.kind == Kind::Typing && !t.undo.is_empty()) {
                return i as u32 + 1;
            }
        }
        self.new_rev(RevKind::Insert)
    }

    fn split_para(&mut self) {
        let path = self.sel.focus.path.clone();
        let off = self.sel.focus.off;
        let p = para(&self.doc, &path).clone();
        let mut head = p.slice(0, off);
        let mut tail = p.slice(off, p.text.len());
        tail.props.page_break_before = None;
        // Enter on an empty list item ends the list.
        if p.text.is_empty() && p.props.num.is_some_and(|n| n.0 != 0) {
            let mut np = p.clone();
            np.props.num = None;
            np.props.indent_left = None;
            np.props.indent_first = None;
            self.put_para(&path, np);
            return;
        }
        if off == p.text.len() {
            if let Some(next) = p.props.style.as_deref().and_then(|s| self.doc.style(s)).and_then(|s| s.next.clone()) {
                tail.props.style = Some(next);
                tail.props.outline = None;
            }
        }
        let mut m = p.props_at(off);
        m.comment = 0;
        m.rev = 0;
        m.link = None;
        head.props.mark = (m != CharProps::default()).then_some(m);
        tail.props.mark = head.props.mark.clone();
        let at = path[..path.len() - 1].to_vec();
        let b = *path.last().unwrap();
        self.op(Op::Replace { at, start: b, remove: 1, insert: vec![Block::Para(head), Block::Para(tail)] });
        let mut np = path;
        *np.last_mut().unwrap() += 1;
        self.sel = Sel::caret(Pos { path: np, off: 0 });
    }

    pub fn enter(&mut self) {
        self.begin(Kind::Other);
        self.remove_selection();
        self.split_para();
        self.end();
    }

    /// Inserts an object character (image, field, note mark) at the caret.
    pub fn insert_obj(&mut self, obj: Inline) {
        self.change(|e| e.put_obj(obj));
    }

    /// `insert_obj` inside a step that is already open.
    fn put_obj(&mut self, obj: Inline) {
        self.remove_selection();
        let mut props = self.typing_props();
        if let Inline::Note(_) = obj {
            props.style = Some("FootnoteReference".into());
        }
        let path = self.sel.focus.path.clone();
        let off = self.sel.focus.off;
        let mut p = para(&self.doc, &path).clone();
        p.insert_obj(off, obj, props);
        self.put_para(&path, p);
        self.sel = Sel::caret(Pos { path, off: off + OBJ.len_utf8() });
    }

    /// Pastes blocks at the caret.
    pub fn paste(&mut self, frag: Vec<Block>) {
        if frag.is_empty() {
            return;
        }
        self.begin(Kind::Other);
        self.remove_selection();
        // A pasted text box gets a copy of its text as a story of its own, so the two boxes
        // do not share (and undo does not lose) one story.
        let mut frag = frag;
        for b in &mut frag {
            if let Block::Para(p) = b {
                for r in &mut p.runs {
                    if let Some(Inline::Shape(sh)) = &mut r.obj {
                        let src = sh.story.and_then(|s| self.doc.stories.get(s)).filter(|x| x.kind == StoryKind::TextBox).cloned();
                        sh.story = src.map(|st| {
                            self.op(Op::PushStory(st));
                            self.doc.stories.len() - 1
                        });
                    }
                }
                p.rev = next_rev();
            }
        }
        let path = self.sel.focus.path.clone();
        let off = self.sel.focus.off;
        let p = para(&self.doc, &path).clone();
        let mut head = p.slice(0, off);
        let tail = p.slice(off, p.text.len());
        let n = frag.len();
        let mut blocks: Vec<Block> = Vec::new();
        let mut caret_off;
        let mut frag = frag.into_iter().peekable();
        if let Some(Block::Para(f)) = frag.peek() {
            let mut f = f.clone();
            if n > 1 || head.text.is_empty() {
                head.props = f.props.clone();
            }
            f.props = head.props.clone();
            head.append(&f);
            frag.next();
        }
        caret_off = head.text.len();
        blocks.push(Block::Para(head));
        let rest: Vec<Block> = frag.collect();
        let mut tail_merged = false;
        for (i, b) in rest.iter().enumerate() {
            if i + 1 == rest.len() {
                if let Block::Para(lp) = b {
                    let mut lp = lp.clone();
                    caret_off = lp.text.len();
                    lp.append(&tail);
                    blocks.push(Block::Para(lp));
                    tail_merged = true;
                    continue;
                }
            }
            blocks.push(b.clone());
        }
        if !tail_merged {
            if rest.is_empty() {
                if let Block::Para(h) = blocks.last_mut().unwrap() {
                    h.append(&tail);
                }
            } else {
                caret_off = 0;
                blocks.push(Block::Para(tail));
            }
        }
        let count = blocks.len();
        let at = path[..path.len() - 1].to_vec();
        let b = *path.last().unwrap();
        self.op(Op::Replace { at: at.clone(), start: b, remove: 1, insert: blocks });
        let mut np = at;
        np.push(b + count - 1);
        self.sel = Sel::caret(Pos { path: np, off: caret_off });
        self.end();
    }

    // ----- formatting -----

    /// Paths of the paragraphs the selection touches (in one story).
    pub fn selected_paras(&self) -> Vec<Vec<usize>> {
        let (a, b) = self.sel.ordered();
        self.doc.paras(a.story()).into_iter().map(|(p, _)| p).filter(|p| *p >= a.path && *p <= b.path).collect()
    }

    /// Applies character props to the selection (or to what is typed next).
    pub fn set_char(&mut self, f: impl Fn(&mut CharProps)) {
        if self.sel.is_empty() {
            let mut p = self.pending.clone().unwrap_or_else(|| self.para(&self.sel.focus).props_at(self.sel.focus.off));
            f(&mut p);
            self.pending = Some(p);
            return;
        }
        let (a, b) = self.sel.ordered();
        self.change(|e| {
            for path in e.selected_paras() {
                let mut p = para(&e.doc, &path).clone();
                let s = if path == a.path { a.off } else { 0 };
                let t = if path == b.path { b.off } else { p.text.len() };
                p.apply_char(s, t, &f);
                e.put_para(&path, p);
            }
        });
    }

    /// The effective character props at the caret (for the toolbar).
    pub fn caret_props(&self) -> CharProps {
        let p = self.para(&self.sel.focus);
        let (_, base) = self.doc.resolve_para(p);
        let off = if self.sel.is_empty() { self.sel.focus.off } else { self.sel.ordered().0.off + 1 };
        let run = self.pending.clone().unwrap_or_else(|| p.props_at(off.min(p.text.len())));
        self.doc.resolve_char(&base, &run)
    }

    pub fn toggle(&mut self, get: fn(&CharProps) -> Option<bool>, set: fn(&mut CharProps, Option<bool>)) {
        let on = get(&self.caret_props()).unwrap_or(false);
        self.set_char(move |c| set(c, Some(!on)));
    }

    pub fn set_para(&mut self, f: impl Fn(&mut ParaProps)) {
        self.change(|e| {
            for path in e.selected_paras() {
                let mut p = para(&e.doc, &path).clone();
                f(&mut p.props);
                e.put_para(&path, p);
            }
        });
    }

    /// Sets a paragraph style (clears direct paragraph formatting that the style decides).
    pub fn set_style(&mut self, id: &str) {
        let id: std::sync::Arc<str> = id.into();
        let outline = self.doc.style(&id).and_then(|s| s.para.outline);
        self.set_para(|p| {
            p.style = Some(id.clone());
            p.outline = outline;
        });
    }

    /// Bulleted or numbered list on/off for the selected paragraphs.
    pub fn toggle_list(&mut self, bullets: bool) {
        let first = self.para(&self.sel.ordered().0).props.num;
        let is_kind = |doc: &Document, n: Option<(u32, u8)>| {
            n.and_then(|(id, l)| doc.num_level(id, l)).map(|l| (l.format == NumFormat::Bullet) == bullets).unwrap_or(false)
        };
        let on = is_kind(&self.doc, first);
        self.change(|e| {
            let id = if on {
                0
            } else {
                // Continue the list just above if it is the same kind.
                let above = e.sel.ordered().0;
                let prev = if above.block() > 0 {
                    let mut pp = above.path.clone();
                    *pp.last_mut().unwrap() -= 1;
                    try_para(&e.doc, &pp).and_then(|p| p.props.num)
                } else {
                    None
                };
                match prev {
                    Some(n) if is_kind(&e.doc, Some(n)) => n.0,
                    _ => {
                        let mut s = e.doc.set.clone();
                        let id = s.numbering.iter().map(|n| n.id.max(n.abstract_id)).max().unwrap_or(0) + 1;
                        s.numbering.push(if bullets { NumDef::bullets(id) } else { NumDef::numbers(id) });
                        e.set_settings(s);
                        id
                    }
                }
            };
            for path in e.selected_paras() {
                let mut p = para(&e.doc, &path).clone();
                p.props.num = if id == 0 { None } else { Some((id, p.props.num.map(|n| n.1).unwrap_or(0))) };
                p.props.indent_left = None;
                p.props.indent_first = None;
                e.put_para(&path, p);
            }
        });
    }

    /// Tab / Shift+Tab in a list: change the level. Returns false when not in a list.
    pub fn list_level(&mut self, delta: i32) -> bool {
        if self.para(&self.sel.focus).props.num.is_none_or(|n| n.0 == 0) {
            return false;
        }
        self.set_para(|p| {
            if let Some((id, l)) = p.num {
                p.num = Some((id, (l as i32 + delta).clamp(0, 8) as u8));
            }
        });
        true
    }

    pub fn indent(&mut self, delta: f32) {
        let doc = &self.doc;
        let cur: Vec<f32> = self.selected_paras().iter().map(|p| doc.resolve_para(para(doc, p)).0.indent_left.unwrap_or(0.0)).collect();
        let mut i = 0;
        let vals = std::cell::RefCell::new(cur.into_iter());
        self.set_para(|p| {
            let v = vals.borrow_mut().next().unwrap_or(0.0);
            p.indent_left = Some((v + delta).max(0.0));
        });
        i += 1;
        let _ = i;
    }

    // ----- moving -----

    pub fn prev_pos(&self, p: &Pos, word: bool) -> Option<Pos> {
        let para = self.para(p);
        if p.off > 0 {
            let t = &para.text[..p.off];
            let off = if word {
                prev_word(t)
            } else {
                t.grapheme_indices(true).next_back().map(|(i, _)| i).unwrap_or(0)
            };
            return Some(Pos { path: p.path.clone(), off });
        }
        self.adjacent_para(p, false).map(|path| {
            let off = self::para(&self.doc, &path).text.len();
            Pos { path, off }
        })
    }

    pub fn next_pos(&self, p: &Pos, word: bool) -> Option<Pos> {
        let para = self.para(p);
        if p.off < para.text.len() {
            let t = &para.text[p.off..];
            let d = if word { next_word(t) } else { t.graphemes(true).next().map(|g| g.len()).unwrap_or(0) };
            return Some(Pos { path: p.path.clone(), off: p.off + d });
        }
        self.adjacent_para(p, true).map(|path| Pos { path, off: 0 })
    }

    /// The paragraph before/after in document order (same story).
    pub fn adjacent_para(&self, p: &Pos, next: bool) -> Option<Vec<usize>> {
        let all = self.doc.paras(p.story());
        let i = all.iter().position(|(path, _)| *path == p.path)?;
        if next { all.get(i + 1).map(|x| x.0.clone()) } else { i.checked_sub(1).map(|i| all[i].0.clone()) }
    }

    pub fn select_all(&mut self) {
        let s = self.sel.focus.story();
        let n = self.doc.stories[s].blocks.len();
        self.sel = Sel { anchor: first_pos(&self.doc, &[s], 0), focus: last_pos(&self.doc, &[s], n - 1) };
    }

    pub fn select_word(&mut self) {
        let p = self.sel.focus.clone();
        let t = &self.para(&p).text;
        let mut a = 0;
        let mut b = t.len();
        for (i, w) in t.split_word_bound_indices() {
            if i <= p.off && p.off < i + w.len() {
                a = i;
                b = i + w.len();
                break;
            }
        }
        self.sel = Sel { anchor: Pos { path: p.path.clone(), off: a }, focus: Pos { path: p.path, off: b } };
    }

    pub fn select_para(&mut self) {
        let p = self.sel.focus.clone();
        let n = self.para(&p).text.len();
        self.sel = Sel { anchor: Pos { path: p.path.clone(), off: 0 }, focus: Pos { path: p.path, off: n } };
    }

    // ----- find and replace -----

    /// All matches in the body and other stories, in order. A match never crosses a paragraph end,
    /// and an empty match is not a match. Err: the regular expression does not compile.
    pub fn find(&self, needle: &str, opts: FindOpts) -> Result<Vec<Sel>, String> {
        Ok(self.find_with(&opts.regex(needle)?, None).into_iter().map(|(s, _)| s).collect())
    }

    /// Matches with their replacements: `with` is literal, or, for a regular expression, may use
    /// `$1`, `${name}`. `None`: no replacement text is built.
    pub fn find_with(&self, re: &Finder, with: Option<&str>) -> Vec<(Sel, String)> {
        let mut out = Vec::new();
        if re.0.as_str().is_empty() {
            return out;
        }
        for s in 0..self.doc.stories.len() {
            for (path, p) in self.doc.paras(s) {
                for c in re.0.captures_iter(&p.text) {
                    let m = c.get(0).unwrap();
                    if m.is_empty() {
                        continue;
                    }
                    let mut r = String::new();
                    match with {
                        Some(w) if re.1 => c.expand(w, &mut r),
                        Some(w) => r.push_str(w),
                        None => {}
                    }
                    out.push((Sel { anchor: Pos { path: path.clone(), off: m.start() }, focus: Pos { path: path.clone(), off: m.end() } }, r));
                }
            }
        }
        out
    }

    pub fn replace_all(&mut self, needle: &str, with: &str, opts: FindOpts) -> Result<usize, String> {
        let hits = self.find_with(&opts.regex(needle)?, Some(with));
        let n = hits.len();
        let keep = self.sel.clone();
        self.change(|e| {
            for (h, with) in hits.into_iter().rev() {
                e.sel = h;
                let mut props = e.para(&e.sel.anchor).props_at(e.sel.anchor.off + 1);
                props.rev = 0;
                e.remove_selection();
                if !with.is_empty() {
                    let path = e.sel.focus.path.clone();
                    let mut p = para(&e.doc, &path).clone();
                    p.insert(e.sel.focus.off, &with, props);
                    e.put_para(&path, p);
                }
            }
        });
        self.sel = keep;
        self.clamp_sel();
        Ok(n)
    }

    /// Keeps the selection on existing paragraphs (after replace-all, agent edits, undo).
    pub fn clamp_sel(&mut self) {
        let fix = |doc: &Document, p: &Pos| -> Pos {
            match try_para(doc, &p.path) {
                Some(para) => Pos { path: p.path.clone(), off: floor_char(&para.text, p.off.min(para.text.len())) },
                None => first_pos(doc, &[0], 0),
            }
        };
        self.sel = Sel { anchor: fix(&self.doc, &self.sel.anchor), focus: fix(&self.doc, &self.sel.focus) };
    }

    // ----- objects, tables, notes, comments, review -----

    pub fn insert_blocks_after(&mut self, blocks: Vec<Block>) {
        let p = self.sel.focus.clone();
        self.change(|e| {
            let at = p.container().to_vec();
            let n = blocks.len();
            e.op(Op::Replace { at: at.clone(), start: p.block() + 1, remove: 0, insert: blocks });
            // Always a paragraph after a table, so there is somewhere to type.
            if p.block() + n + 1 >= container(&e.doc, &at).len() {
                e.op(Op::Replace { at: at.clone(), start: p.block() + n + 1, remove: 0, insert: vec![Block::Para(Para::default())] });
            }
            e.sel = Sel::caret(first_pos(&e.doc, &at, p.block() + 1));
        });
    }

    pub fn insert_table(&mut self, rows: usize, cols: usize) {
        let w = self.doc.section_of(self.sel.focus.path.get(1).copied().unwrap_or(0)).page.content_width();
        self.insert_blocks_after(vec![Block::Table(Table::new(rows, cols, w))]);
    }

    /// Ends the section after the caret's paragraph (split at the caret); the new section
    /// starts on a new page, or on the same one when `continuous`.
    pub fn insert_section_break(&mut self, continuous: bool) {
        if self.sel.focus.path.len() != 2 || self.sel.focus.story() != 0 {
            return;
        }
        self.change(|e| {
            e.remove_selection();
            e.split_para();
            let block = e.sel.focus.path[1];
            let mut set = e.doc.set.clone();
            let n = set.sections.len();
            let si = set.sections.iter().position(|s| block - 1 <= s.end).unwrap_or(n - 1);
            let mut new = set.sections[si].clone();
            new.continuous = continuous;
            new.page_start = None;
            set.sections[si].end = block - 1;
            set.sections.insert(si + 1, new);
            e.set_settings(set);
        });
    }

    /// Inserts a cross-reference to the body paragraph `block` (its text, or its page number),
    /// adding a bookmark at the paragraph's start when it has none.
    pub fn insert_cross_ref(&mut self, block: usize, page: bool) {
        let Some(target) = self.doc.body().get(block).and_then(|b| b.para()) else { return };
        let existing = target.runs.iter().find_map(|r| if let Some(Inline::Bookmark(n)) = &r.obj { Some(n.clone()) } else { None });
        self.change(|e| {
            let name: Arc<str> = match existing {
                Some(n) => n,
                None => {
                    let used: Vec<Arc<str>> = e.doc.paras(0).iter().flat_map(|(_, p)| p.runs.iter()).filter_map(|r| if let Some(Inline::Bookmark(n)) = &r.obj { Some(n.clone()) } else { None }).collect();
                    let name: Arc<str> = (1..).map(|i| format!("_Ref{i}")).find(|n| !used.iter().any(|u| &**u == n)).unwrap().into();
                    let path = vec![0, block];
                    let mut p = para(&e.doc, &path).clone();
                    let props = p.props_at(0);
                    p.insert_obj(0, Inline::Bookmark(name.clone()), props);
                    e.put_para(&path, p);
                    // The caret moves along when it is in that paragraph.
                    for pos in [&mut e.sel.anchor, &mut e.sel.focus] {
                        if pos.path == path {
                            pos.off += OBJ.len_utf8();
                        }
                    }
                    name
                }
            };
            e.insert_obj(Inline::Ref { name, page });
        });
    }

    pub fn insert_page_break(&mut self) {
        self.insert_text("\u{000C}");
    }

    /// The table around the caret: (container path, block index, row, cell).
    pub fn table_at(&self) -> Option<(Vec<usize>, usize, usize, usize)> {
        let p = &self.sel.focus.path;
        if p.len() < 5 {
            return None;
        }
        let n = p.len();
        Some((p[..n - 4].to_vec(), p[n - 4], p[n - 3], p[n - 2]))
    }

    /// Edits the table around the caret as one step.
    pub fn edit_table(&mut self, f: impl FnOnce(&mut Table, usize, usize)) {
        let Some((at, b, r, c)) = self.table_at() else { return };
        let Block::Table(mut t) = container(&self.doc, &at)[b].clone() else { return };
        f(&mut t, r, c);
        if t.rows.is_empty() || t.grid.is_empty() {
            self.change(|e| {
                e.op(Op::Replace { at: at.clone(), start: b, remove: 1, insert: vec![] });
                if container(&e.doc, &at).is_empty() {
                    e.op(Op::Replace { at: at.clone(), start: 0, remove: 0, insert: vec![Block::Para(Para::default())] });
                }
                e.sel = Sel::caret(first_pos(&e.doc, &at, b.min(container(&e.doc, &at).len() - 1)));
            });
            return;
        }
        for row in &mut t.rows {
            if row.cells.is_empty() {
                row.cells.push(Cell::default());
            }
        }
        self.change(|e| {
            e.op(Op::Replace { at: at.clone(), start: b, remove: 1, insert: vec![Block::Table(t)] });
            e.clamp_sel();
        });
    }

    pub fn table_insert_row(&mut self, below: bool) {
        self.edit_table(|t, r, _| {
            let mut row = t.rows[r].clone();
            for c in &mut row.cells {
                let span = c.span;
                let vm = c.vmerge;
                *c = Cell { span, vmerge: if vm == VMerge::None { VMerge::None } else { VMerge::Continue }, ..Cell::default() };
            }
            row.header = false;
            t.rows.insert(if below { r + 1 } else { r }, row);
        });
    }

    pub fn table_insert_col(&mut self, right: bool) {
        self.edit_table(|t, r, c| {
            let col = t.col_of(r, c) + if right { t.rows[r].cells[c].span as usize } else { 0 };
            let w = t.grid.iter().sum::<f32>();
            t.grid.insert(col, w / (t.grid.len() + 1) as f32);
            let scale = w / t.grid.iter().sum::<f32>();
            t.grid.iter_mut().for_each(|g| *g *= scale);
            for ri in 0..t.rows.len() {
                let idx = match t.cell_at_col(ri, col) {
                    Some(i) if t.col_of(ri, i) == col => i,
                    Some(i) => {
                        t.rows[ri].cells[i].span += 1;
                        continue;
                    }
                    None => t.rows[ri].cells.len(),
                };
                t.rows[ri].cells.insert(idx, Cell::default());
            }
        });
    }

    pub fn table_delete_row(&mut self) {
        self.edit_table(|t, r, _| {
            t.rows.remove(r);
        });
    }

    pub fn table_delete_col(&mut self) {
        self.edit_table(|t, r, c| {
            let col = t.col_of(r, c);
            for ri in 0..t.rows.len() {
                if let Some(i) = t.cell_at_col(ri, col) {
                    if t.rows[ri].cells[i].span > 1 {
                        t.rows[ri].cells[i].span -= 1;
                    } else {
                        t.rows[ri].cells.remove(i);
                    }
                }
            }
            t.grid.remove(col);
            t.rows.retain(|r| !r.cells.is_empty());
        });
    }

    pub fn table_delete(&mut self) {
        self.edit_table(|t, _, _| t.rows.clear());
    }

    /// Merges the selected cells (a rectangle from the anchor's cell to the focus's cell).
    pub fn table_merge(&mut self) {
        let a = self.sel.anchor.path.clone();
        let Some((_, _, r2, c2)) = self.table_at() else { return };
        let n = a.len();
        if n < 5 || a[..n - 3] != self.sel.focus.path[..n - 3] {
            return;
        }
        let (r1, c1) = (a[n - 3], a[n - 2]);
        self.edit_table(|t, _, _| {
            let (ra, rb) = (r1.min(r2), r1.max(r2));
            let (ga, gb) = {
                let x1 = t.col_of(r1, c1);
                let x2 = t.col_of(r2, c2);
                let e1 = x1 + t.rows[r1].cells[c1].span as usize;
                let e2 = x2 + t.rows[r2].cells[c2].span as usize;
                (x1.min(x2), e1.max(e2))
            };
            for r in ra..=rb {
                let Some(first) = t.cell_at_col(r, ga) else { continue };
                let mut last = first;
                while last + 1 < t.rows[r].cells.len() && t.col_of(r, last + 1) < gb {
                    last += 1;
                }
                let mut merged = t.rows[r].cells[first].clone();
                for c in t.rows[r].cells.drain(first + 1..=last).collect::<Vec<_>>() {
                    if c.blocks.iter().any(|b| b.para().is_none_or(|p| !p.text.is_empty())) {
                        merged.blocks.extend(c.blocks);
                    }
                }
                merged.span = (gb - ga) as u16;
                merged.vmerge = if ra == rb { VMerge::None } else if r == ra { VMerge::Restart } else { VMerge::Continue };
                t.rows[r].cells[first] = merged;
            }
        });
        self.sel = Sel::caret(self.sel.ordered().0);
        self.clamp_sel();
    }

    /// Splits a merged cell back into single cells.
    pub fn table_split(&mut self) {
        self.edit_table(|t, r, c| {
            let cell = &mut t.rows[r].cells[c];
            let span = cell.span;
            cell.span = 1;
            let restart = cell.vmerge == VMerge::Restart;
            cell.vmerge = VMerge::None;
            for _ in 1..span {
                t.rows[r].cells.insert(c + 1, Cell::default());
            }
            if restart {
                let col = t.col_of(r, c);
                for rr in r + 1..t.rows.len() {
                    match t.cell_at_col(rr, col) {
                        Some(i) if t.rows[rr].cells[i].vmerge == VMerge::Continue => {
                            let s = t.rows[rr].cells[i].span;
                            t.rows[rr].cells[i].vmerge = VMerge::None;
                            t.rows[rr].cells[i].span = 1;
                            for _ in 1..s {
                                t.rows[rr].cells.insert(i + 1, Cell::default());
                            }
                        }
                        _ => break,
                    }
                }
            }
        });
    }

    pub fn insert_footnote(&mut self, text: &str) {
        self.insert_note(text, false);
    }

    /// A footnote, or with `end` an endnote, at the caret.
    pub fn insert_note(&mut self, text: &str, end: bool) {
        self.change(|e| {
            let p = Para::styled("FootnoteText", text);
            e.op(Op::PushStory(Story { kind: if end { StoryKind::Endnote } else { StoryKind::Footnote }, blocks: vec![Block::Para(p)] }));
            let idx = e.doc.stories.len() - 1;
            e.put_obj(Inline::Note(idx));
        });
    }

    /// A text box (`text`: its first paragraph), rectangle or ellipse at the caret, floating in the
    /// middle of the column with the text above and below it.
    pub fn insert_shape(&mut self, prst: &str, text: Option<&str>, w: f32, h: f32) {
        self.begin(Kind::Other);
        let story = text.map(|t| {
            self.op(Op::PushStory(Story { kind: StoryKind::TextBox, blocks: vec![Block::Para(Para::new(t))] }));
            self.doc.stories.len() - 1
        });
        let cw = self.doc.set.sections.last().map(|s| s.page.content_width()).unwrap_or(450.0);
        let (fill, line) = match (prst, text) {
            (_, Some(_)) => (None, Some(Border { width: 0.75, color: 0x2A2622 })),
            _ => (Some(0xD9E2F3), Some(Border { width: 1.0, color: 0x2F528F })),
        };
        let float = Float { x: (((cw - w) / 2.0).max(0.0) * 10.0).round() / 10.0, y: 0.0, wrap: Wrap::TopBottom };
        // One undo step: the story and the shape go (and come back) together.
        self.put_obj(Inline::Shape(ShapeRef { prst: prst.into(), w, h, float, fill, line, story, inset: [7.2, 3.6] }));
        self.end();
    }

    /// Answers comment `parent` (1-based id).
    pub fn reply_comment(&mut self, parent: u32, text: &str) {
        let author = self.author.clone();
        self.change(|e| {
            e.op(Op::PushStory(Story { kind: StoryKind::Comment, blocks: vec![Block::Para(Para::new(text))] }));
            let story = e.doc.stories.len() - 1;
            let mut s = e.doc.set.clone();
            s.comments.push(Comment { initials: author.chars().take(2).collect::<String>().to_uppercase(), author, date: now_iso(), story, resolved: false, parent });
            e.set_settings(s);
        });
    }

    /// Marks a comment (and its thread) resolved, or opens it again.
    pub fn resolve_comment(&mut self, id: u32, resolved: bool) {
        self.edit_settings(|s| {
            for (i, c) in s.comments.iter_mut().enumerate() {
                if i as u32 + 1 == id || c.parent == id {
                    c.resolved = resolved;
                }
            }
        });
    }

    /// Adds a comment on the selection.
    pub fn add_comment(&mut self, text: &str) {
        if self.sel.is_empty() {
            self.select_word();
        }
        let author = self.author.clone();
        self.change(|e| {
            e.op(Op::PushStory(Story { kind: StoryKind::Comment, blocks: vec![Block::Para(Para::new(text))] }));
            let story = e.doc.stories.len() - 1;
            let mut s = e.doc.set.clone();
            s.comments.push(Comment { initials: author.chars().take(2).collect::<String>().to_uppercase(), author, date: now_iso(), story, resolved: false, parent: 0 });
            let id = s.comments.len() as u32;
            e.set_settings(s);
            let (a, b) = e.sel.ordered();
            for path in e.selected_paras() {
                let mut p = para(&e.doc, &path).clone();
                let st = if path == a.path { a.off } else { 0 };
                let en = if path == b.path { b.off } else { p.text.len() };
                p.apply_char(st, en, &|c| c.comment = id);
                e.put_para(&path, p);
            }
        });
    }

    pub fn delete_comment(&mut self, id: u32) {
        self.change(|e| {
            for s in 0..e.doc.stories.len() {
                let paras: Vec<(Vec<usize>, Para)> = e.doc.paras(s).into_iter().map(|(a, b)| (a, b.clone())).collect();
                for (path, p) in paras {
                    if p.runs.iter().any(|r| r.props.comment == id) {
                        let mut p = p.clone();
                        for r in &mut p.runs {
                            if r.props.comment == id {
                                r.props.comment = 0;
                            }
                        }
                        p.normalize();
                        e.put_para(&path, p);
                    }
                }
            }
        });
    }

    /// Accepts (or rejects) the tracked changes in the selection, or everywhere if `all`.
    pub fn review(&mut self, accept: bool, all: bool) {
        let (a, b) = self.sel.ordered();
        let revs = self.doc.set.revisions.clone();
        self.change(|e| {
            for s in 0..e.doc.stories.len() {
                let paras: Vec<(Vec<usize>, Para)> = e.doc.paras(s).into_iter().map(|(a, b)| (a, b.clone())).collect();
                for (path, p) in paras {
                    let p = &p;
                    if !all && (path < a.path || path > b.path) {
                        continue;
                    }
                    if p.runs.iter().all(|r| r.props.rev == 0) {
                        continue;
                    }
                    let mut np = p.clone();
                    let mut cuts = Vec::new();
                    let lo = if !all && path == a.path { a.off } else { 0 };
                    let hi = if !all && path == b.path && !e.sel.is_empty() { b.off } else { p.text.len() };
                    for (st, r) in p.spans() {
                        if r.props.rev == 0 || st + r.len <= lo || st >= hi {
                            continue;
                        }
                        let kind = revs[r.props.rev as usize - 1].kind;
                        if (kind == RevKind::Delete) == accept {
                            cuts.push((st, st + r.len));
                        }
                    }
                    let (ra, rb) = (lo, hi);
                    np.apply_char(ra, rb, &|c| c.rev = 0);
                    for (x, y) in cuts.into_iter().rev() {
                        np.delete(x, y);
                    }
                    e.put_para(&path, np);
                }
            }
        });
        self.clamp_sel();
    }

    /// Inserts or refreshes the table of contents: headings with page numbers from `pages`
    /// (body paragraph path → page number).
    pub fn insert_toc(&mut self, page_of: &dyn Fn(&[usize]) -> Option<u32>) {
        let w = self.doc.section_of(0).page.content_width();
        let mut blocks = vec![Block::Para(Para::styled("TOCHeading", "Spis treści"))];
        for (path, p) in self.doc.paras(0) {
            if path.len() != 2 {
                continue;
            }
            let (pp, _) = self.doc.resolve_para(p);
            let Some(lvl) = pp.outline.filter(|l| *l < 3) else { continue };
            if p.props.style.as_deref().is_some_and(|s| s.starts_with("TOC")) {
                continue;
            }
            let page = page_of(&path).map(|n| n.to_string()).unwrap_or_default();
            let mut t = Para::styled(&format!("TOC{}", lvl + 1), &format!("{}\t{}", p.plain().trim(), page));
            t.props.tabs = Some(vec![TabStop { pos: w - 1.0, kind: TabKind::Right, leader: true }]);
            blocks.push(Block::Para(t));
        }
        // Replace an existing TOC, else insert at the caret's block.
        let body = &self.doc.stories[0].blocks;
        let is_toc = |b: &Block| b.para().and_then(|p| p.props.style.as_deref()).is_some_and(|s| s.starts_with("TOC"));
        let first = body.iter().position(is_toc);
        self.change(|e| {
            match first {
                Some(i) => {
                    let n = e.doc.stories[0].blocks[i..].iter().take_while(|b| is_toc(b)).count();
                    e.op(Op::Replace { at: vec![0], start: i, remove: n, insert: blocks });
                }
                None => {
                    let at = if e.sel.focus.story() == 0 { e.sel.focus.path[1] } else { 0 };
                    e.op(Op::Replace { at: vec![0], start: at, remove: 0, insert: blocks });
                }
            }
            e.clamp_sel();
        });
    }

    /// Adds an image (bytes as in its file) at the caret, sized to fit the column.
    pub fn insert_image(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
        let ext = name.rsplit('.').next().unwrap_or("png").to_lowercase();
        let key: std::sync::Arc<str> = format!("media/image{}.{}", self.doc.media.len() + 1, ext).into();
        self.doc.media.insert(key.clone(), std::sync::Arc::new(bytes));
        let maxw = self.doc.section_of(0).page.content_width();
        let (mut w, mut h) = (img.width() as f32 * 0.75, img.height() as f32 * 0.75);
        if w > maxw {
            h *= maxw / w;
            w = maxw;
        }
        self.insert_obj(Inline::Image(ImageRef { media: key, w, h, float: None, descr: Some(name.to_string()) }));
        Ok(())
    }

    /// Changes an image object at a position (size, wrapping).
    /// The header (or footer) story of the section holding body block `block`, made if absent.
    pub fn header_footer(&mut self, footer: bool, block: usize) -> usize {
        let n = self.doc.set.sections.len();
        let si = self.doc.set.sections.iter().position(|s| block <= s.end).unwrap_or(n - 1);
        let s = &self.doc.set.sections[si];
        if let Some(i) = if footer { s.footer[0] } else { s.header[0] } {
            return i;
        }
        self.begin(Kind::Other);
        let (kind, style) = if footer { (StoryKind::Footer, "Footer") } else { (StoryKind::Header, "Header") };
        self.op(Op::PushStory(Story { kind, blocks: vec![Block::Para(Para::styled(style, ""))] }));
        let idx = self.doc.stories.len() - 1;
        let mut set = self.doc.set.clone();
        if footer {
            set.sections[si].footer[0] = Some(idx);
        } else {
            set.sections[si].header[0] = Some(idx);
        }
        self.op(Op::Settings(Box::new(set)));
        self.end();
        idx
    }

    /// The picture the selection covers, or the one the caret touches: where it is, and what it is.
    pub fn image_at(&self) -> Option<(Pos, ImageRef)> {
        let (a, b) = self.sel.ordered();
        let p = self.para(&self.sel.focus);
        let range = a.path == b.path && a != b;
        let mut start = 0;
        for r in &p.runs {
            let end = start + r.len;
            if let Some(Inline::Image(img)) = &r.obj {
                let hit = if range { start < b.off && end > a.off } else { start == self.sel.focus.off || end == self.sel.focus.off };
                if hit {
                    return Some((Pos::new(self.sel.focus.path.clone(), start), img.clone()));
                }
            }
            start = end;
        }
        None
    }

    /// Wraps the picture at the caret: None in line with the text, else floating. A picture that
    /// starts to float goes to the right (square, tight) or the middle (top and bottom); one that
    /// floats already keeps its place.
    pub fn set_image_wrap(&mut self, wrap: Option<Wrap>) {
        let Some((at, img)) = self.image_at() else { return };
        let cw = self.doc.set.sections.last().map(|s| s.page.content_width()).unwrap_or(450.0);
        let float = wrap.map(|w| match img.float {
            Some(f) => Float { wrap: w, ..f },
            None => {
                let x = if w == Wrap::TopBottom { (cw - img.w) / 2.0 } else { cw - img.w };
                Float { x: (x.max(0.0) * 10.0).round() / 10.0, y: 0.0, wrap: w }
            }
        });
        self.edit_obj(&at, |o| {
            if let Inline::Image(i) = o {
                i.float = float;
            }
        });
    }

    pub fn edit_obj(&mut self, at: &Pos, f: impl FnOnce(&mut Inline)) {
        let mut p = self.para(at).clone();
        let Some((i, _)) = p.run_at(at.off) else { return };
        if let Some(o) = p.runs[i].obj.as_mut() {
            f(o);
            p.rev = next_rev();
            let path = at.path.clone();
            self.change(|e| e.put_para(&path, p));
        }
    }
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn prev_word(t: &str) -> usize {
    let mut it = t.split_word_bound_indices().rev().peekable();
    while let Some((i, w)) = it.next() {
        if w.chars().any(|c| c.is_alphanumeric()) {
            return i;
        }
        if it.peek().is_none() {
            return i;
        }
    }
    0
}

fn next_word(t: &str) -> usize {
    let mut seen = false;
    for (i, w) in t.split_word_bound_indices() {
        let word = w.chars().any(|c| c.is_alphanumeric());
        if seen && word {
            return i;
        }
        if word || !seen {
            seen = true;
        }
    }
    t.len()
}

pub fn now_iso() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (d, s) = (secs / 86400, secs % 86400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = d as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// The find options of the Find panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOpts {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

/// A compiled search: the expression, and whether the replacement may use `$1`.
pub struct Finder(pub regex::Regex, pub bool);

impl FindOpts {
    pub fn regex(self, needle: &str) -> Result<Finder, String> {
        let mut pat = if self.regex { needle.to_string() } else { regex::escape(needle) };
        if self.word && !pat.is_empty() {
            pat = format!(r"\b(?:{pat})\b");
        }
        if !self.case {
            pat = format!("(?i){pat}");
        }
        // The empty needle matches nothing: Finder keeps the user's text to say so.
        regex::RegexBuilder::new(&if needle.is_empty() { String::new() } else { pat }).size_limit(1 << 22).build().map(|r| Finder(r, self.regex)).map_err(|e| match e {
            regex::Error::Syntax(m) => m.lines().last().unwrap_or("").trim().to_string(),
            e => e.to_string(),
        })
    }
}
