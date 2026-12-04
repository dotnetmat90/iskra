//! Iskra Photos: an image viewer. `iskra-photos [FILE|FOLDER]`. AI agents drive it through
//! $XDG_RUNTIME_DIR/iskra-photos.sock (ipc.rs), which iskra-agent's photos_* tools use.

mod chooser;
mod desk;
mod ipc;
mod pic;

use chooser::{Chooser, Pick};
use cosmic::app::{Core, Task, context_drawer};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};
use cosmic::iced::{Alignment, ContentFit, Length, Size, Subscription, window};
use cosmic::widget::{self, button, icon, image::Handle, text, tooltip};
use cosmic::{Application, ApplicationExt, Element, executor};
use pic::{Op, Pic};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const ME: &str = "org.iskra.Photos.desktop";

fn main() -> cosmic::iced::Result {
    let arg = std::env::args().nth(1).filter(|a| !a.starts_with('-')).map(|a| ipc::expand(&a));
    cosmic::app::run::<App>(cosmic::app::Settings::default().size(Size::new(1100., 760.)), arg)
}

enum Dialog {
    Open(Chooser),
    OpenWith(Vec<(String, String)>),
}

struct App {
    core: Core,
    files: Vec<PathBuf>,
    idx: usize,
    pic: Option<Pic>,
    error: Option<String>,
    frame: usize,
    fit: bool,
    /// Bumped to reset the viewer's own zoom and pan.
    zoom_gen: u64,
    ops: Vec<Op>,
    seq: u64,
    busy: bool,
    thumbs: HashMap<PathBuf, Option<Handle>>,
    thumbs_busy: bool,
    slideshow: bool,
    dialog: Option<Dialog>,
    note: String,
    /// An agent call that is answered when the current load or save finishes.
    waiting: Option<ipc::Req>,
}

#[derive(Clone, Debug)]
enum Msg {
    Open(PathBuf),
    Loaded(u64, Result<Pic, String>),
    Prev,
    Next,
    Goto(usize),
    Fit(bool),
    Edit(Op),
    Save,
    Saved(Result<PathBuf, String>),
    Slideshow(bool),
    Tick,
    Frame,
    Delete,
    Wallpaper,
    OpenWith,
    Launch(usize),
    Info(bool),
    ShowOpen,
    Pick(Pick),
    CloseDialog,
    Thumb(PathBuf, Option<Handle>),
    ThumbsDone,
    Key(Key, Modifiers),
    Agent(ipc::Req),
}

fn folder(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && pic::is_image(p)).collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

fn size(n: u64) -> String {
    match n {
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / 1048576.),
        n => format!("{} KB", n.div_ceil(1024)),
    }
}

impl App {
    fn name(&self) -> String {
        self.files.get(self.idx).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn state(&self) -> Value {
        json!({
            "file": self.files.get(self.idx),
            "index": self.idx,
            "count": self.files.len(),
            "width": self.pic.as_ref().map(|p| p.width),
            "height": self.pic.as_ref().map(|p| p.height),
            "format": self.pic.as_ref().map(|p| p.format),
            "frames": self.pic.as_ref().map(|p| p.frames.len()),
            "zoom": if self.fit { "fit" } else { "actual" },
            "unsaved_edits": self.ops.iter().map(|o| format!("{o:?}")).collect::<Vec<_>>(),
            "slideshow": self.slideshow,
            "info_panel": self.core.window.show_context,
            "error": self.error,
        })
    }

    fn show(&mut self, i: usize) -> Task<Msg> {
        let Some(p) = self.files.get(i).cloned() else { return Task::none() };
        self.idx = i;
        self.seq += 1;
        self.busy = true;
        let seq = self.seq;
        let title = format!("{} — Iskra Photos", self.name());
        Task::batch([
            self.set_title(title),
            cosmic::task::future(async move { Msg::Loaded(seq, ipc::blocking(move || pic::load(&p)).await) }),
            self.thumbs_task(),
        ])
    }

    fn set_title(&mut self, t: String) -> Task<Msg> {
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(t, id),
            None => Task::none(),
        }
    }

