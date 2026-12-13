//! Iskra Player: a music player. `iskra-player [FILE...]`. The library is ~/Music. AI agents drive
//! it through $XDG_RUNTIME_DIR/iskra-player.sock (iskra-agent's player_* tools); the panel and
//! media keys through MPRIS.

mod audio;
mod i18n;
#[path = "../../iskra-photos/src/ai.rs"]
mod ai;
#[path = "../../iskra-photos/src/ipc.rs"]
mod ipc;
mod library;
mod mpris;
#[path = "../../iskra-photos/src/style.rs"]
mod style;

use cosmic::app::{Core, Task};
use i18n::{tr, trf};
use cosmic::iced::keyboard::{Key, Modifiers, key::Named};
use cosmic::iced::{Alignment, ContentFit, Length, Size, Subscription};
use cosmic::widget::{self, button, image::Handle, text};
use style::Kind;
use cosmic::{Application, ApplicationExt, Element, executor};
use library::{Track, time};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

type Col<'a> = cosmic::iced::widget::Column<'a, Msg, cosmic::Theme, cosmic::Renderer>;
type Row<'a> = cosmic::iced::widget::Row<'a, Msg, cosmic::Theme, cosmic::Renderer>;

fn main() -> cosmic::iced::Result {
    let files: Vec<PathBuf> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).map(|a| ipc::expand(&a)).collect();
    cosmic::app::run::<App>(style::settings(1180., 780.), files)
}

fn music_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Music")
}

