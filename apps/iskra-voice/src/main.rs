//! iskra-voice: speak, and the text is typed where the cursor is. Whisper runs here, on the CPU
//! (candle, pure Rust); nothing leaves the computer. The model is downloaded once.
//!
//!   iskra-voice toggle           start listening; again (or a pause in speech) types what was said
//!   iskra-voice listen           listen until a pause, print the text (the AI agent's dictate tool)
//!   iskra-voice file x.wav       print what a recording says
//!   iskra-voice fetch            download the model now
//! Options: --model small|turbo|base, --lang pl (else detected), --seconds N (most to listen),
//! --keep-fillers ("hm", "yyy" and the like are left out unless this is given), --full (pad to 30 s).

mod clean;
mod whisper;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use whisper::Error;

const RATE: usize = 16000;
/// 30 ms of audio, the unit the listener decides on.
const CHUNK: usize = 480;

#[derive(Clone)]
struct Options {
    model: String,
    lang: Option<String>,
    seconds: f32,
    keep_fillers: bool,
    full: bool,
}

fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options {
        model: std::env::var("ISKRA_VOICE_MODEL").unwrap_or_else(|_| "small".into()),
        lang: None,
        seconds: 30.0,
        keep_fillers: false,
        full: false,
    };
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--model" => opts.model = it.next().cloned().unwrap_or_default(),
            "--lang" => opts.lang = it.next().cloned().filter(|l| l != "auto"),
            "--seconds" => opts.seconds = it.next().and_then(|s| s.parse().ok()).unwrap_or(30.0),
            "--keep-fillers" => opts.keep_fillers = true,
            "--full" => opts.full = true,
            _ => rest.push(a.clone()),
        }
    }
    let result = match rest.first().map(String::as_str) {
        Some("toggle") => toggle(&opts),
        Some("listen") => listen(&opts, Duration::from_millis(1200)).and_then(|pcm| hear(&opts, &pcm)).map(|t| println!("{t}")),
        Some("file") => rest.get(1).ok_or("iskra-voice file <x.wav>".into()).and_then(|f| read_wav(f)).and_then(|pcm| hear(&opts, &pcm)).map(|t| println!("{t}")),
        Some("fetch") => whisper::fetch(&opts.model).map(|d| println!("{}", d.display())),
        _ => {
            eprintln!("usage: iskra-voice toggle|listen|file <x.wav>|fetch [--model small|turbo|base] [--lang pl] [--seconds N] [--keep-fillers] [--full]");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("iskra-voice: {e}");
        std::process::exit(1);
    }
}

/// The samples to text, 30 s at a time.
fn hear(opts: &Options, pcm: &[f32]) -> Result<String, Error> {
    if pcm.is_empty() {
        return Ok(String::new());
    }
    let mut model = whisper::Whisper::load(&whisper::fetch(&opts.model)?)?;
    let mut out = Vec::new();
    // ponytail: fixed 30 s windows; cutting at pauses would not split words on long dictation.
    for window in pcm.chunks(RATE * 30) {
        let heard = model.transcribe(window, opts.lang.as_deref(), opts.full)?;
        if heard.no_speech > 0.6 && rms(window) < 0.02 {
            continue; // noise, not words: what Whisper writes for it is made up
        }
        out.push(clean::clean(&heard.text, opts.keep_fillers));
    }
    Ok(out.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" "))
}

