//! The music library: audio files under ~/Music with their tags (lofty) and cover art.

use crate::i18n::tr;
use cosmic::widget::image::Handle;
use lofty::prelude::*;
use std::path::{Path, PathBuf};

pub const EXTS: &[&str] = &["mp3", "flac", "m4a", "aac", "mp4", "alac", "ogg", "oga", "wav"];

#[derive(Clone, Debug)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub no: u32,
    pub disc: u32,
    pub year: Option<u32>,
    pub secs: u32,
}

impl Track {
    /// Albums are told apart by album artist and title.
    pub fn album_key(&self) -> String {
        format!("{}\u{1}{}", self.album_artist, self.album)
    }
}

pub fn is_audio(p: &Path) -> bool {
    p.extension().is_some_and(|e| EXTS.contains(&e.to_string_lossy().to_ascii_lowercase().as_str()))
}

pub fn read(path: &Path) -> Track {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut t = Track {
        path: path.into(),
        title: stem,
        artist: tr("Unknown artist").into(),
        album: path.parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| tr("Unknown album").into()),
        album_artist: String::new(),
        no: 0,
        disc: 0,
        year: None,
        secs: 0,
    };
    if let Ok(f) = lofty::read_from_path(path) {
        t.secs = f.properties().duration().as_secs() as u32;
        if let Some(tag) = f.primary_tag().or_else(|| f.first_tag()) {
            let s = |v: Option<std::borrow::Cow<'_, str>>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            t.title = s(tag.title()).unwrap_or(t.title);
            t.artist = s(tag.artist()).unwrap_or(t.artist);
            t.album = s(tag.album()).unwrap_or(t.album);
            t.album_artist = tag.get_string(&ItemKey::AlbumArtist).map(str::trim).unwrap_or_default().to_string();
            t.no = tag.track().unwrap_or(0);
            t.disc = tag.disk().unwrap_or(0);
            t.year = tag.year();
        }
    }
    if t.album_artist.is_empty() {
        t.album_artist = t.artist.clone();
    }
    t
}

/// Every audio file under `root`, in album order.
pub fn scan(root: &Path) -> Vec<Track> {
    let mut files = vec![];
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_dir() {
                dirs.push(p);
            } else if is_audio(&p) {
                files.push(p);
            }
        }
    }
    let mut v: Vec<Track> = files.iter().map(|p| read(p)).collect();
    v.sort_by(|a, b| {
        (a.album_artist.to_lowercase(), a.album.to_lowercase(), a.disc, a.no, a.title.to_lowercase())
            .cmp(&(b.album_artist.to_lowercase(), b.album.to_lowercase(), b.disc, b.no, b.title.to_lowercase()))
    });
    v
}

/// The embedded picture, or cover/folder.jpg/png next to the file: (bytes, extension).
pub fn cover_bytes(path: &Path) -> Option<(Vec<u8>, &'static str)> {
    if let Ok(f) = lofty::read_from_path(path)
        && let Some(p) = f.primary_tag().or_else(|| f.first_tag()).and_then(|t| t.pictures().first())
    {
        let ext = if p.data().starts_with(b"\x89PNG") { "png" } else { "jpg" };
        return Some((p.data().to_vec(), ext));
    }
    let dir = path.parent()?;
    for n in ["cover.jpg", "cover.png", "folder.jpg", "folder.png", "Cover.jpg", "Folder.jpg", "front.jpg", "AlbumArt.jpg"] {
        if let Ok(b) = std::fs::read(dir.join(n)) {
            return Some((b, if n.ends_with("png") { "png" } else { "jpg" }));
        }
    }
    None
}

/// A small cover for the grid (memory: about 64 KB each).
pub fn cover(path: &Path, size: u32) -> Option<Handle> {
    let (b, _) = cover_bytes(path)?;
    let i = image::load_from_memory(&b).ok()?.thumbnail(size, size).into_rgba8();
    Some(Handle::from_rgba(i.width(), i.height(), i.into_raw()))
}

pub fn time(s: u32) -> String {
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[test]
fn times() {
    assert_eq!(time(0), "0:00");
    assert_eq!(time(225), "3:45");
    assert_eq!(time(3725), "1:02:05");
}