#[derive(Clone, Debug, PartialEq)]
enum View {
    Albums,
    Album(String),
    Artists,
    Artist(String),
    Tracks,
    Queue,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Repeat {
    Off,
    All,
    One,
}

struct App {
    core: Core,
    lib: Vec<Track>,
    scanning: bool,
    covers: HashMap<String, Option<Handle>>,
    covers_busy: bool,
    now_cover: Option<Handle>,
    view: View,
    search: String,
    queue: Vec<usize>,
    qpos: usize,
    shuffle: bool,
    repeat: Repeat,
    player: audio::Player,
    status: audio::Status,
    seeking: Option<f64>,
    seen_end: u64,
    mpris: Option<zbus::Connection>,
    published: mpris::State,
    art_file: Option<PathBuf>,
    note: String,
    /// Files given on the command line, played once the library is read.
    pending: Vec<PathBuf>,
    /// "Play something calm": the AI's pick, shown under the chip, and an agent call waiting for it.
    ai: Option<ai::State>,
    ai_req: Option<ipc::Req>,
}

#[derive(Clone, Debug)]
enum Msg {
    Scanned(Vec<Track>),
    Rescan,
    Cover(String, Option<Handle>),
    CoversDone,
    Show(View),
    Search(String),
    Play(Vec<usize>, usize),
    PlayPause,
    Next,
    Prev,
    SeekDrag(f64),
    SeekDone,
    Volume(f64),
    Shuffle,
    Repeat,
    Enqueue(usize),
    Dequeue(usize),
    Tick,
    Key(Key, Modifiers),
    Agent(ipc::Req),
    Mpris(mpris::Cmd),
    Published,
    Ai(&'static str),
    AiDone(Result<ai::Answer, String>),
}

/// A cheap random source for shuffling (no crate needed).
fn shuffle(v: &mut [usize]) {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

impl App {
    fn current(&self) -> Option<&Track> {
        self.queue.get(self.qpos).and_then(|i| self.lib.get(*i))
    }

    fn matches(&self, t: &Track) -> bool {
        let q = self.search.to_lowercase();
        q.is_empty() || [&t.title, &t.artist, &t.album, &t.album_artist].iter().any(|s| s.to_lowercase().contains(&q))
    }

    /// Track ids of an album, an artist, or what the search finds.
    fn album(&self, key: &str) -> Vec<usize> {
        (0..self.lib.len()).filter(|i| self.lib[*i].album_key() == key).collect()
    }
    fn artist(&self, a: &str) -> Vec<usize> {
        (0..self.lib.len()).filter(|i| self.lib[*i].artist == a || self.lib[*i].album_artist == a).collect()
    }
    fn found(&self) -> Vec<usize> {
        (0..self.lib.len()).filter(|i| self.matches(&self.lib[*i])).collect()
    }
    /// (key, title, artist, year, first track) of each album, in library order.
    fn albums(&self) -> Vec<(String, &str, &str, Option<u32>, usize)> {
        let mut out: Vec<(String, &str, &str, Option<u32>, usize)> = vec![];
        for (i, t) in self.lib.iter().enumerate() {
            let k = t.album_key();
            if self.matches(t) && !out.iter().any(|l| l.0 == k) {
                out.push((k, &t.album, &t.album_artist, t.year, i));
            }
        }
        out
    }
    fn artists(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.lib.iter().filter(|t| self.matches(t)).map(|t| t.album_artist.as_str()).collect();
        v.sort_by_key(|a| a.to_lowercase());
        v.dedup();
        v
    }

    fn play(&mut self, ids: Vec<usize>, start: usize) -> Task<Msg> {
        if ids.is_empty() {
            return Task::none();
        }
        self.queue = ids;
        self.qpos = start.min(self.queue.len() - 1);
        if self.shuffle {
            let first = self.queue.remove(self.qpos);
            shuffle(&mut self.queue);
            self.queue.insert(0, first);
            self.qpos = 0;
        }
        self.load(true)
    }

    fn load(&mut self, play: bool) -> Task<Msg> {
        let Some(t) = self.current().cloned() else { return Task::none() };
        self.note = match self.player.load(&t.path, play) {
            Ok(()) => String::new(),
            Err(e) => format!("{}: {e}", t.title),
        };
        self.status = self.player.poll();
        self.seen_end = self.status.ended;
        self.now_cover = library::cover(&t.path, 96);
        // The art for MPRIS, as a file the panel can read.
        if let Some(old) = self.art_file.take() {
            let _ = std::fs::remove_file(old);
        }
        if let Some((b, ext)) = library::cover_bytes(&t.path) {
            let f = ipc::path("iskra-player").with_file_name(format!("iskra-player-art-{}.{ext}", self.queue[self.qpos]));
            if std::fs::write(&f, b).is_ok() {
                self.art_file = Some(f);
            }
        }
        let title = format!("{} — {} — {}", t.title, t.artist, tr("Iskra Player"));
        self.set_title(title)
    }

    fn set_title(&mut self, t: String) -> Task<Msg> {
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(t, id),
            None => Task::none(),
        }
    }

    fn step(&mut self, by: isize, auto: bool) -> Task<Msg> {
        if self.queue.is_empty() {
            return Task::none();
        }
        if auto && self.repeat == Repeat::One {
            return self.load(true);
        }
        let n = self.queue.len() as isize;
        let next = self.qpos as isize + by;
        if next < 0 || next >= n {
            if self.repeat == Repeat::Off && auto {
                self.player.stop();
                self.status = self.player.poll();
                return Task::none();
            }
            self.qpos = next.rem_euclid(n) as usize;
        } else {
            self.qpos = next as usize;
        }
        self.load(true)
    }

    fn toggle(&mut self, on: Option<bool>) -> Task<Msg> {
        if self.current().is_none() {
            let all: Vec<usize> = self.found();
            return self.play(all, 0);
        }
        if self.status.dur == 0. && !self.status.playing && on != Some(false) {
            return self.load(true); // after a stop
        }
        let on = on.unwrap_or(!self.status.playing);
        if let Err(e) = self.player.set_playing(on) {
            self.note = e;
        }
        self.status = self.player.poll();
        Task::none()
    }

    fn seek(&mut self, s: f64) {
        if let Err(e) = self.player.seek(s.clamp(0., self.status.dur.max(0.))) {
            self.note = e;
        }
        self.status = self.player.poll();
    }

    fn covers_task(&mut self) -> Task<Msg> {
        if self.covers_busy {
            return Task::none();
        }
        let want: Vec<(String, PathBuf)> =
            self.albums().into_iter().filter(|a| !self.covers.contains_key(&a.0)).map(|a| (a.0, self.lib[a.4].path.clone())).take(48).collect();
        if want.is_empty() {
            return Task::none();
        }
        self.covers_busy = true;
        cosmic::task::stream(cosmic::iced::stream::channel(4, move |mut tx: cosmic::iced::futures::channel::mpsc::Sender<Msg>| async move {
            use cosmic::iced::futures::SinkExt;
            for (k, p) in want {
                let h = ipc::blocking(move || library::cover(&p, 160)).await;
                let _ = tx.send(Msg::Cover(k, h)).await;
            }
            let _ = tx.send(Msg::CoversDone).await;
        }))
    }

    fn rescan(&mut self) -> Task<Msg> {
        self.scanning = true;
        cosmic::task::future(async { Msg::Scanned(ipc::blocking(|| library::scan(&music_dir())).await) })
    }

    /// Adds files from outside the library; returns their ids.
    fn ids_for(&mut self, files: &[PathBuf]) -> Vec<usize> {
        files
            .iter()
            .filter(|p| p.is_file())
            .map(|p| match self.lib.iter().position(|t| t.path == *p) {
                Some(i) => i,
                None => {
                    self.lib.push(library::read(p));
                    self.lib.len() - 1
                }
            })
            .collect()
    }

    fn track_json(&self, i: usize) -> Value {
        let t = &self.lib[i];
        json!({"id": i, "title": t.title, "artist": t.artist, "album": t.album, "album_artist": t.album_artist, "track": t.no, "year": t.year, "seconds": t.secs, "path": t.path})
    }

    fn state(&self) -> Value {
        json!({
            "playing": self.status.playing,
            "track": self.queue.get(self.qpos).map(|i| self.track_json(*i)),
            "position": (self.status.pos * 10.).round() / 10.,
            "duration": (self.status.dur * 10.).round() / 10.,
            "volume": (self.player.volume() * 100.).round(),
            "shuffle": self.shuffle,
            "repeat": format!("{:?}", self.repeat).to_lowercase(),
            "queue_position": self.qpos,
            "queue_length": self.queue.len(),
            "library_tracks": self.lib.len(),
            "scanning": self.scanning,
            "view": format!("{:?}", self.view),
            "note": self.note,
        })
    }

    fn reply(&self, r: ipc::Req) {
        r.reply(if self.note.is_empty() { Ok(self.state()) } else { Err(self.note.clone()) });
    }

    /// Track ids an agent's player_play names.
    fn agent_ids(&mut self, r: &ipc::Req) -> Option<(Vec<usize>, usize)> {
        if let Some(p) = r.str("path") {
            let p = ipc::expand(p);
            let files: Vec<PathBuf> = if p.is_dir() { library::scan(&p).into_iter().map(|t| t.path).collect() } else { vec![p] };
            return Some((self.ids_for(&files), 0));
        }
        if let Some(ids) = r.params.get("ids").and_then(Value::as_array) {
            return Some((ids.iter().filter_map(Value::as_u64).map(|i| i as usize).filter(|i| *i < self.lib.len()).collect(), 0));
        }
        if let Some(i) = r.num("id").map(|i| i as usize) {
            // The whole album from that track, as a click in the list does.
            let album = self.lib.get(i).map(|t| self.album(&t.album_key())).unwrap_or_default();
            let start = album.iter().position(|x| *x == i).unwrap_or(0);
            return Some((album, start));
        }
        if let Some(a) = r.str("album").map(str::to_lowercase) {
            let key = self.lib.iter().find(|t| t.album.to_lowercase().contains(&a)).map(Track::album_key);
            return Some((key.map(|k| self.album(&k)).unwrap_or_default(), 0));
        }
        if let Some(a) = r.str("artist").map(str::to_lowercase) {
            let name = self.lib.iter().find(|t| t.artist.to_lowercase().contains(&a) || t.album_artist.to_lowercase().contains(&a)).map(|t| t.artist.clone());
            return Some((name.map(|n| self.artist(&n)).unwrap_or_default(), 0));
        }
        if let Some(q) = r.str("query") {
            let saved = std::mem::replace(&mut self.search, q.into());
            let v = self.found();
            self.search = saved;
            return Some((v, 0));
        }
        None
    }

    fn agent(&mut self, r: ipc::Req) -> Task<Msg> {
        self.note.clear();
        let t = match r.tool.as_str() {
            "player_state" => Task::none(),
            "player_library" => {
                let saved = std::mem::replace(&mut self.search, r.str("query").unwrap_or("").into());
                let limit = r.num("limit").unwrap_or(100.) as usize;
                let v: Vec<Value> = self.found().into_iter().take(limit).map(|i| self.track_json(i)).collect();
                self.search = saved;
                r.reply(Ok(json!({"tracks": v, "total": self.lib.len(), "scanning": self.scanning})));
                return Task::none();
            }
            "player_albums" => {
                let saved = std::mem::replace(&mut self.search, r.str("query").unwrap_or("").into());
                let v: Vec<Value> =
                    self.albums().iter().map(|(k, a, by, y, _)| json!({"album": a, "artist": by, "year": y, "tracks": self.album(k).len()})).collect();
                self.search = saved;
                r.reply(Ok(json!(v)));
                return Task::none();
            }
            "player_play" => match self.agent_ids(&r) {
                None => self.toggle(Some(true)),
                Some((ids, _)) if ids.is_empty() => {
                    r.reply(Err("nothing in the library matches".into()));
                    return Task::none();
                }
                Some((ids, start)) => self.play(ids, start),
            },
            "player_pause" => self.toggle(Some(false)),
            "player_toggle" => self.toggle(None),
            "player_stop" => self.mpris(mpris::Cmd::Stop),
            "player_next" => self.step(1, false),
            "player_prev" => self.step(-1, false),
            "player_seek" => {
                match r.num("seconds") {
                    Some(s) => self.seek(s),
                    None => self.note = tr("missing seconds").into(),
                }
                Task::none()
            }
            "player_volume" => {
                if let Some(v) = r.num("percent") {
                    self.player.set_volume((v / 100.) as f32);
                }
                Task::none()
            }
            "player_shuffle" => {
                if r.flag("on").unwrap_or(!self.shuffle) != self.shuffle {
                    let _ = self.update(Msg::Shuffle);
                }
                Task::none()
            }
            "player_repeat" => {
                self.repeat = match r.str("mode") {
                    Some("all") => Repeat::All,
                    Some("one") => Repeat::One,
                    _ => Repeat::Off,
                };
                Task::none()
            }
            "player_queue" => {
                let v: Vec<Value> = self.queue.iter().map(|i| self.track_json(*i)).collect();
                r.reply(Ok(json!({"position": self.qpos, "tracks": v})));
                return Task::none();
            }
            "player_enqueue" => {
                let ids: Vec<usize> = match r.str("path") {
                    Some(p) => self.ids_for(&[ipc::expand(p)]),
                    None => r.num("id").map(|i| i as usize).filter(|i| *i < self.lib.len()).into_iter().collect(),
                };
                if ids.is_empty() {
                    self.note = tr("no such track").into();
                }
                let next = r.flag("next").unwrap_or(false);
                for (n, i) in ids.into_iter().enumerate() {
                    if next && !self.queue.is_empty() {
                        self.queue.insert(self.qpos + 1 + n, i);
                    } else {
                        self.queue.push(i);
                    }
                }
                Task::none()
            }
            "player_dequeue" => match r.num("index") {
                Some(i) => self.update(Msg::Dequeue(i as usize)),
                None => Task::none(),
            },
            "player_rescan" => self.rescan(),
            "player_play_mood" => {
                let mood = r.str("mood").unwrap_or("calm").to_string();
                if let Some(old) = self.ai_req.replace(r) {
                    old.reply(Err("replaced by a newer AI request".into()));
                }
                return self.mix(mood);
            }
            "player_show" => {
                if let Some(q) = r.str("search") {
                    self.search = q.into();
                }
                let v = match (r.str("view"), r.str("album"), r.str("artist")) {
                    (_, Some(a), _) => {
                        let a = a.to_lowercase();
                        self.lib.iter().find(|t| t.album.to_lowercase().contains(&a)).map(|t| View::Album(t.album_key()))
                    }
                    (_, _, Some(a)) => Some(View::Artist(a.to_string())),
                    (Some("artists"), ..) => Some(View::Artists),
                    (Some("tracks" | "songs"), ..) => Some(View::Tracks),
                    (Some("queue"), ..) => Some(View::Queue),
                    _ => Some(View::Albums),
                };
                match v {
                    Some(v) => self.update(Msg::Show(v)),
                    None => {
                        self.note = tr("no such album").into();
                        Task::none()
                    }
                }
            }
            t => {
                let e = format!("unknown tool {t}");
                r.reply(Err(e));
                return Task::none();
            }
        };
        self.reply(r);
        t
    }

    fn mpris(&mut self, c: mpris::Cmd) -> Task<Msg> {
        use mpris::Cmd as C;
        match c {
            C::Ready(conn) => self.mpris = Some(conn),
            C::Play => return self.toggle(Some(true)),
            C::Pause => return self.toggle(Some(false)),
            C::PlayPause => return self.toggle(None),
            C::Stop => {
                self.player.stop();
                self.status = self.player.poll();
            }
            C::Next => return self.step(1, false),
            C::Prev => return self.step(-1, false),
            C::Seek(d) => self.seek(self.status.pos + d),
            C::SetPosition(p) => self.seek(p),
            C::Volume(v) => self.player.set_volume(v as f32),
            C::Shuffle(on) => {
                if on != self.shuffle {
                    return self.update(Msg::Shuffle);
                }
            }
            C::Loop(l) => {
                self.repeat = match l.as_str() {
                    "Track" => Repeat::One,
                    "Playlist" => Repeat::All,
                    _ => Repeat::Off,
                }
            }
            C::Open(uri) => {
                let p = PathBuf::from(uri.trim_start_matches("file://"));
                let ids = self.ids_for(&[p]);
                return self.play(ids, 0);
            }
            C::Quit => std::process::exit(0),
        }
        Task::none()
    }

    /// Brings MPRIS up to date; signals go out for what changed.
    fn publish(&mut self) -> Task<Msg> {
        let t = self.current();
        let new = mpris::State {
            status: if self.status.playing {
                "Playing"
            } else if self.status.dur > 0. {
                "Paused"
            } else {
                "Stopped"
            },
            id: self.queue.get(self.qpos).copied().unwrap_or(0),
            title: t.map(|t| t.title.clone()).unwrap_or_default(),
            artist: t.map(|t| t.artist.clone()).unwrap_or_default(),
            album: t.map(|t| t.album.clone()).unwrap_or_default(),
            length: self.status.dur,
            art: self.art_file.as_ref().map(|p| format!("file://{}", p.display())),
            pos: self.status.pos,
            volume: self.player.volume() as f64,
            shuffle: self.shuffle,
            loop_status: match self.repeat {
                Repeat::Off => "None",
                Repeat::All => "Playlist",
                Repeat::One => "Track",
            },
            has_track: t.is_some() && self.status.dur > 0.,
        };
        let mut cmp = self.published.clone();
        cmp.pos = new.pos;
        let jumped = (new.pos - self.published.pos).abs() > 2.;
        let old = std::mem::replace(&mut self.published, new.clone());
        *mpris::state().lock().unwrap() = new.clone();
        match &self.mpris {
            Some(c) if cmp != new || jumped => {
                let c = c.clone();
                cosmic::task::future(async move {
                    mpris::changed(c, old, new).await;
                    Msg::Published
                })
            }
            _ => Task::none(),
        }
    }

    // ---- view pieces ----

    /// A 44 px song row: number (or the playing mark), title, artist, album, length, add/remove.
    fn song<'a>(&'a self, i: usize, label: String, playing: bool, show_album: bool, side: Element<'a, Msg>, msg: Msg) -> Element<'a, Msg> {
        let t = &self.lib[i];
        let c = |s: &str, k: u16| widget::container(text(s.to_string()).size(14)).width(Length::FillPortion(k));
        let no: Element<Msg> = if playing { style::icon(style::PLAY).size(16).into() } else { style::meta(label).into() };
        let mut row = Row::new().spacing(12).align_y(Alignment::Center).push(widget::container(no).width(Length::Fixed(28.))).push(c(&t.title, 4)).push(c(&t.artist, 3));
        if show_album {
            row = row.push(c(&t.album, 3));
        }
        row = row.push(style::meta(time(t.secs))).push(side);
        style::row(row, playing, Some(msg)).into()
    }

    fn track_list(&self, ids: Vec<usize>, show_album: bool) -> Element<'_, Msg> {
        let mut col = Col::new().spacing(2);
        // ponytail: long lists are cut at 500 rows; the search narrows them.
        for n in 0..ids.len().min(500) {
            let i = ids[n];
            let t = &self.lib[i];
            let playing = self.queue.get(self.qpos) == Some(&i) && self.status.dur > 0.;
            let no = if t.no > 0 { t.no.to_string() } else { String::new() };
            let add = style::tool(style::PLUS, "", tr("Add to queue"), Kind::Quiet, Some(Msg::Enqueue(i)));
            col = col.push(self.song(i, no, playing, show_album, add, Msg::Play(ids.clone(), n)));
        }
        if ids.len() > 500 {
            col = col.push(style::meta(trf("{} more — search to narrow the list", &[&(ids.len() - 500).to_string()])));
        }
        col.into()
    }

