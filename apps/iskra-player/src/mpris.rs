//! MPRIS on the session bus (zbus, pure Rust): the panel, media keys and playerctl control the
//! player through it. org.mpris.MediaPlayer2.iskra_player at /org/mpris/MediaPlayer2.

use cosmic::iced::futures::channel::mpsc::{self, Sender, UnboundedSender};
use cosmic::iced::futures::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

const PATH: &str = "/org/mpris/MediaPlayer2";

#[derive(Clone, Debug)]
pub enum Cmd {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Prev,
    /// Relative, in seconds.
    Seek(f64),
    SetPosition(f64),
    Volume(f64),
    Shuffle(bool),
    Loop(String),
    Open(String),
    Quit,
    Ready(zbus::Connection),
}

/// What the bus sees; the app updates it and then calls `changed`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub status: &'static str,
    pub id: usize,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub length: f64,
    pub art: Option<String>,
    pub pos: f64,
    pub volume: f64,
    pub shuffle: bool,
    pub loop_status: &'static str,
    pub has_track: bool,
}

pub fn state() -> &'static Arc<Mutex<State>> {
    static S: OnceLock<Arc<Mutex<State>>> = OnceLock::new();
    S.get_or_init(|| Arc::new(Mutex::new(State { status: "Stopped", loop_status: "None", volume: 1., ..Default::default() })))
}

struct Root(UnboundedSender<Cmd>);

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) {
        let _ = self.0.unbounded_send(Cmd::Quit);
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        crate::i18n::tr("Iskra Player")
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "org.iskra.Player"
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["file".into()]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        ["audio/mpeg", "audio/flac", "audio/mp4", "audio/aac", "audio/ogg", "audio/x-vorbis+ogg", "audio/wav", "audio/x-wav"].map(String::from).to_vec()
    }
}

struct Player(UnboundedSender<Cmd>);

impl Player {
    fn send(&self, c: Cmd) {
        let _ = self.0.unbounded_send(c);
    }
    fn st(&self) -> State {
        state().lock().unwrap().clone()
    }
}

fn ov<'a>(v: impl Into<Value<'a>>) -> OwnedValue {
    v.into().try_to_owned().expect("plain value")
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        self.send(Cmd::Next)
    }
    fn previous(&self) {
        self.send(Cmd::Prev)
    }
    fn pause(&self) {
        self.send(Cmd::Pause)
    }
    fn play_pause(&self) {
        self.send(Cmd::PlayPause)
    }
    fn stop(&self) {
        self.send(Cmd::Stop)
    }
    fn play(&self) {
        self.send(Cmd::Play)
    }
    fn seek(&self, offset: i64) {
        self.send(Cmd::Seek(offset as f64 / 1e6))
    }
    fn set_position(&self, _track_id: ObjectPath<'_>, position: i64) {
        self.send(Cmd::SetPosition(position as f64 / 1e6))
    }
    fn open_uri(&self, uri: String) {
        self.send(Cmd::Open(uri))
    }
    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.st().status.into()
    }
    #[zbus(property)]
    fn loop_status(&self) -> String {
        self.st().loop_status.into()
    }
    #[zbus(property)]
    fn set_loop_status(&mut self, v: String) {
        self.send(Cmd::Loop(v))
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.
    }
    #[zbus(property)]
    fn set_rate(&mut self, _v: f64) {}
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.st().shuffle
    }
    #[zbus(property)]
    fn set_shuffle(&mut self, v: bool) {
        self.send(Cmd::Shuffle(v))
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.st().volume
    }
    #[zbus(property)]
    fn set_volume(&mut self, v: f64) {
        self.send(Cmd::Volume(v))
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        (self.st().pos * 1e6) as i64
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let s = self.st();
        let mut m = HashMap::new();
        let id = if s.has_track { format!("/org/iskra/Player/track/{}", s.id) } else { "/org/mpris/MediaPlayer2/TrackList/NoTrack".into() };
        m.insert("mpris:trackid".into(), ov(ObjectPath::try_from(id).expect("track path")));
        if s.has_track {
            m.insert("mpris:length".into(), ov((s.length * 1e6) as i64));
            m.insert("xesam:title".into(), ov(s.title.as_str()));
            m.insert("xesam:artist".into(), ov(vec![s.artist.as_str()]));
            m.insert("xesam:album".into(), ov(s.album.as_str()));
            if let Some(a) = &s.art {
                m.insert("mpris:artUrl".into(), ov(a.as_str()));
            }
        }
        m
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.st().has_track
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

/// The bus service, as a subscription of commands (the first one hands over the connection).
pub fn serve() -> cosmic::iced::Subscription<Cmd> {
    cosmic::iced::Subscription::run(|| {
        cosmic::iced::stream::channel(16, |mut out: Sender<Cmd>| async move {
            let (tx, mut rx) = mpsc::unbounded();
            let conn = async {
                zbus::connection::Builder::session()?
                    .name("org.mpris.MediaPlayer2.iskra_player")?
                    .serve_at(PATH, Root(tx.clone()))?
                    .serve_at(PATH, Player(tx))?
                    .build()
                    .await
            };
            match conn.await {
                Ok(c) => {
                    let _ = out.send(Cmd::Ready(c)).await;
                    while let Some(c) = rx.next().await {
                        let _ = out.send(c).await;
                    }
                }
                Err(e) => eprintln!("iskra-player: MPRIS: {e}"),
            }
            std::future::pending::<()>().await
        })
    })
}

/// Tells the bus what changed since `old`.
pub async fn changed(conn: zbus::Connection, old: State, new: State) {
    let Ok(i) = conn.object_server().interface::<_, Player>(PATH).await else { return };
    let e = i.signal_emitter();
    let p = i.get().await;
    if old.status != new.status {
        let _ = p.playback_status_changed(e).await;
    }
    if (old.id, old.has_track, &old.title, &old.art) != (new.id, new.has_track, &new.title, &new.art) {
        let _ = p.metadata_changed(e).await;
        let _ = p.can_seek_changed(e).await;
    }
    if old.volume != new.volume {
        let _ = p.volume_changed(e).await;
    }
    if old.shuffle != new.shuffle {
        let _ = p.shuffle_changed(e).await;
    }
    if old.loop_status != new.loop_status {
        let _ = p.loop_status_changed(e).await;
    }
    // A jump (seek), not the clock running.
    if (new.pos - old.pos).abs() > 2. && old.id == new.id {
        let _ = Player::seeked(e, (new.pos * 1e6) as i64).await;
    }
}