    /// Thumbnails near the current picture, one at a time; far ones are dropped (memory).
    fn thumbs_task(&mut self) -> Task<Msg> {
        let (lo, hi) = (self.idx.saturating_sub(16), (self.idx + 17).min(self.files.len()));
        let keep: Vec<&PathBuf> = self.files[self.idx.saturating_sub(60)..(self.idx + 61).min(self.files.len())].iter().collect();
        self.thumbs.retain(|p, _| keep.contains(&p));
        if self.thumbs_busy {
            return Task::none();
        }
        let want: Vec<PathBuf> = self.files[lo..hi].iter().filter(|p| !self.thumbs.contains_key(*p)).cloned().collect();
        if want.is_empty() {
            return Task::none();
        }
        self.thumbs_busy = true;
        cosmic::task::stream(cosmic::iced::stream::channel(4, move |mut tx: cosmic::iced::futures::channel::mpsc::Sender<Msg>| async move {
            use cosmic::iced::futures::SinkExt;
            for p in want {
                let q = p.clone();
                let h = ipc::blocking(move || pic::thumb(&q)).await;
                let _ = tx.send(Msg::Thumb(p, h)).await;
            }
            let _ = tx.send(Msg::ThumbsDone).await;
        }))
    }

    fn reply(&mut self, r: Result<(), String>) {
        if let Some(w) = self.waiting.take() {
            w.reply(r.map(|_| self.state()));
        }
    }

    /// Picks up files added or removed since the folder was read.
    fn rescan(&mut self) {
        let (Some(cur), Some(dir)) = (self.files.get(self.idx).cloned(), self.files.first().and_then(|p| p.parent()).map(Path::to_path_buf)) else { return };
        self.files = folder(&dir);
        if !self.files.contains(&cur) {
            self.files.insert(self.idx.min(self.files.len()), cur.clone());
        }
        self.idx = self.files.iter().position(|f| *f == cur).unwrap_or(0);
    }

    fn agent(&mut self, r: ipc::Req) -> Task<Msg> {
        let path = r.str("path").map(ipc::expand);
        if matches!(r.tool.as_str(), "photos_list" | "photos_goto") {
            self.rescan();
        }
        let msg = match r.tool.as_str() {
            "photos_state" => return self.answer(r, Ok(Value::Null)),
            "photos_list" => {
                let names: Vec<_> = self.files.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                let v = json!({"folder": self.files.first().and_then(|p| p.parent()), "files": names, "index": self.idx});
                return self.answer(r, Ok(v));
            }
            "photos_info" => {
                let v = self.pic.as_ref().map(|p| {
                    let mut m = serde_json::Map::new();
                    for (k, v) in &p.exif {
                        m.insert((*k).into(), v.clone().into());
                    }
                    json!({"file": p.path, "width": p.width, "height": p.height, "format": p.format, "bytes": p.bytes, "exif": m})
                });
                return self.answer(r, v.ok_or_else(|| "no picture is open".into()));
            }
            "photos_open" => match path {
                Some(p) => Msg::Open(p),
                None => return self.answer(r, Err("missing path".into())),
            },
            "photos_next" => Msg::Next,
            "photos_prev" => Msg::Prev,
            "photos_goto" => {
                let by_name = r.str("name").and_then(|n| self.files.iter().position(|p| p.file_name().is_some_and(|f| f.to_string_lossy() == n)));
                match by_name.or(r.num("index").map(|i| i as usize)).filter(|i| *i < self.files.len()) {
                    Some(i) => Msg::Goto(i),
                    None => return self.answer(r, Err("no such picture in the folder".into())),
                }
            }
            "photos_zoom" => Msg::Fit(r.str("mode") != Some("actual")),
            "photos_rotate" => Msg::Edit(if r.str("direction") == Some("left") { Op::RotLeft } else { Op::RotRight }),
            "photos_flip" => Msg::Edit(if r.str("axis") == Some("vertical") { Op::FlipV } else { Op::FlipH }),
            "photos_save" => Msg::Save,
            "photos_slideshow" => Msg::Slideshow(r.flag("on").unwrap_or(!self.slideshow)),
            "photos_show_info" => Msg::Info(r.flag("on").unwrap_or(!self.core.window.show_context)),
            "photos_delete" => Msg::Delete,
            "photos_set_wallpaper" => Msg::Wallpaper,
            "photos_open_with" => {
                let Some(p) = self.files.get(self.idx).cloned() else { return self.answer(r, Err("no picture is open".into())) };
                let apps = desk::apps_for(pic::mime(&p), ME);
                return match r.str("app") {
                    None => self.answer(r, Ok(json!(apps.iter().map(|(n, _)| n).collect::<Vec<_>>()))),
                    Some(a) => {
                        let res = match apps.iter().find(|(n, _)| n.eq_ignore_ascii_case(a)) {
                            Some((_, x)) => desk::launch(x, &p),
                            None => Err(format!("no app named {a} opens this file")),
                        };
                        self.answer(r, res.map(|_| Value::Null))
                    }
                };
            }
            t => {
                let e = format!("unknown tool {t}");
                return self.answer(r, Err(e));
            }
        };
        self.note.clear();
        let t = self.update(msg);
        self.waiting = Some(r);
        if !self.busy {
            let e = self.note.starts_with("Error: ").then(|| self.note[7..].to_string());
            self.reply(e.map_or(Ok(()), Err));
        }
        t
    }

