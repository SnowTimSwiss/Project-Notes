//! Ton: Aufnahmen abspielen (WebM/Opus aus dem MediaRecorder der alten Version, Ogg/Opus aus
//! dieser) und neue aufnehmen (Ogg/Opus, spielt auch in der Electron-Version).
//!
//! Alles in reinem Rust: opus-pure dekodiert und kodiert, WebM wird hier selbst zerlegt, cpal
//! spricht mit der Soundkarte.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
/// So viel dekodiert der Hintergrund-Thread im Voraus (Samples pro Kanal).
const AHEAD: usize = 48_000 / 2;
/// Nach einem Sprung erst so viele Pakete vorher dekodieren und verwerfen (Opus braucht Anlauf).
const PREROLL_PACKETS: usize = 4;

// ---------------------------------------------------------------------------------------------
// Datei lesen

/// Ein komprimiertes Tonpaket: im Speicher (Aufnahmen; eine Stunde sind ~20 MB) oder eine
/// Stelle in der Datei (Tonspur eines Videos).
pub enum Packet {
    Mem(Vec<u8>),
    At { offset: u64, size: u32 },
}

pub enum Codec {
    Opus,
    /// AAC mit seiner `AudioSpecificConfig`.
    Aac(Vec<u8>),
}

/// Eine Tonspur: Aufnahme oder Ton eines Videos.
pub struct Clip {
    pub codec: Codec,
    /// Kanäle nach dem Dekodieren (1 oder 2; Mehrkanalton wird auf Stereo gemischt).
    pub channels: usize,
    /// Samples pro Sekunde; alle Zeiten hier zählen damit.
    pub rate: u32,
    pub pre_skip: usize,
    /// (Start in Samples ohne Pre-Skip-Abzug, Paket)
    pub packets: Vec<(u64, Packet)>,
    /// Gesamtlänge in Samples (nach Pre-Skip). Reicht der Ton nicht so weit, folgt Stille.
    pub total: u64,
    /// Woher die Pakete `At` kommen.
    pub source: Option<crate::video::Source>,
}

impl Clip {
    pub fn duration(&self) -> f64 {
        self.total as f64 / self.rate as f64
    }
}

pub fn load_clip(path: &Path) -> Result<Clip, String> {
    let bytes = pn_core::lock::read(path).map_err(|e| e.to_string())?;
    let (channels, pre_skip, raw) = if bytes.starts_with(b"OggS") {
        read_ogg(&bytes)?
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        read_webm(&bytes)?
    } else {
        return Err("Unbekanntes Tonformat.".into());
    };
    let mut packets = Vec::with_capacity(raw.len());
    let mut t = 0u64;
    for p in raw {
        let n = opus_pure::packet::samples_48k(&p).unwrap_or(960) as u64;
        packets.push((t, Packet::Mem(p)));
        t += n;
    }
    if packets.is_empty() {
        return Err("Die Aufnahme ist leer.".into());
    }
    let total = t.saturating_sub(pre_skip as u64);
    Ok(Clip { codec: Codec::Opus, channels: channels.clamp(1, 2), rate: RATE, pre_skip, total, packets, source: None })
}

enum Dec {
    Opus(opus_pure::OpusDecoder),
    Aac(rusty_aac::AacDecoder),
}

/// Dekodiert die Pakete eines [`Clip`] zu verschachtelten Samples.
struct ClipDecoder {
    clip: Arc<Clip>,
    dec: Dec,
    reader: Option<crate::video::Reader>,
    out: Vec<f32>,
}

impl ClipDecoder {
    fn new(clip: Arc<Clip>) -> Option<ClipDecoder> {
        let dec = Self::decoder(&clip)?;
        let reader = match &clip.source {
            Some(s) => Some(s.open().ok()?),
            None => None,
        };
        Some(ClipDecoder { clip, dec, reader, out: Vec::new() })
    }

    fn decoder(clip: &Clip) -> Option<Dec> {
        Some(match &clip.codec {
            Codec::Opus => Dec::Opus(opus_pure::OpusDecoder::new(RATE as i32, clip.channels).ok()?),
            Codec::Aac(config) => Dec::Aac(rusty_aac::AacDecoder::with_config_bytes(config).ok()?),
        })
    }

    /// Vor einem Sprung: den Zustand der alten Stelle vergessen.
    fn reset(&mut self) {
        match &mut self.dec {
            Dec::Opus(d) => {
                let _ = d.reset_state();
            }
            Dec::Aac(_) => {
                if let Some(d) = Self::decoder(&self.clip) {
                    self.dec = d;
                }
            }
        }
    }