fn rms(s: &[f32]) -> f32 {
    (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt()
}

/// Records from the default microphone (PipeWire) until `pause` of quiet after speech, the
/// stop file, or `--seconds`. Returns the speech with a little quiet before it.
fn listen(opts: &Options, pause: Duration) -> Result<Vec<f32>, Error> {
    let stop = runtime().join("iskra-voice.stop");
    let _ = std::fs::remove_file(&stop);
    let mut rec = Command::new("pw-record")
        // Raw: to stdout it would otherwise write Sun .au, big-endian.
        .args(["--raw", "--rate", "16000", "--channels", "1", "--format", "s16", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("pw-record (PipeWire): {e}"))?;
    let mut input = rec.stdout.take().unwrap();
    let mut pcm: Vec<f32> = Vec::new();
    let mut buf = [0u8; CHUNK * 2];
    // Counted in chunks of audio, not by the clock: PipeWire may hand the audio over in bursts.
    let (mut floor, mut loud_run, mut speech_at, mut last_loud) = (0f32, 0, None::<usize>, 0usize);
    let (pause, most) = ((pause.as_millis() / 30) as usize, (opts.seconds * 1000.0 / 30.0) as usize);
    let result: Result<(), Error> = loop {
        if let Err(e) = input.read_exact(&mut buf) {
            break Err(format!("the microphone stopped: {e}").into());
        }
        let chunk: Vec<f32> = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let level = rms(&chunk);
        pcm.extend_from_slice(&chunk);
        let n = pcm.len() / CHUNK;
        // The first 300 ms tell how loud the room is.
        if n <= 10 {
            floor += level / 10.0;
            continue;
        }
        let loud = level > (floor * 3.0).max(0.01);
        loud_run = if loud { loud_run + 1 } else { 0 };
        if loud {
            last_loud = n;
        }
        if speech_at.is_none() && loud_run >= 3 {
            speech_at = Some(n.saturating_sub(13)); // with 300 ms before it
        }
        let why = if stop.exists() {
            "stopped"
        } else if n >= most {
            "time limit"
        } else if speech_at.is_some() && n - last_loud >= pause {
            "pause"
        } else {
            continue;
        };
        if std::env::var_os("ISKRA_VOICE_DEBUG").is_some() {
            eprintln!("iskra-voice: {why} after {:.1} s, room {floor:.4}, speech from {:?} s", n as f32 * 0.03, speech_at.map(|s| s as f32 * 0.03));
        }
        break Ok(());
    };
    let _ = rec.kill();
    let _ = rec.wait();
    let _ = std::fs::remove_file(&stop);
    result?;
    Ok(match speech_at {
        Some(at) => pcm.split_off(at * CHUNK),
        None => Vec::new(), // nothing was said
    })
}

/// The shortcut (Super+H): starts listening, or ends the listening that runs. The text is typed
/// into the focused window, with a space after it so that the next dictation follows on.
fn toggle(opts: &Options) -> Result<(), Error> {
    let pidfile = runtime().join("iskra-voice.pid");
    if let Ok(pid) = std::fs::read_to_string(&pidfile) {
        let alive = std::fs::read(format!("/proc/{}/cmdline", pid.trim())).is_ok_and(|c| String::from_utf8_lossy(&c).contains("iskra-voice"));
        if alive {
            std::fs::write(runtime().join("iskra-voice.stop"), "")?;
            return Ok(());
        }
    }
    std::fs::write(&pidfile, std::process::id().to_string())?;
    let mut opts = opts.clone();
    opts.seconds = opts.seconds.max(120.0);
    let text = listen(&opts, Duration::from_millis(2500)).and_then(|pcm| hear(&opts, &pcm));
    let _ = std::fs::remove_file(&pidfile);
    let text = text?;
    if !text.is_empty() {
        type_text(&format!("{text} "))?;
    }
    Ok(())
}

fn type_text(text: &str) -> Result<(), Error> {
    let mut conn = UnixStream::connect(runtime().join("iskra-agent.sock")).map_err(|e| format!("iskra-agent daemon: {e}"))?;
    let req = serde_json::json!({"tool": "type_text", "params": {"text": text}});
    conn.write_all(format!("{req}\n").as_bytes())?;
    let mut line = String::new();
    BufReader::new(conn).read_line(&mut line)?;
    let reply: serde_json::Value = serde_json::from_str(&line)?;
    match reply.get("error") {
        Some(e) => Err(e.to_string().into()),
        None => Ok(()),
    }
}

/// A PCM WAV file as 16 kHz mono samples.
fn read_wav(path: &str) -> Result<Vec<f32>, Error> {
    let data = std::fs::read(path)?;
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut channels, mut rate, mut bits, mut pos) = (0usize, 0usize, 0u16, 12);
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let len = u32::from_le_bytes(data[pos + 4..pos + 8].try_into()?) as usize;
        let body = &data[pos + 8..(pos + 8 + len).min(data.len())];
        if id == b"fmt " {
            channels = u16::from_le_bytes([body[2], body[3]]) as usize;
            rate = u32::from_le_bytes(body[4..8].try_into()?) as usize;
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            if bits != 16 || channels == 0 {
                return Err(format!("only 16-bit PCM WAV ({bits} bits here)").into());
            }
            let frames: Vec<f32> = body
                .chunks_exact(2 * channels)
                .map(|f| f.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32).sum::<f32>() / (channels as f32 * 32768.0))
                .collect();
            // ponytail: linear resampling; fine for speech.
            let n = frames.len() * RATE / rate;
            return Ok((0..n)
                .map(|i| {
                    let x = i as f64 * rate as f64 / RATE as f64;
                    let (k, f) = (x as usize, (x.fract()) as f32);
                    let a = frames[k.min(frames.len() - 1)];
                    let b = frames[(k + 1).min(frames.len() - 1)];
                    a + (b - a) * f
                })
                .collect());
        }
        pos += 8 + len + (len & 1);
    }
    Err("no audio in the WAV file".into())
}