    fn answer(&mut self, r: ipc::Req, v: Result<Value, String>) -> Task<Msg> {
        r.reply(v.map(|v| if v.is_null() { self.state() } else { v }));
        Task::none()
    }

    fn fail(&mut self, e: String) {
        self.note = format!("Error: {e}");
    }

    fn tool(&self, icon_name: &'static str, tip: &'static str, msg: Option<Msg>) -> Element<'_, Msg> {
        tooltip(button::icon(icon::from_name(icon_name)).on_press_maybe(msg), text(tip), tooltip::Position::Bottom).into()
    }
}

impl cosmic::Application for App {
    type Executor = executor::Default;
    type Flags = Option<PathBuf>;
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Photos";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, arg: Option<PathBuf>) -> (Self, Task<Msg>) {
        let mut app = App {
            core,
            files: vec![],
            idx: 0,
            pic: None,
            error: None,
            frame: 0,
            fit: true,
            zoom_gen: 0,
            ops: vec![],
            seq: 0,
            busy: false,
            thumbs: HashMap::new(),
            thumbs_busy: false,
            slideshow: false,
            dialog: None,
            note: String::new(),
            waiting: None,
        };
        let t = match arg {
            Some(p) => app.update(Msg::Open(p)),
            None => app.set_title("Iskra Photos".into()),
        };
        (app, t)
    }

    fn header_start(&self) -> Vec<Element<'_, Msg>> {
        let some = !self.files.is_empty();
        vec![
            self.tool("document-open-symbolic", "Open (Ctrl+O)", Some(Msg::ShowOpen)),
            self.tool("go-previous-symbolic", "Previous (Left)", some.then_some(Msg::Prev)),
            self.tool("go-next-symbolic", "Next (Right)", some.then_some(Msg::Next)),
        ]
    }

    fn header_end(&self) -> Vec<Element<'_, Msg>> {
        let p = self.pic.is_some();
        let on = |m: Msg| p.then_some(m);
        vec![
            self.tool("zoom-fit-best-symbolic", "Fit to window (0)", on(Msg::Fit(true))),
            self.tool("zoom-original-symbolic", "Actual size (1)", on(Msg::Fit(false))),
            self.tool("object-rotate-left-symbolic", "Rotate left (Ctrl+L)", on(Msg::Edit(Op::RotLeft))),
            self.tool("object-rotate-right-symbolic", "Rotate right (Ctrl+R)", on(Msg::Edit(Op::RotRight))),
            self.tool("object-flip-horizontal-symbolic", "Flip horizontally", on(Msg::Edit(Op::FlipH))),
            self.tool("object-flip-vertical-symbolic", "Flip vertically", on(Msg::Edit(Op::FlipV))),
            self.tool("document-save-symbolic", "Save (Ctrl+S)", (!self.ops.is_empty()).then_some(Msg::Save)),
            self.tool("media-playback-start-symbolic", "Slideshow (F5)", on(Msg::Slideshow(true))),
            self.tool("preferences-desktop-wallpaper-symbolic", "Set as wallpaper", on(Msg::Wallpaper)),
            self.tool("document-send-symbolic", "Open with…", on(Msg::OpenWith)),
            self.tool("user-trash-symbolic", "Delete to trash (Delete)", on(Msg::Delete)),
            self.tool("dialog-information-symbolic", "Info (I)", on(Msg::Info(!self.core.window.show_context))),
        ]
    }

    fn context_drawer(&self) -> Option<context_drawer::ContextDrawer<'_, Msg>> {
        let p = self.pic.as_ref()?;
        let row = |k: &str, v: String| widget::settings::item(k.to_string(), text::body(v));
        let mut file = widget::settings::section().title("File");
        file = file
            .add(row("Name", self.name()))
            .add(row("Folder", p.path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()))
            .add(row("Size", size(p.bytes)))
            .add(row("Dimensions", format!("{} × {}", p.width, p.height)))
            .add(row("Format", if p.frames.len() > 1 { format!("{} ({} frames)", p.format, p.frames.len()) } else { p.format.into() }));
        let mut col = cosmic::iced::widget::Column::new().spacing(16).push(file);
        if !p.exif.is_empty() {
            let mut cam = widget::settings::section().title("Camera");
            for (k, v) in &p.exif {
                cam = cam.add(row(k, v.clone()));
            }
            col = col.push(cam);
        }
        Some(context_drawer::context_drawer(col, Msg::Info(false)).title("Info"))
    }

    fn dialog(&self) -> Option<Element<'_, Msg>> {
        match self.dialog.as_ref()? {
            Dialog::Open(c) => Some(c.view("Open a picture", Msg::Pick)),
            Dialog::OpenWith(apps) => {
                let mut list = cosmic::iced::widget::Column::new().spacing(4);
                for (i, (n, _)) in apps.iter().enumerate() {
                    list = list.push(button::text(n.as_str()).width(Length::Fill).on_press(Msg::Launch(i)));
                }
                if apps.is_empty() {
                    list = list.push(text::body("No other app opens this kind of file."));
                }
                Some(
                    widget::dialog()
                        .title("Open with")
                        .control(widget::scrollable(list).height(Length::Shrink))
                        .secondary_action(button::standard("Cancel").on_press(Msg::CloseDialog))
                        .into(),
                )
            }
        }
    }

    fn footer(&self) -> Option<Element<'_, Msg>> {
        if self.slideshow || self.files.is_empty() {
            return None;
        }
        let mut s = format!("{}   {} / {}", self.name(), self.idx + 1, self.files.len());
        if let Some(p) = &self.pic {
            s += &format!("   {} × {}   {}   {}", p.width, p.height, size(p.bytes), if self.fit { "Fit" } else { "100%" });
        }
        if !self.ops.is_empty() {
            s += "   • edited";
        }
        if !self.note.is_empty() {
            s += &format!("   {}", self.note);
        }
        Some(widget::container(text::caption(s)).padding([4, 12]).into())
    }

    fn on_escape(&mut self) -> Task<Msg> {
        if self.dialog.is_some() {
            self.dialog = None;
        } else if self.slideshow {
            return self.update(Msg::Slideshow(false));
        } else if self.core.window.show_context {
            self.core.window.show_context = false;
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        use cosmic::iced::event::{self, Event, Status};
        use cosmic::iced::keyboard::Event as K;
        let mut subs = vec![
            ipc::serve("iskra-photos").map(Msg::Agent),
            event::listen_with(|e, status, _| match e {
                Event::Keyboard(K::KeyPressed { key, modifiers, .. }) if status == Status::Ignored => Some(Msg::Key(key, modifiers)),
                _ => None,
            }),
        ];
        if self.slideshow {
            subs.push(cosmic::iced::time::every(Duration::from_secs(4)).map(|_| Msg::Tick));
        }
        if let Some((_, d)) = self.pic.as_ref().filter(|p| p.frames.len() > 1).and_then(|p| p.frames.get(self.frame)) {
            subs.push(cosmic::iced::time::every(*d).map(|_| Msg::Frame));
        }
        Subscription::batch(subs)
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Agent(r) => return self.agent(r),
            Msg::Open(p) => {
                self.dialog = None;
                let (dir, file) = if p.is_dir() { (p.clone(), None) } else { (p.parent().map(Path::to_path_buf).unwrap_or_default(), Some(p.clone())) };
                if file.as_ref().is_some_and(|f| !f.is_file()) {
                    self.fail(format!("{} does not exist", p.display()));
                    return Task::none();
                }
                self.files = folder(&dir);
                if let Some(f) = file.filter(|f| !self.files.contains(f)) {
                    self.files.push(f); // opened on purpose, whatever its extension
                }
                if self.files.is_empty() {
                    self.pic = None;
                    self.error = Some(format!("No pictures in {}", dir.display()));
                    return Task::none();
                }
                let i = self.files.iter().position(|f| Some(f) == Some(&p)).unwrap_or(0);
                return self.show(i);
            }
            Msg::Loaded(seq, r) => {
                if seq != self.seq {
                    return Task::none();
                }
                self.busy = false;
                self.frame = 0;
                self.ops.clear();
                self.zoom_gen += 1;
                match r {
                    Ok(p) => {
                        self.pic = Some(p);
                        self.error = None;
                        self.reply(Ok(()));
                    }
                    Err(e) => {
                        self.pic = None;
                        self.error = Some(format!("Cannot open {}: {e}", self.name()));
                        self.reply(Err(e));
                    }
                }
            }
            Msg::Prev | Msg::Next | Msg::Tick if !self.files.is_empty() => {
                let n = self.files.len();
                let i = if matches!(msg, Msg::Prev) { (self.idx + n - 1) % n } else { (self.idx + 1) % n };
                return self.show(i);
            }
            Msg::Goto(i) => return self.show(i),
            Msg::Fit(f) => {
                self.fit = f;
                self.zoom_gen += 1;
            }
            Msg::Edit(op) => {
                if let Some(p) = &mut self.pic {
                    p.edit(op);
                    self.ops.push(op);
                    self.zoom_gen += 1;
                }
            }
            Msg::Save => {
                if let (Some(p), false) = (self.files.get(self.idx).cloned(), self.ops.is_empty()) {
                    self.busy = true;
                    let ops = self.ops.clone();
                    return cosmic::task::future(async move { Msg::Saved(ipc::blocking(move || pic::save(&p, &ops)).await) });
                }
            }
            Msg::Saved(r) => {
                self.busy = false;
                match r {
                    Ok(out) => {
                        self.ops.clear();
                        self.thumbs.remove(&out);
                        self.note = format!("Saved {}", out.file_name().unwrap_or_default().to_string_lossy());
                        if !self.files.contains(&out) {
                            self.files.push(out);
                        }
                        self.reply(Ok(()));
                        return self.thumbs_task();
                    }
                    Err(e) => {
                        self.fail(e.clone());
                        self.reply(Err(e));
                    }
                }
            }
            Msg::Slideshow(on) => {
                self.slideshow = on && self.pic.is_some();
                self.core.window.show_headerbar = !self.slideshow;
                self.core.window.show_context = false;
                self.fit = true;
                self.zoom_gen += 1;
                let mode = if self.slideshow { window::Mode::Fullscreen } else { window::Mode::Windowed };
                if let Some(id) = self.core.main_window_id() {
                    return window::set_mode(id, mode);
                }
            }
            Msg::Frame => {
                if let Some(p) = &self.pic {
                    self.frame = (self.frame + 1) % p.frames.len().max(1);
                }
            }
            Msg::Delete => {
                let Some(p) = self.files.get(self.idx).cloned() else { return Task::none() };
                if let Err(e) = desk::trash(&p) {
                    self.fail(format!("Cannot move to trash: {e}"));
                    return Task::none();
                }
                self.files.remove(self.idx);
                self.thumbs.remove(&p);
                self.note = format!("Moved {} to the trash", p.file_name().unwrap_or_default().to_string_lossy());
                if self.files.is_empty() {
                    self.pic = None;
                    self.error = Some("No more pictures here".into());
                    return Task::none();
                }
                return self.show(self.idx.min(self.files.len() - 1));
            }
            Msg::Wallpaper => {
                if let Some(p) = self.files.get(self.idx) {
                    match desk::set_wallpaper(p) {
                        Ok(()) => self.note = "Set as wallpaper".into(),
                        Err(e) => self.fail(e),
                    }
                }
            }
            Msg::OpenWith => {
                if let Some(p) = self.files.get(self.idx) {
                    self.dialog = Some(Dialog::OpenWith(desk::apps_for(pic::mime(p), ME)));
                }
            }
            Msg::Launch(i) => {
                if let (Some(Dialog::OpenWith(apps)), Some(p)) = (self.dialog.take(), self.files.get(self.idx))
                    && let Some((_, x)) = apps.get(i)
                    && let Err(e) = desk::launch(x, p)
                {
                    self.fail(e);
                }
            }
            Msg::Info(on) => self.core.window.show_context = on && self.pic.is_some(),
            Msg::ShowOpen => {
                let dir = self.files.get(self.idx).and_then(|p| p.parent()).map(Path::to_path_buf).unwrap_or_else(|| {
                    let h = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
                    if h.join("Pictures").is_dir() { h.join("Pictures") } else { h }
                });
                self.dialog = Some(Dialog::Open(Chooser::new(dir, pic::EXTS)));
            }
            Msg::Pick(p) => {
                if let Some(Dialog::Open(c)) = &mut self.dialog
                    && let Some(r) = c.update(p)
                {
                    self.dialog = None;
                    if let Some(f) = r {
                        return self.update(Msg::Open(f));
                    }
                }
            }
            Msg::CloseDialog => self.dialog = None,
            Msg::Thumb(p, h) => {
                self.thumbs.insert(p, h);
            }
            Msg::ThumbsDone => {
                self.thumbs_busy = false;
                return self.thumbs_task();
            }
            Msg::Key(key, m) => {
                if self.dialog.is_some() {
                    return Task::none();
                }
                let ctrl = m.control() || m.logo();
                let msg = match key.as_ref() {
                    Key::Named(Named::ArrowLeft) => Msg::Prev,
                    Key::Named(Named::ArrowRight) | Key::Character(" ") => Msg::Next,
                    Key::Named(Named::Home) => Msg::Goto(0),
                    Key::Named(Named::End) => Msg::Goto(self.files.len().saturating_sub(1)),
                    Key::Named(Named::Delete) => Msg::Delete,
                    Key::Named(Named::F5) => Msg::Slideshow(!self.slideshow),
                    Key::Named(Named::F11) => Msg::Slideshow(!self.slideshow),
                    Key::Character("o") if ctrl => Msg::ShowOpen,
                    Key::Character("s") if ctrl => Msg::Save,
                    Key::Character("r") if ctrl => Msg::Edit(Op::RotRight),
                    Key::Character("l") if ctrl => Msg::Edit(Op::RotLeft),
                    Key::Character("0") => Msg::Fit(true),
                    Key::Character("1") => Msg::Fit(false),
                    Key::Character("i") => Msg::Info(!self.core.window.show_context),
                    _ => return Task::none(),
                };
                return self.update(msg);
            }
            _ => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let main: Element<Msg> = match (&self.pic, &self.error) {
            (Some(p), _) => {
                let h = p.frames[self.frame.min(p.frames.len() - 1)].0.clone();
                let v = cosmic::iced::widget::image::viewer(h)
                    .content_fit(if self.fit { ContentFit::Contain } else { ContentFit::None })
                    .min_scale(0.05)
                    .max_scale(32.)
                    .scale_step(0.15)
                    .width(Length::Fill)
                    .height(Length::Fill);
                cosmic::iced::widget::keyed_column([(self.zoom_gen, Element::from(v))]).into()
            }
            (None, Some(e)) => widget::container(text::body(e.clone())).center(Length::Fill).into(),
            _ if self.busy => widget::container(text::body("Opening…")).center(Length::Fill).into(),
            _ => widget::container(
                cosmic::iced::widget::Column::new()
                    .spacing(12)
                    .align_x(Alignment::Center)
                    .push(icon::from_name("image-x-generic-symbolic").size(64))
                    .push(text::title3("Iskra Photos"))
                    .push(button::suggested("Open a picture").on_press(Msg::ShowOpen)),
            )
            .center(Length::Fill)
            .into(),
        };
        if self.slideshow {
            return widget::container(main).class(cosmic::theme::Container::Background).into();
        }
        if self.files.len() < 2 {
            return main;
        }
        let strip = cosmic::iced::widget::responsive(move |s: Size| {
            let n = ((s.width / 76.) as usize).max(1);
            let lo = self.idx.saturating_sub(n / 2).min(self.files.len().saturating_sub(n));
            let mut row = cosmic::iced::widget::Row::new().spacing(4);
            for i in lo..(lo + n).min(self.files.len()) {
                let inner: Element<Msg> = match self.thumbs.get(&self.files[i]) {
                    Some(Some(h)) => widget::image(h.clone()).content_fit(ContentFit::Cover).width(64).height(64).into(),
                    _ => widget::container(icon::from_name("image-x-generic-symbolic").size(24)).center(Length::Fixed(64.)).into(),
                };
                row = row.push(button::custom(inner).padding(2).class(cosmic::theme::Button::Image).selected(i == self.idx).on_press(Msg::Goto(i)));
            }
            widget::container(row).center_x(Length::Fill).into()
        });
        cosmic::iced::widget::Column::new()
            .push(main)
            .push(widget::container(strip).height(Length::Fixed(80.)).padding([4, 8]))
            .into()
    }
}
