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

/// Alle Opus-Pakete einer Aufnahme (komprimiert klein: eine Stunde sind ~20 MB).
pub struct Clip {
    pub channels: usize,
    pub pre_skip: usize,
    /// (Start in 48-kHz-Samples ohne Pre-Skip-Abzug, Paket)
    pub packets: Vec<(u64, Vec<u8>)>,
    /// Gesamtlänge in 48-kHz-Samples (nach Pre-Skip).
    pub total: u64,
}

impl Clip {
    pub fn duration(&self) -> f64 {
        self.total as f64 / RATE as f64
    }
}

pub fn load_clip(path: &Path) -> Result<Clip, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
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
        packets.push((t, p));
        t += n;
    }
    if packets.is_empty() {
        return Err("Die Aufnahme ist leer.".into());
    }
    Ok(Clip { channels: channels.clamp(1, 2), pre_skip, total: t.saturating_sub(pre_skip as u64), packets })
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
        let clip = Arc::new(load_clip(path)?);
        let duration = clip.duration();
        let shared = Arc::new(Mutex::new(PlayShared { clip: clip.clone(), buf: VecDeque::new(), pos: 0.0, playing: false, seek: Some(0), ended: false, drained: false, stop_thread: false }));
        spawn_decoder(shared.clone());
        Ok(Player { key, shared, stream: None, duration })
    }

    pub fn position(&self) -> f64 {
        self.shared.lock().map(|s| s.pos / RATE as f64).unwrap_or(0.0)
    }

    pub fn is_playing(&self) -> bool {
        self.shared.lock().map(|s| s.playing).unwrap_or(false)
    }

    pub fn play(&mut self) -> Result<(), String> {
        {
            let mut s = self.shared.lock().unwrap();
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

    pub fn seek(&mut self, secs: f64) {
        if let Ok(mut s) = self.shared.lock() {
            let t = (secs.clamp(0.0, self.duration) * RATE as f64) as u64;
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
        let clip = shared.lock().unwrap().clip.clone();
        let ch = clip.channels;
        let mut dec = match opus_pure::OpusDecoder::new(RATE as i32, ch) {
            Ok(d) => d,
            Err(_) => return,
        };
        let mut out = vec![0f32; 5760 * ch];
        let mut next = 0usize; // nächstes Paket
        let mut discard = 0u64; // so viele Samples am Anfang verwerfen
        loop {
            let (seek, room, stop) = {
                let mut s = shared.lock().unwrap();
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
                let _ = dec.reset_state();
                next = start;
                discard = raw - clip.packets[start].0;
                {
                    let mut s = shared.lock().unwrap();
                    s.buf.clear();
                    s.drained = false;
                }
                continue;
            }
            if next >= clip.packets.len() {
                shared.lock().unwrap().drained = true;
            }
            if !room || next >= clip.packets.len() {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            let n = dec.decode(&clip.packets[next].1, 5760, &mut out).unwrap_or(0);
            next += 1;
            let mut frames = &out[..n * ch];
            if discard > 0 {
                let d = (discard as usize).min(n);
                discard -= d as u64;
                frames = &frames[d * ch..];
            }
            let mut s = shared.lock().unwrap();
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
    let step = RATE as f64 / cfg.sample_rate as f64;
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
                        let v = if c < 2 { a(c) as f64 * (1.0 - frac) + bsm(c) as f64 * frac } else { 0.0 };
                        *x = T::from_sample((v as f32).clamp(-1.0, 1.0));
                    }
                    frac += step;
                    while frac >= 1.0 {
                        frac -= 1.0;
                        for _ in 0..ch {
                            s.buf.pop_front();
                        }
                        s.pos += 1.0;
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
        let device = host.default_input_device().ok_or("Es wurde kein Mikrofon gefunden.")?;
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
    fn chromium_webm_decodes() {
        // Echte Aufnahme aus Chromiums MediaRecorder (Fake-Mikrofon, 3 s).
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/chromium-mediarecorder.webm");
        let clip = load_clip(&path).unwrap();
        assert!((clip.duration() - 3.0).abs() < 0.3, "{}", clip.duration());
        let mut dec = opus_pure::OpusDecoder::new(48_000, clip.channels).unwrap();
        let mut out = vec![0f32; 5760 * clip.channels];
        let mut energy = 0f64;
        for (_, p) in &clip.packets {
            let n = dec.decode(p, 5760, &mut out).unwrap();
            energy += out[..n * clip.channels].iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
        }
        assert!(energy > 1.0, "{energy}");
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