    /// Samples von Paket `i` (leer, wenn es unlesbar ist).
    fn decode(&mut self, i: usize) -> &[f32] {
        let ch = self.clip.channels;
        self.out.clear();
        let read;
        let data: &[u8] = match &self.clip.packets[i].1 {
            Packet::Mem(p) => p,
            Packet::At { offset, size } => {
                read = self.reader.as_mut().and_then(|r| r.read_at(*offset, *size as usize).ok()).unwrap_or_default();
                &read
            }
        };
        match &mut self.dec {
            Dec::Opus(d) => {
                self.out.resize(5760 * ch, 0.0);
                let n = d.decode(data, 5760, &mut self.out).unwrap_or(0);
                self.out.truncate(n * ch);
            }
            Dec::Aac(d) => {
                if let Ok(a) = d.decode(data, None) {
                    mix_down(&a.samples, a.channels as usize, ch, &mut self.out);
                }
            }
        }
        &self.out
    }
}

/// Auf `to` Kanäle (1 oder 2) mischen. Mehrkanalton kommt als vorne links, vorne rechts, Mitte,
/// Tiefton, dann die hinteren; Mitte und hintere zählen mit −3 dB auf beide bzw. ihre Seite.
fn mix_down(src: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    if from == to {
        out.extend_from_slice(src);
        return;
    }
    if from == 0 {
        return;
    }
    const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
    for f in src.chunks_exact(from) {
        let (l, r) = match from {
            1 => (f[0], f[0]),
            2 => (f[0], f[1]),
            _ => {
                let center = f[2] * SIDE;
                let (mut l, mut r) = (f[0] + center, f[1] + center);
                for (i, v) in f.iter().enumerate().skip(if from > 5 { 4 } else { 3 }) {
                    let left = (i % 2 == 0) == (from > 5);
                    *(if left { &mut l } else { &mut r }) += v * SIDE;
                }
                (l / 2.0, r / 2.0)
            }
        };
        if to == 1 {
            out.push((l + r) / 2.0);
        } else {
            out.extend([l, r]);
        }
    }
}

/// Lautstärkeverlauf für die Wellenform: `buckets` Werte zwischen 0 und 1. Damit auch
/// stundenlange Aufnahmen sofort da sind, wird je Balken nur eine kurze Stichprobe dekodiert
/// (ein paar Pakete nach Vorlauf), nicht die ganze Datei.
pub fn waveform(clip: Clip, buckets: usize) -> Vec<f32> {
    let clip = Arc::new(clip);
    let Some(mut dec) = ClipDecoder::new(clip.clone()) else { return Vec::new() };
    let n = clip.packets.len();
    let sample = 3usize;
    let mut levels = Vec::with_capacity(buckets);
    for b in 0..buckets {
        let at = (n * b + n / (2 * buckets)) / buckets.max(1);
        let from = at.saturating_sub(PREROLL_PACKETS);
        dec.reset();
        let (mut sum, mut count) = (0f64, 0usize);
        for i in from..(at + sample).min(n) {
            let out = dec.decode(i);
            if i >= at {
                sum += out.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
                count += out.len();
            }
        }
        levels.push(if count > 0 { (sum / count as f64).sqrt() as f32 } else { 0.0 });
    }
    // Auf den lautesten Balken normieren, mit etwas Kompression für leise Sprache.
    let max = levels.iter().cloned().fold(0.0f32, f32::max).max(1e-4);
    levels.iter().map(|v| (v / max).powf(0.6)).collect()
}

fn read_ogg(bytes: &[u8]) -> Result<(usize, usize, Vec<Vec<u8>>), String> {
    let mut r = opus_pure::OggOpusReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let head = r.head().clone();
    let mut out = Vec::new();
    while let Some(p) = r.read_packet().map_err(|e| e.to_string())? {
        if !p.data.is_empty() {
            out.push(p.data);
        }
    }
    Ok((head.channel_count as usize, head.pre_skip as usize, out))
}

/// EBML-Längenangabe (vint). None = unbekannte Länge (MediaRecorder schreibt live).
fn vint(b: &[u8], i: &mut usize, keep_marker: bool) -> Option<Option<u64>> {
    let first = *b.get(*i)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || *i + len > b.len() {
        return None;
    }
    let mut v = if keep_marker { first as u64 } else { (first as u64) & ((1u64 << (8 - len)) - 1) };
    let mut all_ones = v == ((1u64 << (8 - len)) - 1);
    for k in 1..len {
        let x = b[*i + k];
        all_ones &= x == 0xFF;
        v = (v << 8) | x as u64;
    }
    *i += len;
    Some(if !keep_marker && all_ones { None } else { Some(v) })
}

