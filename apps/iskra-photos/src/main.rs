//! Iskra Photos: an image viewer. `iskra-photos [FILE|FOLDER]`. AI agents drive it through
//! $XDG_RUNTIME_DIR/iskra-photos.sock (ipc.rs), which iskra-agent's photos_* tools use.

mod ai;
mod chooser;
mod desk;
mod i18n;
mod ipc;
mod pic;
mod style;

use chooser::{Chooser, Pick};
use cosmic::app::{Core, Task};
use i18n::{tr, trf};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};
use cosmic::iced::{Alignment, ContentFit, Length, Size, Subscription, window};
use cosmic::widget::{self, button, image::Handle, text};
use cosmic::{Application, ApplicationExt, Element, executor};
use pic::{Op, Pic};
use style::Kind;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const ME: &str = "org.iskra.Photos.desktop";

fn main() -> cosmic::iced::Result {
    let arg = std::env::args().nth(1).filter(|a| !a.starts_with('-')).map(|a| ipc::expand(&a));
    cosmic::app::run::<App>(style::settings(1180., 780.), arg)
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
    /// The details panel on the right.
    info: bool,
    /// The crop and edit bar under the toolbar.
    cropping: bool,
    /// Difference hashes of the folder's pictures (None: could not be read).
    hashes: HashMap<PathBuf, Option<u64>>,
    /// "Find similar": the pictures like the current one, which the filmstrip then shows.
    similar: Option<Vec<PathBuf>>,
    /// What the filmstrip shows instead of the folder ("Similar to …", "Best 10 for an album").
    strip_label: String,
    /// The AI action in the details panel, and an agent call waiting for it.
    ai: Option<ai::State>,
    ai_req: Option<ipc::Req>,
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
    Crop(bool),
    Revert,
    FindSimilar,
    Hashed(HashMap<PathBuf, Option<u64>>),
    AllPhotos,
    Ai(&'static str),
    AiDone(&'static str, Result<ai::Answer, String>, Vec<PathBuf>),
}

fn folder(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && pic::is_image(p)).collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

fn size(n: u64) -> String {
    match n {
        n if n >= 1 << 20 => {
            let mb = format!("{:.1} MB", n as f64 / 1048576.);
            if i18n::polish() { mb.replace('.', ",") } else { mb }
        }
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
            "info_panel": self.info,
            "crop_bar": self.cropping,
            "similar": self.similar.as_ref().map(|v| v.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect::<Vec<_>>()),
            "error": self.error,
        })
    }

    fn show(&mut self, i: usize) -> Task<Msg> {
        let Some(p) = self.files.get(i).cloned() else { return Task::none() };
        self.idx = i;
        self.seq += 1;
        self.busy = true;
        let seq = self.seq;
        let title = format!("{} — {}", self.name(), tr("Iskra Photos"));
        let dir = p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.set_header_title(trf("{} · {} of {}", &[&dir, &(i + 1).to_string(), &self.files.len().to_string()]));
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
        let near = &self.files[self.idx.saturating_sub(60)..(self.idx + 61).min(self.files.len())];
        let similar = self.similar.as_deref().unwrap_or_default();
        self.thumbs.retain(|p, _| near.contains(p) || similar.contains(p));
        if self.thumbs_busy {
            return Task::none();
        }
        let strip = self.similar.as_deref().unwrap_or(&self.files[lo..hi]);
        let want: Vec<PathBuf> = strip.iter().filter(|p| !self.thumbs.contains_key(*p)).cloned().collect();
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
            "photos_details" => Msg::Info(r.flag("on").unwrap_or(!self.info)),
            "photos_crop" => match r.str("ratio").and_then(|s| s.split_once(':')).and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))) {
                Some((a, b)) if a > 0 && b > 0 => Msg::Edit(Op::Crop(a, b)),
                _ => return self.answer(r, Err("give ratio as width:height, e.g. 1:1, 4:3, 3:2 or 16:9".into())),
            },
            "photos_undo_edits" => Msg::Revert,
            "photos_find_similar" => Msg::FindSimilar,
            "photos_show_all" => Msg::AllPhotos,
            "photos_describe" | "photos_best10" => {
                if self.pic.is_none() {
                    return self.answer(r, Err("no picture is open".into()));
                }
                let a = if r.tool == "photos_describe" { "describe" } else { "best10" };
                if let Some(old) = self.ai_req.replace(r) {
                    old.reply(Err("replaced by a newer AI request".into()));
                }
                return self.update(Msg::Ai(a));
            }
            "photos_trash" => Msg::Delete,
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
            let e = self.note.strip_prefix(tr("Error: ")).map(str::to_string);
            self.reply(e.map_or(Ok(()), Err));
        }
        t
    }

    fn answer(&mut self, r: ipc::Req, v: Result<Value, String>) -> Task<Msg> {
        r.reply(v.map(|v| if v.is_null() { self.state() } else { v }));
        Task::none()
    }

    fn fail(&mut self, e: String) {
        self.note = format!("{}{e}", tr("Error: "));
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
            info: true,
            cropping: false,
            hashes: HashMap::new(),
            similar: None,
            strip_label: String::new(),
            ai: None,
            ai_req: None,
        };
        let t = match arg {
            Some(p) => app.update(Msg::Open(p)),
            None => app.set_title(tr("Iskra Photos").into()),
        };
        (app, t)
    }

    fn dialog(&self) -> Option<Element<'_, Msg>> {
        match self.dialog.as_ref()? {
            Dialog::Open(c) => Some(c.view(tr("Open a picture"), Msg::Pick)),
            Dialog::OpenWith(apps) => {
                let mut list = cosmic::iced::widget::Column::new().spacing(4);
                for (i, (n, _)) in apps.iter().enumerate() {
                    list = list.push(button::text(n.as_str()).width(Length::Fill).on_press(Msg::Launch(i)));
                }
                if apps.is_empty() {
                    list = list.push(text::body(tr("No other app opens this kind of file.")));
                }
                Some(
                    widget::dialog()
                        .title(tr("Open with"))
                        .control(widget::scrollable(list).height(Length::Shrink))
                        .secondary_action(button::standard(tr("Cancel")).on_press(Msg::CloseDialog))
                        .into(),
                )
            }
        }
    }

    fn on_escape(&mut self) -> Task<Msg> {
        if self.dialog.is_some() {
            self.dialog = None;
        } else if self.slideshow {
            return self.update(Msg::Slideshow(false));
        } else if self.cropping {
            self.cropping = false;
        } else if self.similar.is_some() {
            self.similar = None;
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
                    self.fail(trf("{} does not exist", &[&p.display().to_string()]));
                    return Task::none();
                }
                self.files = folder(&dir);
                if let Some(f) = file.filter(|f| !self.files.contains(f)) {
                    self.files.push(f); // opened on purpose, whatever its extension
                }
                if self.files.is_empty() {
                    self.pic = None;
                    self.error = Some(trf("No pictures in {}", &[&dir.display().to_string()]));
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
                        self.error = Some(trf("Cannot open {}: {}", &[&self.name(), &e]));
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
                        self.note = trf("Saved {}", &[&out.file_name().unwrap_or_default().to_string_lossy()]);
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
                    self.fail(trf("Cannot move to trash: {}", &[&e]));
                    return Task::none();
                }
                self.files.remove(self.idx);
                self.thumbs.remove(&p);
                if let Some(v) = &mut self.similar {
                    v.retain(|f| *f != p);
                }
                self.note = trf("Moved {} to the trash", &[&p.file_name().unwrap_or_default().to_string_lossy()]);
                if self.files.is_empty() {
                    self.pic = None;
                    self.error = Some(tr("No more pictures here").into());
                    return Task::none();
                }
                return self.show(self.idx.min(self.files.len() - 1));
            }
            Msg::Wallpaper => {
                if let Some(p) = self.files.get(self.idx) {
                    match desk::set_wallpaper(p) {
                        Ok(()) => self.note = tr("Set as wallpaper").into(),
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
            Msg::Info(on) => self.info = on,
            Msg::Crop(on) => self.cropping = on && self.pic.is_some(),
            Msg::Revert => {
                if !self.ops.is_empty() {
                    return self.show(self.idx);
                }
            }
            Msg::Ai(what) => {
                let Some(cur) = self.files.get(self.idx).cloned() else { return Task::none() };
                if matches!(self.ai, Some(ai::State::Asking(_))) {
                    return Task::none();
                }
                self.info = true;
                let dir = ai::scratch("photos");
                if what == "describe" {
                    self.ai = Some(ai::State::Asking(tr("Describe this photo")));
                    return cosmic::task::future(async move {
                        let r = ipc::blocking(move || {
                            let f = dir.join("photo.jpg");
                            pic::small_jpeg(&cur, 1024, &f).ok_or(tr("cannot read this picture"))?;
                            let mut prompt = "Describe this photo in 3 to 5 short sentences: what it shows, the place and time of day if you can tell, and anything notable. Plain text, no lists.".to_string();
                            if i18n::polish() {
                                prompt += " Answer in Polish.";
                            }
                            let r = ai::ask(
                                &prompt,
                                None,
                                &[f.clone()],
                                false,
                            );
                            let _ = std::fs::remove_file(f);
                            r
                        })
                        .await;
                        Msg::AiDone(what, r, vec![])
                    });
                }
                // Best 10: up to 40 photos around the shown one, as small thumbnails.
                let lo = self.idx.saturating_sub(20).min(self.files.len().saturating_sub(40));
                let pool: Vec<PathBuf> = self.files[lo..(lo + 40).min(self.files.len())].to_vec();
                if pool.len() < 2 {
                    self.ai = Some(ai::State::Failed(tr("Best 10 for an album"), tr("There is only one photo in this folder.").into()));
                    return Task::none();
                }
                self.ai = Some(ai::State::Asking(tr("Best 10 for an album")));
                return cosmic::task::future(async move {
                    let p = pool.clone();
                    let r = ipc::blocking(move || {
                        let mut shots = vec![];
                        for (i, f) in p.iter().enumerate() {
                            let out = dir.join(format!("{i:02}.jpg"));
                            if pic::small_jpeg(f, 256, &out).is_some() {
                                shots.push(out);
                            }
                        }
                        let mut prompt = format!(
                            "These are {} photos, numbered from 0 in the order given. Pick the 10 best for a photo album: sharp, well composed, varied,                              no near-duplicates (fewer if there are not 10 good ones). Answer only JSON: {{\"picks\": [numbers, best first], \"why\": \"one sentence\"}}.",
                            shots.len()
                        );
                        if i18n::polish() {
                            prompt += " Write \"why\" in Polish.";
                        }
                        let r = ai::ask(&prompt, None, &shots, true);
                        shots.iter().for_each(|f| drop(std::fs::remove_file(f)));
                        r
                    })
                    .await;
                    Msg::AiDone(what, r, pool)
                });
            }
            Msg::AiDone(what, r, pool) => {
                let label = if what == "describe" { tr("Describe this photo") } else { tr("Best 10 for an album") };
                let res = match r {
                    Err(e) => Err(e),
                    Ok(a) if what == "describe" => Ok((a.text.clone(), json!({"description": a.text}))),
                    Ok(a) => {
                        let picks: Vec<PathBuf> = a.json["picks"].as_array().into_iter().flatten().filter_map(|v| pool.get(v.as_u64()? as usize).cloned()).take(10).collect();
                        if picks.is_empty() {
                            Err(tr("The AI picked no photos.").to_string())
                        } else {
                            let names: Vec<String> = picks.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                            let why = a.json["why"].as_str().unwrap_or_default().to_string();
                            self.strip_label = tr("Best 10 for an album").into();
                            self.similar = Some(picks);
                            Ok((format!("{why}\n\n{}", trf("The filmstrip shows the {} picks.", &[&names.len().to_string()])), json!({"picks": names, "why": why})))
                        }
                    }
                };
                self.ai = Some(match &res {
                    Ok((t, _)) => ai::State::Done(label, t.clone()),
                    Err(e) => ai::State::Failed(label, e.clone()),
                });
                if let Some(q) = self.ai_req.take() {
                    q.reply(res.map(|(_, v)| v));
                }
                return self.thumbs_task();
            }
            Msg::AllPhotos => {
                self.similar = None;
                self.strip_label.clear();
                return self.thumbs_task();
            }
            Msg::FindSimilar => {
                let want: Vec<PathBuf> = self.files.iter().filter(|p| !self.hashes.contains_key(*p)).cloned().collect();
                if self.pic.is_none() {
                    return Task::none();
                }
                self.busy = true;
                self.note = tr("Looking for similar photos…").into();
                return cosmic::task::future(async move {
                    Msg::Hashed(ipc::blocking(move || want.into_iter().map(|p| (pic::hash(&p), p)).map(|(h, p)| (p, h)).collect()).await)
                });
            }
            Msg::Hashed(h) => {
                self.busy = false;
                self.hashes.extend(h);
                let Some(cur) = self.files.get(self.idx).cloned() else { return Task::none() };
                let Some(Some(me)) = self.hashes.get(&cur).copied() else {
                    self.fail(tr("cannot read this picture to compare it").into());
                    self.reply(Err("cannot read this picture to compare it".into()));
                    return Task::none();
                };
                // ponytail: 64-bit dHash, Hamming distance ≤ 12; an embedding model would find "same subject".
                let mut near: Vec<(u32, PathBuf)> = self
                    .files
                    .iter()
                    .filter(|p| **p != cur)
                    .filter_map(|p| Some(((self.hashes.get(p).copied()?? ^ me).count_ones(), p.clone())))
                    .filter(|(d, _)| *d <= 12)
                    .collect();
                near.sort();
                near.truncate(30);
                self.note = match near.len() {
                    0 => tr("No similar photos in this folder").into(),
                    n => i18n::similar(n),
                };
                self.strip_label = trf("Similar to {}", &[&self.name()]);
                self.similar = Some(std::iter::once(cur).chain(near.into_iter().map(|(_, p)| p)).collect());
                self.reply(Ok(()));
                return self.thumbs_task();
            }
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
                    Key::Character("i") => Msg::Info(!self.info),
                    Key::Character("c") if !ctrl => Msg::Crop(!self.cropping),
                    Key::Character("z") if ctrl => Msg::Revert,
                    _ => return Task::none(),
                };
                return self.update(msg);
            }
            _ => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        use cosmic::iced::widget::{Column, Row};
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
            (None, Some(e)) => widget::container(style::body(e.clone())).center(Length::Fill).into(),
            _ if self.busy => widget::container(style::meta(tr("Opening…"))).center(Length::Fill).into(),
            _ => widget::container(
                Column::new()
                    .spacing(16)
                    .align_x(Alignment::Center)
                    .push(style::icon(style::IMAGE).size(56))
                    .push(style::title(tr("No photo open")))
                    .push(style::meta(tr("Open a folder of photos to browse them, or drop one on Iskra Photos.")))
                    .push(style::tool(style::FOLDER, tr("Open a folder"), "", Kind::Primary, Some(Msg::ShowOpen))),
            )
            .center(Length::Fill)
            .into(),
        };
        let stage = widget::container(main).width(Length::Fill).height(Length::Fill).class(style::surface(style::BG, 0., None));
        if self.slideshow {
            return stage.into();
        }
        let p = self.pic.is_some();
        let on = |m: Msg| p.then_some(m);
        let some = self.files.len() > 1;
        let mut tools = vec![
            style::tool(style::FOLDER, tr("Folder"), tr("Open a picture or folder (Ctrl+O)"), Kind::Quiet, Some(Msg::ShowOpen)),
            style::tool(style::PREV, "", tr("Previous (Left)"), Kind::Quiet, some.then_some(Msg::Prev)),
            style::tool(style::NEXT, "", tr("Next (Right)"), Kind::Quiet, some.then_some(Msg::Next)),
            style::tool(style::ROTATE_RIGHT, tr("Rotate"), tr("Rotate right (Ctrl+R)"), Kind::Quiet, on(Msg::Edit(Op::RotRight))),
            style::tool(style::CROP, tr("Crop"), tr("Crop and flip (C)"), if self.cropping { Kind::On } else { Kind::Quiet }, on(Msg::Crop(!self.cropping))),
            style::tool(style::PLAY, tr("Slideshow"), tr("Slideshow (F5)"), Kind::Quiet, on(Msg::Slideshow(true))),
            style::tool(style::IMAGE, tr("Set as wallpaper"), "", Kind::Quiet, on(Msg::Wallpaper)),
            style::tool(style::SPARKLES, tr("Find similar"), tr("Photos in this folder that look like this one"), Kind::Ai, (p && !self.busy).then_some(Msg::FindSimilar)),
            style::fill(),
        ];
        if !self.ops.is_empty() {
            tools.push(style::tool(style::SAVE, tr("Save"), tr("Save the edits (Ctrl+S)"), Kind::Primary, (!self.busy).then_some(Msg::Save)));
        }
        tools.extend([
            style::tool(style::FIT, "", if self.fit { tr("Actual size (1)") } else { tr("Fit to window (0)") }, Kind::Quiet, on(Msg::Fit(!self.fit))),
            style::tool(style::INFO, "", tr("Details (I)"), if self.info { Kind::On } else { Kind::Quiet }, Some(Msg::Info(!self.info))),
            style::tool(style::TRASH, tr("Move to trash"), tr("Move to trash (Delete)"), Kind::Danger, on(Msg::Delete)),
        ]);
        let mut page = Column::new().push(style::toolbar(tools));
        if self.cropping {
            let ratio = |l: &'static str, a, b| style::chip(l, Kind::Secondary, on(Msg::Edit(Op::Crop(a, b))));
            page = page.push(style::toolbar(vec![
                style::meta(tr("Crop to")).into(),
                ratio(tr("Square"), 1, 1),
                ratio("4:3", 4, 3),
                ratio("3:2", 3, 2),
                ratio("16:9", 16, 9),
                style::tool(style::ROTATE_LEFT, "", tr("Rotate left (Ctrl+L)"), Kind::Quiet, on(Msg::Edit(Op::RotLeft))),
                style::tool(style::FLIP_H, "", tr("Flip horizontally"), Kind::Quiet, on(Msg::Edit(Op::FlipH))),
                style::tool(style::FLIP_V, "", tr("Flip vertically"), Kind::Quiet, on(Msg::Edit(Op::FlipV))),
                style::fill(),
                style::tool(style::UNDO, tr("Undo edits"), "Ctrl+Z", Kind::Quiet, (!self.ops.is_empty()).then_some(Msg::Revert)),
                style::tool(style::CHECK, tr("Done"), "", Kind::Secondary, Some(Msg::Crop(false))),
            ]));
        }
        // The filmstrip: the folder, or what "Find similar" found.
        let list: &[PathBuf] = self.similar.as_deref().unwrap_or(&self.files);
        let cur = self.files.get(self.idx);
        let at = list.iter().position(|f| Some(f) == cur).unwrap_or(0);
        let strip = cosmic::iced::widget::responsive(move |sz: Size| {
            let n = ((sz.width / 80.) as usize).max(1);
            let lo = at.saturating_sub(n / 2).min(list.len().saturating_sub(n));
            let mut row = Row::new().spacing(8);
            for f in &list[lo..(lo + n).min(list.len())] {
                let inner: Element<Msg> = match self.thumbs.get(f) {
                    Some(Some(h)) => widget::container(widget::image(h.clone()).width(64).height(64).border_radius([8.; 4]))
                        .width(64)
                        .height(64)
                        .clip(true)
                        .into(),
                    _ => widget::container(style::icon(style::IMAGE)).center(Length::Fixed(64.)).class(style::surface(style::SURFACE_3, 8., None)).into(),
                };
                let sel = Some(f) == cur;
                let i = self.files.iter().position(|x| x == f);
                row = row.push(
                    button::custom(inner)
                        .padding(2)
                        .class(cosmic::theme::Button::Custom {
                            active: Box::new(move |focus, _| thumb_style(sel, focus, false)),
                            disabled: Box::new(move |_| thumb_style(sel, false, false)),
                            hovered: Box::new(move |focus, _| thumb_style(sel, focus, true)),
                            pressed: Box::new(move |focus, _| thumb_style(sel, focus, true)),
                        })
                        .on_press_maybe(i.map(Msg::Goto)),
                );
            }
            widget::container(row).center_x(Length::Fill).into()
        });
        let mut film = Column::new().spacing(8);
        let mut status = Row::new().spacing(12).align_y(Alignment::Center);
        if let Some(v) = &self.similar {
            status = status.push(style::meta(format!("{} · {}", self.strip_label, i18n::photos(v.len())))).push(style::chip(tr("Show all photos"), Kind::Secondary, Some(Msg::AllPhotos)));
        }
        if !self.note.is_empty() {
            status = status.push(text(self.note.clone()).size(12).class(cosmic::theme::Text::Color(if self.note.starts_with(tr("Error: ")) { style::DANGER } else { style::TEXT_3 })));
        }
        film = film.push(status);
        if list.len() > 1 {
            film = film.push(widget::container(strip).height(Length::Fixed(68.)));
        }
        let left = Column::new()
            .push(stage)
            .push(widget::container(film).padding([12, 16]).width(Length::Fill).class(style::surface(style::BG, 0., None)));
        let mut body = Row::new().push(left);
        if self.info {
            body = body.push(style::hairline(true)).push(self.details());
        }
        page.push(body).into()
    }
}

