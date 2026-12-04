//! OpenAI's Whisper on the CPU with candle (pure Rust), adapted from candle's whisper example
//! (MIT/Apache-2.0; the mel filter banks are its melfilters*.bytes). Greedy decoding, no
//! timestamps; the spoken language is detected unless given.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use candle_core::{DType, Device, IndexOp, Tensor};
use candle_nn::ops::softmax;
use candle_nn::VarBuilder;
use candle_transformers::models::whisper::{self as m, audio, Config};
use tokenizers::Tokenizer;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// The models it can use: (name, Hugging Face repository, download size in MB).
pub const MODELS: [(&str, &str, u32); 3] = [
    ("small", "openai/whisper-small", 970),
    ("turbo", "openai/whisper-large-v3-turbo", 1620),
    ("base", "openai/whisper-base", 290),
];

pub struct Whisper {
    model: m::model::Whisper,
    config: Config,
    tokenizer: Tokenizer,
    filters: Vec<f32>,
    suppress: Tensor,
    sot: u32,
    transcribe: u32,
    no_timestamps: u32,
    eot: u32,
    no_speech: u32,
    /// The language tokens, <|en|> .. <|su|>: in Whisper's vocabulary right after <|startoftranscript|>.
    languages: std::ops::Range<u32>,
}

pub struct Heard {
    pub text: String,
    /// Whisper's own estimate that there was no speech at all.
    pub no_speech: f64,
}

fn dir(model: &str) -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
    });
    base.join("iskra/whisper").join(model)
}

/// The model's files, downloaded once from Hugging Face.
pub fn fetch(model: &str) -> Result<PathBuf, Error> {
    let (_, repo, mb) = MODELS.iter().find(|(n, ..)| *n == model).ok_or(format!("unknown model {model}"))?;
    let dir = dir(model);
    std::fs::create_dir_all(&dir)?;
    for file in ["config.json", "tokenizer.json", "model.safetensors"] {
        let path = dir.join(file);
        if path.exists() {
            continue;
        }
        if file == "model.safetensors" {
            eprintln!("iskra-voice: downloading the {model} model from huggingface.co/{repo} ({mb} MB), once");
        }
        let url = format!("https://huggingface.co/{repo}/resolve/main/{file}");
        let mut response = ureq::get(&url).call()?;
        let part = path.with_extension("part");
        let mut out = std::fs::File::create(&part)?;
        let mut body = response.body_mut().with_config().limit(u64::MAX).reader();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
        }
        out.sync_all()?;
        std::fs::rename(part, path)?;
    }
    Ok(dir)
}

fn token(t: &Tokenizer, s: &str) -> Result<u32, Error> {
    t.token_to_id(s).ok_or_else(|| format!("no token {s}").into())
}

impl Whisper {
    pub fn load(dir: &Path) -> Result<Self, Error> {
        let device = Device::Cpu;
        let config: Config = serde_json::from_str(&std::fs::read_to_string(dir.join("config.json"))?)?;
        let tokenizer = Tokenizer::from_file(dir.join("tokenizer.json"))?;
        let vb = unsafe { VarBuilder::from_mmaped_safetensors(&[dir.join("model.safetensors")], m::DTYPE, &device)? };
        let model = m::model::Whisper::load(&vb, config.clone())?;
        let bytes: &[u8] = match config.num_mel_bins {
            80 => include_bytes!("melfilters.bytes"),
            128 => include_bytes!("melfilters128.bytes"),
            n => return Err(format!("no mel filters for {n} bins").into()),
        };
        let filters = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let suppress: Vec<f32> = (0..config.vocab_size as u32)
            .map(|i| if config.suppress_tokens.contains(&i) { f32::NEG_INFINITY } else { 0.0 })
            .collect();
        let sot = token(&tokenizer, m::SOT_TOKEN)?;
        let translate = token(&tokenizer, m::TRANSLATE_TOKEN)?;
        Ok(Whisper {
            suppress: Tensor::new(suppress.as_slice(), &device)?,
            sot,
            transcribe: token(&tokenizer, m::TRANSCRIBE_TOKEN)?,
            no_timestamps: token(&tokenizer, m::NO_TIMESTAMPS_TOKEN)?,
            eot: token(&tokenizer, m::EOT_TOKEN)?,
            no_speech: m::NO_SPEECH_TOKENS.iter().find_map(|t| tokenizer.token_to_id(t)).ok_or("no <|nospeech|> token")?,
            languages: sot + 1..translate,
            model,
            config,
            tokenizer,
            filters,
        })
    }