/// Zerlegt eine WebM-Datei, wie sie Chromiums MediaRecorder schreibt (auch mit unbekannten
/// Längen), in die Opus-Pakete der ersten Tonspur.
pub fn read_webm(b: &[u8]) -> Result<(usize, usize, Vec<Vec<u8>>), String> {
    const SEGMENT: u64 = 0x18538067;
    const CLUSTER: u64 = 0x1F43B675;
    const TRACKS: u64 = 0x1654AE6B;
    const TRACK_ENTRY: u64 = 0xAE;
    const TRACK_NUMBER: u64 = 0xD7;
    const CODEC_PRIVATE: u64 = 0x63A2;
    const AUDIO: u64 = 0xE1;
    const CHANNELS: u64 = 0x9F;
    const SIMPLE_BLOCK: u64 = 0xA3;
    const BLOCK_GROUP: u64 = 0xA0;
    const BLOCK: u64 = 0xA1;
    // In diese Elemente wird hineingelesen statt übersprungen.
    let container = |id: u64| matches!(id, SEGMENT | CLUSTER | TRACKS | TRACK_ENTRY | AUDIO | BLOCK_GROUP);

    let mut track: Option<u64> = None;
    let mut channels = 1usize;
    let mut pre_skip = 0usize;
    let mut packets = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let Some(Some(id)) = vint(b, &mut i, true) else { break };
        let Some(size) = vint(b, &mut i, false) else { break };
        if container(id) {
            continue; // Kinder folgen direkt
        }
        let Some(size) = size else { break };
        let end = (i + size as usize).min(b.len());
        let body = &b[i..end];
        match id {
            TRACK_NUMBER if track.is_none() => {
                track = Some(body.iter().fold(0u64, |a, x| (a << 8) | *x as u64));
            }
            CHANNELS => channels = body.iter().fold(0usize, |a, x| (a << 8) | *x as usize).max(1),
            CODEC_PRIVATE if body.starts_with(b"OpusHead") && body.len() >= 12 => {
                channels = body[9] as usize;
                pre_skip = u16::from_le_bytes([body[10], body[11]]) as usize;
            }
            SIMPLE_BLOCK | BLOCK => {
                let mut j = 0usize;
                if let Some(Some(tn)) = vint(body, &mut j, false) {
                    // Zeitstempel (2) + Flags (1); MediaRecorder nutzt kein Lacing.
                    let flags = body.get(j + 2).copied().unwrap_or(0);
                    let data = body.get(j + 3..).unwrap_or(&[]);
                    if track.map(|t| t == tn).unwrap_or(true) && flags & 0x06 == 0 && !data.is_empty() {
                        packets.push(data.to_vec());
                    }
                }
            }
            _ => {}
        }
        i = end;
    }
    Ok((channels, pre_skip, packets))
}

// ---------------------------------------------------------------------------------------------
// Abspielen

struct PlayShared {
    clip: Arc<Clip>,
    /// Dekodiert, verschachtelt in `clip.channels`, ab `buf_start` (48-kHz-Samples).
    buf: VecDeque<f32>,
    /// Position der Wiedergabe (48-kHz-Samples, nach Pre-Skip).
    pos: f64,
    playing: bool,
    seek: Option<u64>,
    ended: bool,
    /// Der Dekoder hat das letzte Paket geliefert.
    drained: bool,
    stop_thread: bool,
    /// Lautstärke 0–1 und stumm (der Lautsprecher-Knopf), wie bei <audio>.
    volume: f32,
    muted: bool,
    /// Wiedergabegeschwindigkeit (playbackRate); die Tonhöhe bleibt wie bei Chromium gleich.
    speed: f64,
}

/// Eine laufende (oder pausierte) Wiedergabe.
pub struct Player {
    pub key: String,
    shared: Arc<Mutex<PlayShared>>,
    stream: Option<cpal::Stream>,
    pub duration: f64,
}

impl Player {
    pub fn open(key: String, path: &Path) -> Result<Player, String> {
        Ok(Player::from_clip(key, load_clip(path)?))
    }

    pub fn from_clip(key: String, clip: Clip) -> Player {
        let clip = Arc::new(clip);
        let duration = clip.duration();
        let shared = Arc::new(Mutex::new(PlayShared { clip: clip.clone(), buf: VecDeque::new(), pos: 0.0, playing: false, seek: Some(0), ended: false, drained: false, stop_thread: false, volume: 1.0, muted: false, speed: 1.0 }));
        spawn_decoder(shared.clone());
        Player { key, shared, stream: None, duration }
    }