    fn cover_img(&self, h: Option<&Handle>, size: f32, radius: f32) -> Element<'_, Msg> {
        match h {
            Some(h) => widget::container(widget::image(h.clone()).content_fit(ContentFit::Cover).width(size).height(size).border_radius([radius; 4]))
                .width(size)
                .height(size)
                .clip(true)
                .into(),
            None => widget::container(style::icon(style::MUSIC).size((size / 3.).clamp(16., 48.) as u16))
                .center(Length::Fixed(size))
                .class(style::surface(style::SURFACE_3, radius, Some(style::LINE)))
                .into(),
        }
    }

    fn album_grid(&self) -> Element<'_, Msg> {
        let albums = self.albums();
        cosmic::iced::widget::responsive(move |s: Size| {
            let per = if s.width >= 760. { 5 } else { ((s.width / 180.) as usize).max(1) };
            let w = ((s.width - 48. - 20. * (per as f32 - 1.)) / per as f32).floor().max(80.);
            let mut col = Col::new().spacing(24).push(style::title(trf("Albums · {}", &[&albums.len().to_string()])));
            for chunk in albums.chunks(per) {
                let mut row = Row::new().spacing(20);
                for (k, a, by, _, _) in chunk {
                    let card = Col::new()
                        .spacing(4)
                        .width(Length::Fixed(w))
                        .push(self.cover_img(self.covers.get(k).and_then(Option::as_ref), w, 12.))
                        .push(widget::Space::new().height(4))
                        .push(text(a.to_string()).size(14).font(style::BOLD))
                        .push(style::meta(by.to_string()));
                    row = row.push(button::custom(card).class(style::class(Kind::Row, 14.)).padding(0).on_press(Msg::Show(View::Album(k.clone()))));
                }
                col = col.push(row);
            }
            widget::scrollable(col.padding(24)).id(widget::Id::new("albums")).height(Length::Fill).into()
        })
        .into()
    }

    fn header_line<'a>(&'a self, title: String, sub: String, ids: Vec<usize>, cover: Option<&'a Handle>) -> Element<'a, Msg> {
        Row::new()
            .spacing(20)
            .align_y(Alignment::Center)
            .push(self.cover_img(cover, 136., 12.))
            .push(
                Col::new().spacing(8).push(text(title).size(28).font(style::HEADING)).push(style::meta(sub)).push(
                    Row::new()
                        .spacing(8)
                        .push(style::tool(style::PLAY, tr("Play"), "", Kind::Primary, Some(Msg::Play(ids, 0))))
                        .push(style::tool(style::BACK, tr("Albums"), "", Kind::Quiet, Some(Msg::Show(View::Albums)))),
                ),
            )
            .into()
    }

    /// The library nav on the left: search, the views, AI.
    fn nav(&self) -> Element<'_, Msg> {
        let item = |svg: &'static str, l: &'static str, v: View, on: bool| -> Element<'_, Msg> {
            let row = Row::new().spacing(12).align_y(Alignment::Center).push(style::icon(svg)).push(text(l).size(14));
            style::row(row, on, Some(Msg::Show(v))).into()
        };
        let q = if self.queue.is_empty() { tr("Queue").to_string() } else { trf("Queue · {}", &[&self.queue.len().to_string()]) };
        let mut c = Col::new()
            .spacing(4)
            .padding([16, 12])
            .push(widget::search_input(tr("Search music"), &self.search).on_input(Msg::Search).on_clear(Msg::Search(String::new())).width(Length::Fill))
            .push(widget::Space::new().height(12))
            .push(item(style::DISC, tr("Albums"), View::Albums, matches!(self.view, View::Albums | View::Album(_))))
            .push(item(style::USER, tr("Artists"), View::Artists, matches!(self.view, View::Artists | View::Artist(_))))
            .push(item(style::MUSIC, tr("Songs"), View::Tracks, self.view == View::Tracks));
        let row = Row::new().spacing(12).align_y(Alignment::Center).push(style::icon(style::QUEUE)).push(text(q).size(14));
        c = c.push(style::row(row, self.view == View::Queue, Some(Msg::Show(View::Queue))));
        c = c
            .push(widget::Space::new().height(Length::Fill))
            .push(style::chip(tr("Play something calm"), Kind::Ai, (!self.lib.is_empty() && !matches!(self.ai, Some(ai::State::Asking(_)))).then_some(Msg::Ai("calm"))))
            .push(widget::Space::new().height(8))
            .push(ai::view(self.ai.as_ref()))
            .push(widget::Space::new().height(8))
            .push(style::tool(style::REFRESH, tr("Scan ~/Music"), tr("Read ~/Music again"), Kind::Quiet, (!self.scanning).then_some(Msg::Rescan)));
        widget::container(c).width(Length::Fixed(220.)).height(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)).into()
    }

    /// The 84 px now-playing bar.
    fn now_playing(&self) -> Element<'_, Msg> {
        let t = self.current();
        let info = Col::new()
            .width(Length::Fixed(200.))
            .spacing(2)
            .push(text(t.map(|t| t.title.clone()).unwrap_or_else(|| tr("Nothing playing").into())).size(14).font(style::BOLD))
            .push(style::meta(t.map(|t| t.artist.clone()).unwrap_or_default()));
        let tb = |svg: &'static str, tip: &'static str, m: Msg, on: bool| style::tool(svg, "", tip, if on { Kind::On } else { Kind::Quiet }, Some(m));
        let play = button::custom(widget::container(style::icon(if self.status.playing { style::PAUSE } else { style::PLAY }).size(20)).center(Length::Fixed(44.)))
            .padding(0)
            .width(44)
            .height(44)
            .class(style::class(Kind::Primary, 999.))
            .on_press(Msg::PlayPause);
        let controls = Row::new()
            .spacing(4)
            .align_y(Alignment::Center)
            .push(tb(style::SHUFFLE, tr("Shuffle"), Msg::Shuffle, self.shuffle))
            .push(tb(style::SKIP_BACK, tr("Previous"), Msg::Prev, false))
            .push(cosmic::widget::tooltip(play, text(if self.status.playing { tr("Pause (Space)") } else { tr("Play (Space)") }).size(12), cosmic::widget::tooltip::Position::Top))
            .push(tb(style::SKIP_FORWARD, tr("Next"), Msg::Next, false))
            .push(tb(
                if self.repeat == Repeat::One { style::REPEAT_ONE } else { style::REPEAT },
                match self.repeat {
                    Repeat::Off => tr("Repeat: off"),
                    Repeat::All => tr("Repeat: all"),
                    Repeat::One => tr("Repeat: one"),
                },
                Msg::Repeat,
                self.repeat != Repeat::Off,
            ));
        let pos = self.seeking.unwrap_or(self.status.pos);
        let dur = self.status.dur.max(0.01);
        let seek = Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(style::meta(time(pos as u32)))
            .push(widget::slider(0.0..=dur, pos.min(dur), Msg::SeekDrag).on_release(Msg::SeekDone).width(Length::Fill))
            .push(style::meta(time(self.status.dur as u32)));
        let vol = Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(style::icon(if self.player.volume() == 0. { style::MUTED } else { style::VOLUME }))
            .push(widget::slider(0.0..=1.0, self.player.volume() as f64, Msg::Volume).step(0.01).width(Length::Fixed(110.)));
        let bar = Row::new()
            .spacing(20)
            .align_y(Alignment::Center)
            .padding([0, 20])
            .height(84)
            .push(self.cover_img(self.now_cover.as_ref(), 56., 8.))
            .push(info)
            .push(controls)
            .push(seek)
            .push(vol);
        let mut col = Col::new().push(style::hairline(false)).push(bar);
        if !self.note.is_empty() {
            col = col.push(widget::container(style::meta(self.note.as_str())).padding([0, 20, 8, 20]));
        }
        widget::container(col).width(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)).into()
    }

    /// Asks the AI for songs of a mood from the library, then plays them (AiDone).
    fn mix(&mut self, mood: String) -> Task<Msg> {
        if self.lib.is_empty() {
            let e = tr("The music library is empty.").to_string();
            self.ai = Some(ai::State::Failed(tr("Play something calm"), e.clone()));
            if let Some(q) = self.ai_req.take() {
                q.reply(Err(e));
            }
            return Task::none();
        }
        self.ai = Some(ai::State::Asking(tr("Play something calm")));
        // ponytail: the first 3000 tracks; a bigger library needs a search first.
        let list: String = self
            .lib
            .iter()
            .enumerate()
            .take(3000)
            .map(|(i, t)| format!("{i}\t{}\t{}\t{}\t{}\n", t.title, t.artist, t.album, t.year.map(|y| y.to_string()).unwrap_or_default()))
            .collect();
        let mut prompt = format!(
            "Below is a music library, one track per line: id, title, artist, album, year. Pick 12 to 25 {mood} songs that flow well \
             together, in play order, using only ids from the list. Answer only JSON: {{\"ids\": [ids], \"why\": \"one short sentence\"}}."
        );
        if i18n::polish() {
            prompt += " Write \"why\" in Polish.";
        }
        cosmic::task::future(async move { Msg::AiDone(ipc::blocking(move || ai::ask(&prompt, Some(&list), &[], true)).await) })
    }
}

