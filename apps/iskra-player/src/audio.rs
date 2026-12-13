//! Playback: symphonia decodes, a PulseAudio-protocol stream (pure Rust, served by
//! pipewire-pulse) plays. No C audio library.

use crate::i18n::{self, tr, trf};
use cosmic::iced::futures::executor::block_on;
use pulseaudio::protocol::{self, ChannelMap, SampleFormat, SampleSpec};
use pulseaudio::{AsPlaybackSource, Client, PlaybackStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// Server-side buffer we aim for: small, so pause, seek and the position feel immediate.
const BUFFER_SECS: f64 = 0.2;

struct Dec {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    channels: usize,
    /// Decoded, interleaved, not yet handed to the server.
    pending: Vec<f32>,
    /// Seconds where `fed` started counting, and frames handed over since.
    base: f64,
    fed: u64,
    volume: f32,
    eof: bool,
    /// When the last sample was handed over, and whether the end was reported.
    finished: Option<std::time::Instant>,
    reported: bool,
}

impl Dec {
    fn open(path: &Path) -> Result<(Dec, f64), String> {
        let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut hint = Hint::new();
        if let Some(e) = path.extension() {
            hint.with_extension(&e.to_string_lossy());
        }
        let probed = symphonia::default::get_probe()
            .format(&hint, MediaSourceStream::new(Box::new(f), Default::default()), &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| trf("cannot read: {}", &[&e.to_string()]))?;
        let reader = probed.format;
        let t = reader.default_track().ok_or(tr("no audio track"))?;
        let p = &t.codec_params;
        let rate = p.sample_rate.ok_or(tr("unknown sample rate"))?;
        let dur = match (p.n_frames, p.time_base) {
            (Some(n), Some(tb)) => {
                let t = tb.calc_time(n);
                t.seconds as f64 + t.frac
            }
            (Some(n), None) => n as f64 / rate as f64,
            _ => 0.,
        };
        let channels = p.channels.map(|c| c.count()).unwrap_or(2).clamp(1, 2);
        let decoder = symphonia::default::get_codecs().make(p, &DecoderOptions::default()).map_err(|e| trf("unsupported codec: {}", &[&e.to_string()]))?;
        let track = t.id;
        Ok((Dec { reader, decoder, track, rate, channels, pending: vec![], base: 0., fed: 0, volume: 1., eof: false, finished: None, reported: false }, dur))
    }

    /// Decodes the next packet into `pending`; false at the end.
    fn more(&mut self) -> bool {
        loop {
            let packet = match self.reader.next_packet() {
                Ok(p) => p,
                Err(_) => return false, // end of stream (or a broken file: stop there)
            };
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    let spec = *buf.spec();
                    let n = spec.channels.count();
                    let mut sb = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
                    sb.copy_interleaved_ref(buf);
                    // ponytail: more than two channels are cut to the first two, not downmixed.
                    for frame in sb.samples().chunks(n) {
                        self.pending.extend(frame.iter().take(self.channels).map(|s| s * self.volume));
                        if n < self.channels {
                            self.pending.push(frame[0] * self.volume);
                        }
                    }
                    return true;
                }
                Err(symphonia::core::errors::Error::DecodeError(_)) => continue, // skip a bad frame
                Err(_) => return false,
            }
        }
    }

    /// The server asks for bytes; 0 ends the stream.
    fn fill(&mut self, out: &mut [u8]) -> usize {
        let want = out.len() / 4 / self.channels * self.channels;
        while self.pending.len() < want && !self.eof {
            self.eof = !self.more();
        }
        let n = want.min(self.pending.len());
        for (i, s) in self.pending.drain(..n).enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&s.to_le_bytes());
        }
        self.fed += (n / self.channels) as u64;
        if n == 0 && self.eof {
            self.finished.get_or_insert_with(std::time::Instant::now);
        }
        n * 4
    }

    fn pos(&self) -> f64 {
        (self.base + self.fed as f64 / self.rate as f64 - BUFFER_SECS).max(self.base)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub pos: f64,
    pub dur: f64,
    pub playing: bool,
    /// Bumped each time a track plays to its end.
    pub ended: u64,
}

pub struct Player {
    client: Option<Client>,
    stream: Option<PlaybackStream>,
    dec: Option<Arc<Mutex<Dec>>>,
    pub status: Arc<Mutex<Status>>,
    volume: f32,
}

impl Player {
    pub fn new() -> Self {
        Player { client: None, stream: None, dec: None, status: Default::default(), volume: 1. }
    }