    pub fn position(&self) -> f64 {
        self.shared.lock().map(|s| s.pos / s.clip.rate as f64).unwrap_or(0.0)
    }

    pub fn is_playing(&self) -> bool {
        self.shared.lock().map(|s| s.playing).unwrap_or(false)
    }

    pub fn play(&mut self) -> Result<(), String> {
        {
            let mut s = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if s.ended {
                s.ended = false;
                s.seek = Some(0);
                s.pos = 0.0;
            }
            s.playing = true;
        }
        if self.stream.is_none() {
            self.stream = Some(open_output(self.shared.clone())?);
        }
        if let Some(st) = &self.stream {
            st.play().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn pause(&mut self) {
        if let Ok(mut s) = self.shared.lock() {
            s.playing = false;
        }
        if let Some(st) = &self.stream {
            let _ = st.pause();
        }
    }

    pub fn set_volume(&mut self, volume: f32, muted: bool) {
        if let Ok(mut s) = self.shared.lock() {
            s.volume = volume.clamp(0.0, 1.0);
            s.muted = muted;
        }
    }

    /// Neue Geschwindigkeit: ab der aktuellen Stelle neu dekodieren (der Puffer ist mit der alten
    /// Geschwindigkeit gedehnt).
    pub fn set_speed(&mut self, speed: f64) {
        if let Ok(mut s) = self.shared.lock() {
            if (s.speed - speed).abs() < 1e-9 {
                return;
            }
            s.speed = speed.clamp(0.25, 4.0);
            if !s.ended {
                let t = s.pos as u64;
                s.seek = Some(t);
                s.buf.clear();
            }
        }
    }

    pub fn seek(&mut self, secs: f64) {
        if let Ok(mut s) = self.shared.lock() {
            let t = (secs.clamp(0.0, self.duration) * s.clip.rate as f64) as u64;
            s.seek = Some(t);
            s.pos = t as f64;
            s.ended = false;
            s.buf.clear();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Ok(mut s) = self.shared.lock() {
            s.stop_thread = true;
        }
    }
}

fn spawn_decoder(shared: Arc<Mutex<PlayShared>>) {
    std::thread::spawn(move || {
        let clip = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clip.clone();
        let ch = clip.channels;
        let Some(mut dec) = ClipDecoder::new(clip.clone()) else { return };
        // Bis hierher reicht die Spur (Rohzeit, mit Pre-Skip); `cursor` ist schon geliefert.
        let end = clip.pre_skip as u64 + clip.total;
        let mut cursor = 0u64;
        let silence = vec![0f32; 1024 * ch];
        let mut next = 0usize; // nächstes Paket
        let mut discard = 0u64; // so viele Samples am Anfang verwerfen
        let mut stretch: Option<Stretch> = None;
        let mut flushed = false;
        let mut stretched: Vec<f32> = Vec::new();
        loop {
            let (seek, room, stop) = {
                let mut s = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (s.seek.take(), s.buf.len() < AHEAD * ch, s.stop_thread)
            };
            if stop {
                return;
            }
            if let Some(t) = seek {
                // Ziel in Rohzeit (mit Pre-Skip)
                let raw = t + clip.pre_skip as u64;
                let idx = clip.packets.partition_point(|(s, _)| *s <= raw).saturating_sub(1);
                let start = idx.saturating_sub(PREROLL_PACKETS);
                dec.reset();
                next = start;
                discard = raw.saturating_sub(clip.packets[start].0);
                cursor = raw;
                flushed = false;
                {
                    let mut s = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    s.buf.clear();
                    s.drained = false;
                    stretch = if (s.speed - 1.0).abs() > 1e-9 { Some(Stretch::new(ch, s.speed)) } else { None };
                }
                continue;
            }
            let done = next >= clip.packets.len() && cursor >= end;
            if done {
                // Den Rest aus der Zeitdehnung holen (Stille hinterher schiebt ihn hinaus).
                if let (Some(st), false) = (stretch.as_mut(), flushed) {
                    flushed = true;
                    st.push(&vec![0.0; (2 * STRETCH_HOP + STRETCH_SEEK) * ch]);
                    stretched.clear();
                    st.process(&mut stretched);
                    let mut s = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if s.seek.is_none() {
                        s.buf.extend(stretched.iter().copied());
                    }
                }
                shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drained = true;
            }
            if !room || done {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            let mut frames: &[f32];
            if next < clip.packets.len() {
                frames = dec.decode(next);
                next += 1;
                if discard > 0 {
                    let d = (discard as usize).min(frames.len() / ch);
                    discard -= d as u64;
                    frames = &frames[d * ch..];
                }
            } else {
                // Der Ton ist kürzer als das Bild: still weiterzählen.
                frames = &silence[..((end - cursor) as usize).min(1024) * ch];
            }
            cursor += (frames.len() / ch) as u64;
            if let Some(st) = stretch.as_mut() {
                st.push(frames);
                stretched.clear();
                st.process(&mut stretched);
                frames = &stretched;
            }
            let mut s = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if s.seek.is_none() {
                s.buf.extend(frames.iter().copied());
            }
        }
    });
}

fn open_output(shared: Arc<Mutex<PlayShared>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("Kein Lautsprecher gefunden.")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let fmt = config.sample_format();
    let cfg: cpal::StreamConfig = config.into();
    macro_rules! build {
        ($t:ty) => {
            build_output::<$t>(&device, &cfg, shared)
        };
    }
    match fmt {
        SampleFormat::F32 => build!(f32),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U8 => build!(u8),
        SampleFormat::F64 => build!(f64),
        f => Err(format!("Nicht unterstütztes Ausgabeformat {f}.")),
    }
}

fn build_output<T: SizedSample + FromSample<f32>>(device: &cpal::Device, cfg: &cpal::StreamConfig, shared: Arc<Mutex<PlayShared>>) -> Result<cpal::Stream, String> {
    let out_ch = cfg.channels as usize;
    let step = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clip.rate as f64 / cfg.sample_rate as f64;
    // Bruchteil zwischen zwei Quell-Samples (lineare Interpolation).
    let mut frac = 0f64;
    let stream = device
        .build_output_stream(
            *cfg,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let Ok(mut s) = shared.try_lock() else {
                    data.iter_mut().for_each(|x| *x = T::EQUILIBRIUM);
                    return;
                };
                let ch = s.clip.channels;
                let total = s.clip.total as f64;
                let gain = if s.muted { 0.0 } else { s.volume as f64 };
                let speed = s.speed;
                for frame in data.chunks_mut(out_ch) {
                    let avail = s.buf.len() / ch;
                    if !s.playing || avail < 2 {
                        frame.iter_mut().for_each(|x| *x = T::EQUILIBRIUM);
                        if s.playing && s.drained && s.seek.is_none() {
                            s.playing = false;
                            s.ended = true;
                            s.pos = total;
                        }
                        continue;
                    }
                    let a = |c: usize| s.buf[c.min(ch - 1)];
                    let bsm = |c: usize| s.buf[ch + c.min(ch - 1)];
                    for (c, x) in frame.iter_mut().enumerate() {
                        let v = if c < 2 { (a(c) as f64 * (1.0 - frac) + bsm(c) as f64 * frac) * gain } else { 0.0 };
                        *x = T::from_sample((v as f32).clamp(-1.0, 1.0));
                    }
                    frac += step;
                    while frac >= 1.0 {
                        frac -= 1.0;
                        for _ in 0..ch {
                            s.buf.pop_front();
                        }
                        // Im Puffer liegt gedehnter Ton: ein Sample davon ist `speed` Samples der Aufnahme.
                        s.pos = (s.pos + speed).min(total);
                    }
                }
            },
            |e| eprintln!("Wiedergabe: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    Ok(stream)
}

// ---------------------------------------------------------------------------------------------
// Zeitdehnung

/// Schritt der Ausgabe (Samples pro Kanal; 20 ms) und Suchbereich für die beste Fortsetzung.
const STRETCH_HOP: usize = 960;
const STRETCH_SEEK: usize = 240;
const STRETCH_CMP: usize = 480;

/// WSOLA: Ton schneller oder langsamer abspielen, ohne dass er höher oder tiefer klingt (so macht
/// es Chromium bei `playbackRate`). Fenster von 40 ms werden mit 20 ms Abstand überblendet; jedes
/// Fenster wird in der Nähe seiner Sollstelle dort genommen, wo es am besten an das vorige passt.
struct Stretch {
    ch: usize,
    speed: f64,
    /// Eingang (verschachtelt), ab dem ersten noch gebrauchten Sample.
    src: Vec<f32>,
    /// Sollstelle des nächsten Fensters im Eingang (Samples pro Kanal).
    nominal: f64,
    /// Start des zuletzt genommenen Fensters.
    prev: Option<usize>,
    /// Zweite Hälfte des letzten Fensters (schon gewichtet).
    carry: Vec<f32>,
    window: Vec<f32>,
}

impl Stretch {
    fn new(ch: usize, speed: f64) -> Stretch {
        let n = 2 * STRETCH_HOP;
        let window = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
        Stretch { ch, speed, src: Vec::new(), nominal: 0.0, prev: None, carry: vec![0.0; STRETCH_HOP * ch], window }
    }

    fn push(&mut self, frames: &[f32]) {
        self.src.extend_from_slice(frames);
    }

    fn len(&self) -> usize {
        self.src.len() / self.ch
    }

    /// Einkanalig gemischtes Sample `i` (für den Vergleich).
    fn mono(&self, i: usize) -> f32 {
        let b = i * self.ch;
        self.src[b..b + self.ch].iter().sum()
    }

    fn best_start(&self, prev: usize) -> usize {
        let nominal = self.nominal.round() as usize;
        let lo = nominal.saturating_sub(STRETCH_SEEK);
        let hi = nominal + STRETCH_SEEK;
        let tpl: Vec<f32> = (0..STRETCH_CMP).map(|i| self.mono(prev + STRETCH_HOP + i)).collect();
        let mut best = (nominal, f32::NEG_INFINITY);
        let mut s = lo;
        while s <= hi {
            let mut dot = 0f32;
            let mut energy = 1e-9f32;
            for (i, t) in tpl.iter().enumerate() {
                let x = self.mono(s + i);
                dot += t * x;
                energy += x * x;
            }
            let score = dot / energy.sqrt();
            if score > best.1 {
                best = (s, score);
            }
            s += 1;
        }
        best.0
    }

    /// So viele Fenster bilden, wie der Eingang hergibt; die Ausgabe kommt an `out`.
    fn process(&mut self, out: &mut Vec<f32>) {
        let ch = self.ch;
        loop {
            let nominal = self.nominal.round() as usize;
            let need = (nominal + STRETCH_SEEK + 2 * STRETCH_HOP).max(self.prev.map(|p| p + STRETCH_HOP + STRETCH_CMP).unwrap_or(0));
            if self.len() < need.max(STRETCH_CMP + STRETCH_SEEK * 2 + 2 * STRETCH_HOP) {
                break;
            }
            let start = match self.prev {
                None => nominal,
                Some(p) => self.best_start(p),
            };
            for i in 0..STRETCH_HOP {
                let w = self.window[i];
                for c in 0..ch {
                    out.push(self.carry[i * ch + c] + self.src[(start + i) * ch + c] * w);
                }
            }
            for i in 0..STRETCH_HOP {
                let w = self.window[STRETCH_HOP + i];
                for c in 0..ch {
                    self.carry[i * ch + c] = self.src[(start + STRETCH_HOP + i) * ch + c] * w;
                }
            }
            self.prev = Some(start);
            self.nominal += STRETCH_HOP as f64 * self.speed;
            // Nicht mehr Gebrauchtes vorne abschneiden.
            let keep = start.min((self.nominal as usize).saturating_sub(STRETCH_SEEK));
            if keep > 8 * STRETCH_HOP {
                self.src.drain(..keep * ch);
                self.prev = Some(start - keep);
                self.nominal -= keep as f64;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Aufnehmen

pub struct Recorder {
    stream: Option<cpal::Stream>,
    tx: Option<std::sync::mpsc::Sender<Vec<f32>>>,
    worker: Option<std::thread::JoinHandle<Result<(), String>>>,
    pub path: PathBuf,
    pub started: Instant,
}

impl Recorder {
    /// Startet die Aufnahme vom Standard-Mikrofon in eine Ogg/Opus-Datei unter `path`.
    pub fn start(path: PathBuf) -> Result<Recorder, String> {
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or("Kein Mikrofon gefunden.")?;
        let config = device.default_input_config().map_err(|e| format!("Das Mikrofon konnte nicht gestartet werden ({e})."))?;
        let fmt = config.sample_format();
        let cfg: cpal::StreamConfig = config.into();
        let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
        let in_rate = cfg.sample_rate;
        let in_ch = cfg.channels as usize;
        let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        let worker = std::thread::spawn(move || encode_worker(rx, file, in_rate, in_ch));
        macro_rules! build {
            ($t:ty) => {
                build_input::<$t>(&device, &cfg, tx.clone())
            };
        }
        let stream = match fmt {
            SampleFormat::F32 => build!(f32),
            SampleFormat::I16 => build!(i16),
            SampleFormat::I32 => build!(i32),
            SampleFormat::U16 => build!(u16),
            SampleFormat::U8 => build!(u8),
            SampleFormat::F64 => build!(f64),
            f => Err(format!("Nicht unterstütztes Mikrofonformat {f}.")),
        }?;
        stream.play().map_err(|e| format!("Das Mikrofon konnte nicht gestartet werden ({e})."))?;
        Ok(Recorder { stream: Some(stream), tx: Some(tx), worker: Some(worker), path, started: Instant::now() })
    }

    /// Beendet die Aufnahme; liefert die Bytes der fertigen Datei.
    pub fn stop(mut self) -> Result<Vec<u8>, String> {
        // Erst den Stream freigeben: sein Callback hält einen Sender, sonst endet der Kanal nie.
        if let Some(st) = self.stream.take() {
            let _ = st.pause();
            drop(st);
        }
        drop(self.tx.take());
        let res = self.worker.take().map(|w| w.join().unwrap_or(Err("Abbruch".into()))).unwrap_or(Ok(()));
        res?;
        let bytes = std::fs::read(&self.path).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&self.path);
        Ok(bytes)
    }
}

fn build_input<T: SizedSample>(device: &cpal::Device, cfg: &cpal::StreamConfig, tx: std::sync::mpsc::Sender<Vec<f32>>) -> Result<cpal::Stream, String>
where
    f32: FromSample<T>,
{
    device
        .build_input_stream(
            *cfg,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let _ = tx.send(data.iter().map(|x| f32::from_sample(*x)).collect());
            },
            |e| eprintln!("Aufnahme: {e}"),
            None,
        )
        .map_err(|e| format!("Das Mikrofon konnte nicht gestartet werden ({e})."))
}

/// Mischt auf Mono, rechnet auf 48 kHz um und schreibt 20-ms-Pakete in die Ogg-Datei.
fn encode_worker(rx: std::sync::mpsc::Receiver<Vec<f32>>, file: std::fs::File, in_rate: u32, in_ch: usize) -> Result<(), String> {
    let mut enc = opus_pure::OpusEncoder::new(RATE as i32, 1, opus_pure::Application::Audio).map_err(|e| e.to_string())?;
    enc.bitrate_bps = 48_000;
    let head = opus_pure::OpusHead::for_encoder(&enc, in_rate);
    let mut w = opus_pure::OggOpusWriter::new(std::io::BufWriter::new(file), head).map_err(|e| e.to_string())?;
    let frame = (RATE / 50) as usize;
    let mut pending: Vec<f32> = Vec::new();
    let mut packet = vec![0u8; opus_pure::MAX_PACKET_BYTES];
    let step = in_rate as f64 / RATE as f64;
    let mut t = 0f64; // Position im Eingangsstrom (Bruchteil)
    let mut prev = 0f32;
    let mut mono: Vec<f32> = Vec::new();
    let mut total_in = 0usize;
    for chunk in rx {
        for f in chunk.chunks(in_ch.max(1)) {
            mono.push(f.iter().sum::<f32>() / f.len() as f32);
        }
        // Linear umrechnen: Ausgabesample k liegt bei Eingang k*step.
        while t + 1.0 < (total_in + mono.len()) as f64 {
            let idx = t.floor() as usize;
            let fr = (t - idx as f64) as f32;
            let at = |i: usize| -> f32 { if i < total_in { prev } else { mono[i - total_in] } };
            let a = at(idx);
            let b = at(idx + 1);
            pending.push(a + (b - a) * fr);
            t += step;
        }
        // Das Ende behalten, das noch gebraucht wird.
        let keep_from = (t.floor() as usize).saturating_sub(total_in);
        if keep_from > 0 && keep_from <= mono.len() {
            prev = mono[keep_from - 1];
            mono.drain(..keep_from);
            total_in += keep_from;
        }
        while pending.len() >= frame {
            let n = enc.encode(&pending[..frame], frame, &mut packet).map_err(|e| e.to_string())?;
            w.write_packet(&packet[..n]).map_err(|e| e.to_string())?;
            pending.drain(..frame);
        }
    }
    if !pending.is_empty() {
        pending.resize(frame, 0.0);
        let n = enc.encode(&pending, frame, &mut packet).map_err(|e| e.to_string())?;
        w.write_packet(&packet[..n]).map_err(|e| e.to_string())?;
    }
    w.finish().map_err(|e| e.to_string())?;
    Ok(())
}

#[allow(dead_code)]
fn read_all(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut v)?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(secs: f64, rate: u32) -> Vec<f32> {
        (0..(secs * rate as f64) as usize).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3).collect()
    }

    #[test]
    fn encode_and_load_ogg() {
        let dir = std::env::temp_dir().join(format!("pn-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.ogg");
        let (tx, rx) = std::sync::mpsc::channel();
        let f = std::fs::File::create(&path).unwrap();
        let w = std::thread::spawn(move || encode_worker(rx, f, 44_100, 1));
        for c in sine(2.0, 44_100).chunks(441) {
            tx.send(c.to_vec()).unwrap();
        }
        drop(tx);
        w.join().unwrap().unwrap();
        let clip = load_clip(&path).unwrap();
        assert!((clip.duration() - 2.0).abs() < 0.05, "{}", clip.duration());
        assert_eq!(clip.channels, 1);
        if let Ok(keep) = std::env::var("PN_KEEP_OGG") {
            std::fs::copy(&path, keep).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn waveform_of_real_recording() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/chromium-mediarecorder.webm");
        let clip = load_clip(&path).unwrap();
        let w = waveform(clip, 40);
        assert_eq!(w.len(), 40);
        assert!(w.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(w.iter().any(|v| *v > 0.99));
    }

    #[test]
    fn chromium_webm_decodes() {
        // Echte Aufnahme aus Chromiums MediaRecorder (Fake-Mikrofon, 3 s).
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/chromium-mediarecorder.webm");
        let clip = load_clip(&path).unwrap();
        assert!((clip.duration() - 3.0).abs() < 0.3, "{}", clip.duration());
        let n = clip.packets.len();
        let mut dec = ClipDecoder::new(Arc::new(clip)).unwrap();
        let mut energy = 0f64;
        for i in 0..n {
            energy += dec.decode(i).iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
        }
        assert!(energy > 1.0, "{energy}");
    }

    #[test]
    fn surround_is_mixed_to_stereo() {
        let mut out = Vec::new();
        // vorne links, vorne rechts, Mitte, Tiefton, hinten links, hinten rechts
        mix_down(&[1.0, 0.0, 0.0, 9.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0], 6, 2, &mut out);
        assert_eq!(out[..3], [0.5, 0.0, 0.0]);
        assert!((out[3] - 0.3535).abs() < 1e-3);
        out.clear();
        mix_down(&[0.25, 0.5], 1, 2, &mut out);
        assert_eq!(out, [0.25, 0.25, 0.5, 0.5]);
    }

    #[test]
    fn stretch_keeps_pitch_and_changes_length() {
        // 1 s Sinus mit 440 Hz, doppelt so schnell → ~0.5 s, Tonhöhe gleich (Nulldurchgänge zählen).
        for speed in [2.0, 0.5, 1.5] {
            let input = sine(1.0, 48_000);
            let mut st = Stretch::new(1, speed);
            let mut out = Vec::new();
            for c in input.chunks(960) {
                st.push(c);
                st.process(&mut out);
            }
            st.push(&vec![0.0; 2 * STRETCH_HOP + STRETCH_SEEK]);
            st.process(&mut out);
            let want = 48_000.0 / speed;
            assert!((out.len() as f64 - want).abs() < 0.1 * want, "speed {speed}: {} statt {want}", out.len());
            // Mitte des Ausgangs: Frequenz aus Nulldurchgängen
            let mid = &out[out.len() / 4..out.len() / 2];
            let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
            let hz = crossings as f64 / (mid.len() as f64 / 48_000.0);
            assert!((hz - 440.0).abs() < 15.0, "speed {speed}: {hz} Hz");
        }
    }

    #[test]
    fn webm_minimal() {
        // EBML-Kopf, Segment (unbekannte Länge), Tracks, Cluster mit zwei SimpleBlocks.
        let mut b = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80];
        b.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        let mut head = b"OpusHead".to_vec();
        head.extend([1, 2, 0x38, 0x01, 0x80, 0xBB, 0, 0, 0, 0, 0]);
        let mut entry = vec![0xD7, 0x81, 0x01, 0x63, 0xA2, 0x80 | head.len() as u8];
        entry.extend(&head);
        let mut tracks = vec![0x16, 0x54, 0xAE, 0x6B, 0x80 | (entry.len() + 2) as u8, 0xAE, 0x80 | entry.len() as u8];
        tracks.extend(&entry);
        b.extend(tracks);
        b.extend([0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xE7, 0x81, 0x00]);
        for _ in 0..2 {
            b.extend([0xA3, 0x86, 0x81, 0x00, 0x00, 0x80, 0xFC, 0xFF]);
        }
        let (ch, pre, packets) = read_webm(&b).unwrap();
        assert_eq!((ch, pre, packets.len()), (2, 312, 2));
        assert_eq!(packets[0], vec![0xFC, 0xFF]);
    }
}