    /// 16 kHz mono samples, at most 30 s: what was said. `full` pads to 30 s as Whisper was
    /// trained; otherwise only the audio there is (plus a second) goes through the encoder.
    pub fn transcribe(&mut self, pcm: &[f32], language: Option<&str>, full: bool) -> Result<Heard, Error> {
        let t0 = Instant::now();
        let mel = audio::pcm_to_mel(&self.config, pcm, &self.filters);
        let bins = self.config.num_mel_bins;
        let all = mel.len() / bins;
        let frames = if full { m::N_FRAMES } else { (pcm.len() / m::HOP_LENGTH + 100).next_multiple_of(2) }.min(all).min(m::N_FRAMES);
        let mel = Tensor::from_vec(mel, (1, bins, all), &Device::Cpu)?.narrow(2, 0, frames)?;
        // candle reads the thread count at each matrix product: all cores for the encoder's large
        // ones; one for the decoder's small ones, where waking threads costs more than it saves
        // (350 ms a token against 80 ms on a 6-core VM).
        let threads = std::env::var("RAYON_NUM_THREADS").ok();
        match &threads {
            Some(n) => std::env::set_var("RAYON_NUM_THREADS", n),
            None => std::env::remove_var("RAYON_NUM_THREADS"),
        }
        let features = self.model.encoder.forward(&mel, true)?;
        let encoded = t0.elapsed();
        std::env::set_var("RAYON_NUM_THREADS", "1");

        // The first step: is there speech, and in which language.
        let first = self.step(&[self.sot], &features, true)?;
        let no_speech = softmax(&first, 0)?.i(self.no_speech as usize)?.to_scalar::<f32>()? as f64;
        let lang = match language {
            Some(l) => token(&self.tokenizer, &format!("<|{l}|>"))?,
            None => {
                let ids: Vec<u32> = self.languages.clone().collect();
                let scores: Vec<f32> = first.index_select(&Tensor::new(ids.as_slice(), &Device::Cpu)?, 0)?.to_vec1()?;
                let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
                ids[best]
            }
        };
        let mut tokens = vec![self.sot, lang, self.transcribe, self.no_timestamps];
        let prompt = tokens.len();
        for i in 0..self.config.max_target_positions / 2 {
            let logits = self.step(&tokens, &features, i == 0)?.broadcast_add(&self.suppress)?;
            let logits: Vec<f32> = logits.to_vec1()?;
            let next = logits.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(self.eot, |(i, _)| i as u32);
            if next == self.eot {
                break;
            }
            tokens.push(next);
            // Saying the same words again (a known Whisper failure, worst in large-v3): drop the
            // repeat and stop. At least 4 tokens, so that "no, no" stays.
            let said = &tokens[prompt..];
            let n = said.len();
            if let Some(p) = (4..=n / 2).find(|&p| said[n - p..] == said[n - 2 * p..n - p]) {
                tokens.truncate(tokens.len() - p);
                break;
            }
        }
        match threads {
            Some(n) => std::env::set_var("RAYON_NUM_THREADS", n),
            None => std::env::remove_var("RAYON_NUM_THREADS"),
        }
        let text = self.tokenizer.decode(&tokens[prompt..], true)?;
        let language = self.tokenizer.id_to_token(lang).unwrap_or_default().trim_matches(['<', '|', '>']).to_string();
        if std::env::var_os("ISKRA_VOICE_DEBUG").is_some() {
            eprintln!("iskra-voice: {frames} frames, encoder {:?}, all {:?}, {language}, no speech {no_speech:.2}", encoded, t0.elapsed());
        }
        Ok(Heard { text: text.trim().to_string(), no_speech })
    }

    /// The logits for the token after `tokens`.
    fn step(&mut self, tokens: &[u32], features: &Tensor, flush: bool) -> Result<Tensor, Error> {
        let t0 = Instant::now();
        let t = Tensor::new(tokens, &Device::Cpu)?.unsqueeze(0)?;
        let ys = self.model.decoder.forward(&t, features, flush)?;
        let t1 = t0.elapsed();
        let (_, len, _) = ys.dims3()?;
        let out = self.model.decoder.final_linear(&ys.i((..1, len - 1..))?)?.i(0)?.i(0)?.to_dtype(DType::F32)?;
        if std::env::var_os("ISKRA_VOICE_TRACE").is_some() {
            eprintln!("step {}: decoder {:?}, final {:?}", tokens.len(), t1, t0.elapsed() - t1);
        }
        Ok(out)
    }
}