fn thumb_style(sel: bool, focus: bool, hover: bool) -> cosmic::widget::button::Style {
    cosmic::widget::button::Style {
        border_radius: 10.0.into(),
        border_width: 2.,
        border_color: if sel { style::EMBER } else if hover { style::LINE_STRONG } else { cosmic::iced::Color::TRANSPARENT },
        outline_width: if focus { 2. } else { 0. },
        outline_color: style::EMBER,
        ..cosmic::widget::button::Style::new()
    }
}

impl App {
    /// The 320 px details panel: the file, the camera, and AI.
    fn details(&self) -> Element<'_, Msg> {
        use cosmic::iced::widget::Column;
        let mut c = Column::new().spacing(16).padding(20).width(Length::Fill);
        c = c.push(style::title(tr("Details")));
        match &self.pic {
            Some(p) => {
                let mut file = Column::new().spacing(12).push(style::heading(tr("File")));
                file = file
                    .push(style::field(tr("Name"), self.name()))
                    .push(style::field(tr("Folder"), p.path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()))
                    .push(style::field(tr("Size"), size(p.bytes)))
                    .push(style::field(tr("Dimensions"), format!("{} × {}", p.width, p.height)))
                    .push(style::field(tr("Format"), if p.frames.len() > 1 { trf("{} (frames: {})", &[p.format, &p.frames.len().to_string()]) } else { p.format.into() }));
                if !self.ops.is_empty() {
                    file = file.push(style::field(tr("Edits"), tr("Not saved yet (Ctrl+S saves, Ctrl+Z undoes)")));
                }
                c = c.push(file);
                if !p.exif.is_empty() {
                    let mut cam = Column::new().spacing(12).push(style::heading(tr("Camera")));
                    for (k, v) in &p.exif {
                        cam = cam.push(style::field(tr(k), v.clone()));
                    }
                    c = c.push(cam);
                }
                c = c.push(style::tool(style::OPEN_WITH, tr("Open with…"), "", Kind::Secondary, Some(Msg::OpenWith)));
            }
            None => c = c.push(style::meta(tr("No photo open."))),
        }
        c = c.push(style::hairline(false)).push(style::heading(tr("Ask AI")));
        let asking = matches!(self.ai, Some(ai::State::Asking(_)));
        for (label, ask) in [(tr("Describe this photo"), "describe"), (tr("Best 10 for an album"), "best10")] {
            c = c.push(style::chip(label, Kind::Ai, (self.pic.is_some() && !asking).then_some(Msg::Ai(ask))));
        }
        c = c.push(ai::view(self.ai.as_ref()));
        widget::container(widget::scrollable(c).id(widget::Id::new("details")))
            .width(Length::Fixed(320.))
            .height(Length::Fill)
            .class(style::surface(style::SURFACE_1, 0., None))
            .into()
    }

}