    fn client(&mut self) -> Result<&Client, String> {
        if self.client.is_none() {
            // pipewire-pulse wants a 256-byte cookie but keeps none on disk (and does not check it).
            let sock = pulseaudio::socket_path_from_env().ok_or(tr("no sound server (pipewire-pulse) found"))?;
            let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok()).unwrap_or_else(|| vec![0; 256]);
            let conn = std::os::unix::net::UnixStream::connect(sock).map_err(|e| trf("sound server: {}", &[&e.to_string()]))?;
            self.client = Some(Client::new_unix(if i18n::polish() { c"Iskra Odtwarzacz" } else { c"Iskra Player" }, conn, Some(cookie)).map_err(|e| trf("sound server: {}", &[&format!("{e:?}")]))?);
        }
        Ok(self.client.as_ref().unwrap())
    }

    pub fn load(&mut self, path: &Path, play: bool) -> Result<(), String> {
        let (mut d, dur) = Dec::open(path)?;
        d.volume = self.volume;
        self.dec = Some(Arc::new(Mutex::new(d)));
        let ended = self.status.lock().unwrap().ended;
        *self.status.lock().unwrap() = Status { pos: 0., dur, playing: false, ended };
        self.start(play)
    }

    /// A new server stream from where the decoder is (on load and on seek).
    fn start(&mut self, play: bool) -> Result<(), String> {
        self.stop_stream();
        let Some(dec) = self.dec.clone() else { return Ok(()) };
        let (rate, ch) = {
            let d = dec.lock().unwrap();
            (d.rate, d.channels as u8)
        };
        let bytes = (rate as f64 * ch as f64 * 4. * BUFFER_SECS) as u32;
        let params = protocol::PlaybackStreamParams {
            sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: ch, sample_rate: rate },
            channel_map: if ch == 1 { ChannelMap::mono() } else { ChannelMap::stereo() },
            cvolume: Some(protocol::ChannelVolume::norm(ch)),
            sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
            buffer_attr: protocol::stream::BufferAttr {
                max_length: u32::MAX,
                target_length: bytes,
                pre_buffering: u32::MAX,
                minimum_request_length: u32::MAX,
                fragment_size: u32::MAX,
            },
            flags: protocol::stream::StreamFlags { start_corked: !play, adjust_latency: true, ..Default::default() },
            ..Default::default()
        };
        let d2 = dec.clone();
        let source = move |buf: &mut [u8]| d2.lock().unwrap().fill(buf);
        let client = self.client()?;
        let stream = block_on(client.create_playback_stream(params, source.as_playback_source())).map_err(|e| trf("sound: {}", &[&format!("{e:?}")]))?;
        self.stream = Some(stream);
        self.status.lock().unwrap().playing = play;
        Ok(())
    }

    /// ponytail: one server connection per stream. The crate's reactor wedged when a deleted and a
    /// new stream shared one; a connection costs a few milliseconds.
    fn stop_stream(&mut self) {
        if let Some(s) = self.stream.take() {
            let _ = block_on(s.delete());
        }
        self.client = None;
    }

    pub fn stop(&mut self) {
        self.stop_stream();
        self.dec = None;
        let ended = self.status.lock().unwrap().ended;
        *self.status.lock().unwrap() = Status { ended, ..Default::default() };
    }

    pub fn set_playing(&mut self, on: bool) -> Result<(), String> {
        let ended = self.dec.as_ref().is_some_and(|d| {
            let d = d.lock().unwrap();
            d.eof && d.pending.is_empty()
        });
        if on && ended {
            return self.seek(0.).and_then(|_| self.set_playing(true));
        }
        if let Some(s) = &self.stream {
            if on { block_on(s.uncork()) } else { block_on(s.cork()) }.map_err(|e| trf("sound: {}", &[&format!("{e:?}")]))?;
            self.status.lock().unwrap().playing = on;
        }
        Ok(())
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        let Some(dec) = self.dec.clone() else { return Ok(()) };
        {
            let mut d = dec.lock().unwrap();
            let track = d.track;
            let to = SeekTo::Time { time: Time::new(secs.max(0.) as u64, secs.max(0.).fract()), track_id: Some(track) };
            let got = d.reader.seek(SeekMode::Accurate, to).map_err(|e| trf("seek: {}", &[&e.to_string()]))?;
            d.decoder.reset();
            d.pending.clear();
            d.eof = false;
            d.finished = None;
            d.reported = false;
            d.fed = 0;
            d.base = got.actual_ts as f64 / d.rate as f64;
            if let Some(tb) = d.reader.tracks().iter().find(|t| t.id == track).and_then(|t| t.codec_params.time_base) {
                let t = tb.calc_time(got.actual_ts);
                d.base = t.seconds as f64 + t.frac;
            }
        }
        let playing = self.status.lock().unwrap().playing;
        self.start(playing)
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0., 1.);
        if let Some(d) = &self.dec {
            d.lock().unwrap().volume = self.volume;
        }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// The status, with the position brought up to date.
    pub fn poll(&self) -> Status {
        let mut st = self.status.lock().unwrap();
        if let Some(d) = &self.dec {
            let mut d = d.lock().unwrap();
            st.pos = d.pos().min(if st.dur > 0. { st.dur } else { f64::MAX });
            // The end: the server has played what it was given.
            if !d.reported && d.finished.is_some_and(|t| t.elapsed().as_secs_f64() > BUFFER_SECS + 0.1) {
                d.reported = true;
                st.playing = false;
                st.ended += 1;
            }
        }
        st.clone()
    }
}