impl cosmic::Application for App {
    type Executor = executor::Default;
    type Flags = Vec<PathBuf>;
    type Message = Msg;
    const APP_ID: &'static str = "org.iskra.Player";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, files: Vec<PathBuf>) -> (Self, Task<Msg>) {
        let mut app = App {
            core,
            lib: vec![],
            scanning: true,
            covers: HashMap::new(),
            covers_busy: false,
            now_cover: None,
            view: View::Albums,
            search: String::new(),
            queue: vec![],
            qpos: 0,
            shuffle: false,
            repeat: Repeat::Off,
            player: audio::Player::new(),
            status: Default::default(),
            seeking: None,
            seen_end: 0,
            mpris: None,
            published: Default::default(),
            art_file: None,
            note: String::new(),
            pending: files,
            ai: None,
            ai_req: None,
        };
        let t = Task::batch([app.set_title(tr("Iskra Player").into()), app.rescan()]);
        (app, t)
    }

    fn subscription(&self) -> Subscription<Msg> {
        use cosmic::iced::event::{self, Event, Status};
        use cosmic::iced::keyboard::Event as K;
        Subscription::batch([
            ipc::serve("iskra-player").map(Msg::Agent),
            mpris::serve().map(Msg::Mpris),
            cosmic::iced::time::every(Duration::from_millis(250)).map(|_| Msg::Tick),
            event::listen_with(|e, status, _| match e {
                Event::Keyboard(K::KeyPressed { key, modifiers, .. }) if status == Status::Ignored => Some(Msg::Key(key, modifiers)),
                _ => None,
            }),
        ])
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Agent(r) => return self.agent(r),
            Msg::Mpris(c) => return self.mpris(c),
            Msg::Scanned(lib) => {
                let current = self.current().map(|t| t.path.clone());
                let queued: Vec<PathBuf> = self.queue.iter().map(|i| self.lib[*i].path.clone()).collect();
                self.lib = lib;
                self.scanning = false;
                self.covers.clear();
                // Keep the queue (by file) across a rescan.
                self.queue = self.ids_for(&queued);
                self.qpos = current.and_then(|c| self.queue.iter().position(|i| self.lib[*i].path == c)).unwrap_or(0);
                let mut t = vec![self.covers_task()];
                let pending = std::mem::take(&mut self.pending);
                if !pending.is_empty() {
                    let ids = self.ids_for(&pending);
                    t.push(self.play(ids, 0));
                }
                return Task::batch(t);
            }
            Msg::Rescan => return self.rescan(),
            Msg::Cover(k, h) => {
                self.covers.insert(k, h);
            }
            Msg::CoversDone => {
                self.covers_busy = false;
                return self.covers_task();
            }
            Msg::Show(v) => self.view = v,
            Msg::Search(s) => {
                self.search = s;
                if matches!(self.view, View::Album(_) | View::Artist(_)) {
                    self.view = View::Albums;
                }
                return self.covers_task();
            }
            Msg::Play(ids, start) => return self.play(ids, start),
            Msg::PlayPause => return self.toggle(None),
            Msg::Next => return self.step(1, false),
            Msg::Prev => {
                if self.status.pos > 3. {
                    self.seek(0.);
                    return Task::none();
                }
                return self.step(-1, false);
            }
            Msg::SeekDrag(s) => self.seeking = Some(s),
            Msg::SeekDone => {
                if let Some(s) = self.seeking.take() {
                    self.seek(s);
                }
            }
            Msg::Volume(v) => self.player.set_volume(v as f32),
            Msg::Shuffle => {
                self.shuffle = !self.shuffle;
                if self.shuffle && self.queue.len() > 1 {
                    let mut rest = self.queue.split_off(self.qpos + 1);
                    shuffle(&mut rest);
                    self.queue.extend(rest);
                }
            }
            Msg::Repeat => {
                self.repeat = match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                }
            }
            Msg::Enqueue(i) => {
                self.queue.push(i);
                self.note = trf("Added {} to the queue", &[&self.lib[i].title]);
            }
            Msg::Dequeue(i) => {
                if i == self.qpos {
                    self.note = tr("That track is playing; skip it instead").into();
                } else if i < self.queue.len() {
                    self.queue.remove(i);
                    if i < self.qpos {
                        self.qpos -= 1;
                    }
                }
            }
            Msg::Tick => {
                self.status = self.player.poll();
                if self.status.ended != self.seen_end {
                    self.seen_end = self.status.ended;
                    let t = self.step(1, true);
                    return Task::batch([t, self.publish()]);
                }
                return self.publish();
            }
            Msg::Ai(_) => return self.mix("calm".into()),
            Msg::AiDone(r) => {
                let label = tr("Play something calm");
                let res = r.and_then(|a| {
                    let ids: Vec<usize> = a.json["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_u64()).map(|v| v as usize).filter(|i| *i < self.lib.len()).collect();
                    if ids.is_empty() { Err(tr("The AI found nothing that fits.").to_string()) } else { Ok((ids, a.json["why"].as_str().unwrap_or_default().to_string())) }
                });
                let t = match &res {
                    Ok((ids, why)) => {
                        self.ai = Some(ai::State::Done(label, format!("{}. {why}", i18n::songs(ids.len()))));
                        self.update(Msg::Play(ids.clone(), 0))
                    }
                    Err(e) => {
                        self.ai = Some(ai::State::Failed(label, e.clone()));
                        Task::none()
                    }
                };
                if let Some(q) = self.ai_req.take() {
                    q.reply(res.map(|(ids, why)| json!({"queued": ids.len(), "why": why, "state": self.state()})));
                }
                return t;
            }
            Msg::Published => {}
            Msg::Key(key, m) => {
                let ctrl = m.control() || m.logo();
                let msg = match key.as_ref() {
                    Key::Character(" ") => Msg::PlayPause,
                    Key::Named(Named::ArrowRight) if ctrl => Msg::Next,
                    Key::Named(Named::ArrowLeft) if ctrl => Msg::Prev,
                    Key::Named(Named::ArrowRight) => Msg::SeekDrag(self.status.pos + 10.),
                    Key::Named(Named::ArrowLeft) => Msg::SeekDrag(self.status.pos - 10.),
                    Key::Named(Named::MediaPlayPause) => Msg::PlayPause,
                    Key::Named(Named::MediaTrackNext) => Msg::Next,
                    Key::Named(Named::MediaTrackPrevious) => Msg::Prev,
                    _ => return Task::none(),
                };
                let seek = matches!(msg, Msg::SeekDrag(_));
                let t = self.update(msg);
                return if seek { self.update(Msg::SeekDone) } else { t };
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let content: Element<Msg> = if self.lib.is_empty() {
            let msg = if self.scanning {
                tr("Reading your music…").to_string()
            } else {
                trf("No music yet. Put songs (MP3, FLAC, M4A, Ogg, WAV) in {}.", &[&music_dir().display().to_string()])
            };
            widget::container(Col::new().spacing(16).align_x(Alignment::Center).push(style::icon(style::MUSIC).size(56)).push(style::body(msg))).center(Length::Fill).into()
        } else {
            let body: Element<Msg> = match &self.view {
                View::Albums => self.album_grid(),
                View::Album(k) => {
                    let ids = self.album(k);
                    match ids.first().map(|i| &self.lib[*i]) {
                        None => style::body(tr("No such album")).into(),
                        Some(first) => {
                            let secs: u32 = ids.iter().map(|i| self.lib[*i].secs).sum();
                            let sub = format!(
                                "{}{} · {} · {}",
                                first.album_artist,
                                first.year.map(|y| format!(" · {y}")).unwrap_or_default(),
                                i18n::songs(ids.len()),
                                time(secs)
                            );
                            Col::new()
                                .spacing(24)
                                .push(self.header_line(first.album.clone(), sub, ids.clone(), self.covers.get(k).and_then(Option::as_ref)))
                                .push(self.track_list(ids, false))
                                .into()
                        }
                    }
                }
                View::Artists => {
                    let mut col = Col::new().spacing(2).push(style::title(tr("Artists"))).push(widget::Space::new().height(12));
                    for a in self.artists() {
                        let n = self.artist(a).len();
                        let row = Row::new()
                            .spacing(12)
                            .align_y(Alignment::Center)
                            .push(style::icon(style::USER))
                            .push(widget::container(text(a.to_string()).size(14)).width(Length::Fill))
                            .push(style::meta(i18n::songs(n)));
                        col = col.push(style::row(row, false, Some(Msg::Show(View::Artist(a.to_string())))));
                    }
                    col.into()
                }
                View::Artist(a) => {
                    let ids = self.artist(a);
                    let sub = i18n::songs(ids.len());
                    Col::new().spacing(24).push(self.header_line(a.clone(), sub, ids.clone(), None)).push(self.track_list(ids, true)).into()
                }
                View::Tracks => Col::new().spacing(12).push(style::title(tr("Songs"))).push(self.track_list(self.found(), true)).into(),
                View::Queue => {
                    let mut col = Col::new().spacing(2).push(style::title(tr("Queue"))).push(widget::Space::new().height(12));
                    if self.queue.is_empty() {
                        col = col.push(style::meta(tr("The queue is empty. Play an album, or add songs with +.")));
                    }
                    for (n, i) in self.queue.iter().enumerate() {
                        let rm = style::tool(style::MINUS, "", tr("Remove from the queue"), Kind::Quiet, Some(Msg::Dequeue(n)));
                        col = col.push(self.song(*i, (n + 1).to_string(), n == self.qpos, false, rm, Msg::Play(self.queue.clone(), n)));
                    }
                    col.into()
                }
            };
            if self.view == View::Albums {
                body
            } else {
                widget::scrollable(widget::container(body).padding(24).width(Length::Fill)).id(widget::Id::new("list")).height(Length::Fill).into()
            }
        };
        let main = Row::new().push(self.nav()).push(style::hairline(true)).push(widget::container(content).width(Length::Fill).height(Length::Fill).class(style::surface(style::SURFACE_1, 0., None)));
        Col::new().push(main).push(self.now_playing()).into()
    }
}
