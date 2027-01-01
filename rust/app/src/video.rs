//! Videos: Dateien zerlegen (MP4/MOV, WebM/MKV), dekodieren (H.264, H.265, VP9) und im Takt des
//! Tons abspielen.
//!
//! Alles in reinem Rust, ohne ffmpeg und ohne Systembibliotheken: Was hier läuft, läuft auf jedem
//! Rechner gleich. Dekodiert wird auf dem Prozessor, in eigenen Threads und nur so weit voraus wie
//! nötig. Von der Datei liegt nie mehr im Speicher als das Verzeichnis der Bilder (ausser in
//! passwortgeschützten Abschnitten: die sind nur als Ganzes entschlüsselbar).

use crate::audio;
use std::collections::{BinaryHeap, VecDeque};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// So viele fertige Bilder warten höchstens auf die Anzeige.
const QUEUE: usize = 5;
/// Hinkt das Bild so weit hinterher (Sekunden), geht es beim nächsten Schlüsselbild weiter.
const CATCH_UP: f64 = 0.8;
const MAX_AUDIO_PACKET: usize = 1 << 20;
const MAX_FRAME_BYTES: usize = 64 << 20;

/// Endungen, die als Video eingefügt werden.
pub const EXTENSIONS: [&str; 5] = ["mp4", "m4v", "mov", "webm", "mkv"];

pub fn is_video_ext(ext: &str) -> bool {
    EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext))
}

// ---------------------------------------------------------------------------------------------
// Datei

/// Woher die Bytes kommen.
#[derive(Clone)]
pub enum Source {
    File(PathBuf),
    Mem(Arc<[u8]>),
}

pub enum Reader {
    File(std::fs::File),
    Mem(std::io::Cursor<Arc<[u8]>>),
}

impl Source {
    /// Offene Dateien werden stückweise gelesen, verschlüsselte einmal ganz.
    pub fn from_path(path: &Path) -> std::io::Result<Source> {
        let mut head = [0u8; 256];
        let mut f = std::fs::File::open(path)?;
        let mut n = 0;
        while n < head.len() {
            match f.read(&mut head[n..])? {
                0 => break,
                k => n += k,
            }
        }
        if pn_core::lock::is_sealed(&head[..n]) {
            return Ok(Source::Mem(pn_core::lock::read(path)?.into()));
        }
        Ok(Source::File(path.to_path_buf()))
    }

    pub fn open(&self) -> std::io::Result<Reader> {
        Ok(match self {
            Source::File(p) => Reader::File(std::fs::File::open(p)?),
            Source::Mem(b) => Reader::Mem(std::io::Cursor::new(b.clone())),
        })
    }
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Reader::File(f) => f.read(buf),
            Reader::Mem(c) => c.read(buf),
        }
    }
}

impl Seek for Reader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        match self {
            Reader::File(f) => f.seek(pos),
            Reader::Mem(c) => c.seek(pos),
        }
    }
}

impl Reader {
    pub fn read_at(&mut self, offset: u64, size: usize) -> std::io::Result<Vec<u8>> {
        self.seek(SeekFrom::Start(offset))?;
        // Nicht blind so viel anfordern, wie die Datei behauptet.
        let mut out = Vec::with_capacity(size.min(1 << 20));
        self.take(size as u64).read_to_end(&mut out)?;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------------------------
// Verzeichnis

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoCodec {
    H264,
    H265,
    Vp9,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    offset: u64,
    size: u32,
    /// Anzeigezeit in Sekunden.
    pts: f64,
    key: bool,
}

/// Wie aus YUV Farben werden.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Color {
    /// Rot aus Cr, Blau aus Cb (die beiden Zahlen der Norm).
    kr: f32,
    kb: f32,
    full: bool,
}

impl Color {
    const BT601: Color = Color { kr: 0.299, kb: 0.114, full: false };
    const BT709: Color = Color { kr: 0.2126, kb: 0.0722, full: false };
    const BT2020: Color = Color { kr: 0.2627, kb: 0.0593, full: false };

    /// `matrix_coefficients` nach H.273; ohne Angabe entscheidet die Höhe (wie bei Browsern).
    fn new(matrix: u16, full: bool, height: u32) -> Color {
        let base = match matrix {
            1 => Color::BT709,
            5..=7 => Color::BT601,
            9 | 10 => Color::BT2020,
            _ if height >= 720 => Color::BT709,
            _ => Color::BT601,
        };
        Color { full, ..base }
    }
}

/// Alles, was zum Abspielen nötig ist, ausser den Bildern selbst.
pub struct Movie {
    source: Source,
    codec: VideoCodec,
    /// `avcC` bzw. `hvcC`; bei VP9 leer.
    config: Vec<u8>,
    /// In Dekodierreihenfolge.
    samples: Vec<Sample>,
    color: Option<(u16, bool)>,
    /// Vierteldrehungen im Uhrzeigersinn (Handyvideos im Hochformat).
    pub quarter_turns: u8,
    /// Anzeigegrösse nach der Drehung.
    pub width: f64,
    pub height: f64,
    pub duration: f64,
    /// Mittlere Dauer eines Bildes.
    frame: f64,
    audio: Mutex<Option<audio::Clip>>,
}

fn unsupported(what: &str) -> String {
    crate::i18n::tr_fmt("Dieses Videoformat ({}) kann Project Notes nicht abspielen.", &[what])
}

fn unreadable() -> String {
    crate::i18n::tr("Die Videodatei ist beschädigt oder unvollständig.").to_string()
}

impl Movie {
    pub fn open(path: &Path) -> Result<Movie, String> {
        let source = Source::from_path(path).map_err(|e| e.to_string())?;
        Movie::from_source(source)
    }

    pub fn from_source(source: Source) -> Result<Movie, String> {
        // Die Zerleger rechnen mit Werten aus der Datei; ein Fehler darin soll nur dieses Video
        // betreffen.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut r = source.open().map_err(|e| e.to_string())?;
            let head = r.read_at(0, 4).map_err(|e| e.to_string())?;
            let mut m = if head == [0x1A, 0x45, 0xDF, 0xA3] { read_matroska(source)? } else { read_mp4(source)? };
            m.finish()?;
            Ok(m)
        }))
        .unwrap_or_else(|_| Err(unreadable()))
    }

    fn finish(&mut self) -> Result<(), String> {
        self.samples.retain(|s| s.pts.is_finite() && (1..=MAX_FRAME_BYTES as u32).contains(&s.size));
        if !self.samples.iter().any(|s| s.key) {
            // Ohne markiertes Schlüsselbild bleibt nur der Anfang als Einstieg.
            self.samples.first_mut().ok_or_else(unreadable)?.key = true;
        }
        let last = self.samples.iter().map(|s| s.pts).fold(0.0, f64::max);
        let first = self.samples.iter().map(|s| s.pts).fold(f64::MAX, f64::min);
        let n = self.samples.len();
        self.frame = if n > 1 { ((last - first) / (n - 1) as f64).clamp(0.002, 1.0) } else { 0.04 };
        self.duration = self.duration.max(last + self.frame);
        if let Some(a) = self.audio.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner) {
            self.duration = self.duration.max(a.duration());
            a.total = (self.duration * a.rate as f64) as u64;
        }
        if !(self.width >= 1.0 && self.height >= 1.0) {
            return Err(unreadable());
        }
        Ok(())
    }

    /// Das Schlüsselbild, bei dem das Dekodieren für die Zeit `t` anfangen muss.
    fn key_for(&self, t: f64) -> usize {
        let mut best = None;
        for (i, s) in self.samples.iter().enumerate().filter(|(_, s)| s.key) {
            if best.is_none() || s.pts <= t + 1e-6 {
                best = Some(i);
            } else {
                break;
            }
        }
        best.unwrap_or(0)
    }

    /// Erstes Bild als Vorschau; die längere Seite hat höchstens etwa `max_side` Pixel.
    pub fn poster(&self, max_side: u32) -> Result<egui::ColorImage, String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut dec = Decoder::new(self, self.key_for(0.0))?;
            loop {
                let more = dec.step(self)?;
                if let Some((_, raw)) = dec.out.pop_front() {
                    return Ok(raw.to_image(divisor(raw.width.max(raw.height), max_side), dec.color));
                }
                if !more {
                    return Err(unreadable());
                }
            }
        }))
        .unwrap_or_else(|_| Err(unreadable()))
    }
}

/// Um wie viel ein Bild verkleinert werden darf, damit die längere Seite nicht kleiner als
/// `want` wird.
fn divisor(side: u32, want: u32) -> usize {
    match side / want.max(1) {
        0 | 1 => 1,
        2 | 3 => 2,
        4..=7 => 4,
        _ => 8,
    }
}

// ---------------------------------------------------------------------------------------------
// MP4 und MOV

fn read_mp4(source: Source) -> Result<Movie, String> {
    let mut reader = source.open().map_err(|e| e.to_string())?;
    let size = reader.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    reader.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mp4 = re_mp4::Mp4::read(BufReader::new(reader), size).map_err(|_| unreadable())?;
    let movie_scale = f64::from(mp4.moov.mvhd.timescale.max(1));

    // Beginnt eine Spur später als die andere, steht das als leerer Abschnitt in der Schnittliste.
    let lead = |t: &re_mp4::Track| -> (f64, u64) {
        let trak = t.trak(&mp4);
        let Some(list) = trak.edts.as_ref().and_then(|e| e.elst.as_ref()) else { return (0.0, 0) };
        let empty = |m: u64| m == u64::MAX || m == u64::from(u32::MAX);
        let wait = list.entries.iter().take_while(|e| empty(e.media_time)).map(|e| e.segment_duration as f64 / movie_scale).sum();
        let start = list.entries.iter().find(|e| !empty(e.media_time)).map_or(0, |e| e.media_time);
        (wait, start)
    };

    let mut tracks: Vec<&re_mp4::Track> = mp4.tracks().values().collect();
    tracks.sort_by_key(|t| t.track_id);
    let video = tracks.iter().find(|t| t.kind == Some(re_mp4::TrackKind::Video) && !t.samples.is_empty());
    let Some(video) = video else {
        return Err(unsupported("ohne Bildspur"));
    };
    let trak = video.trak(&mp4);
    use re_mp4::StsdBoxContent as Content;
    let codec = match &trak.mdia.minf.stbl.stsd.contents {
        Content::Avc1(_) => VideoCodec::H264,
        Content::Hvc1(_) | Content::Hev1(_) => VideoCodec::H265,
        Content::Vp09(_) => VideoCodec::Vp9,
        Content::Av01(_) => return Err(unsupported("AV1")),
        Content::Vp08(_) => return Err(unsupported("VP8")),
        Content::Unknown(c) => return Err(unsupported(&c.to_string())),
        _ => return Err(unsupported("?")),
    };
    let config = if codec == VideoCodec::Vp9 { Vec::new() } else { video.raw_codec_config(&mp4).ok_or_else(unreadable)? };

    // Ton: AAC aus derselben Datei. Anderes (z. B. AC-3) bleibt stumm.
    let audio_track = tracks.iter().find(|t| matches!(t.trak(&mp4).mdia.minf.stbl.stsd.contents, Content::Mp4a(_)) && !t.samples.is_empty());
    let mut audio_wait = 0.0;
    let audio = audio_track.and_then(|t| {
        let Content::Mp4a(mp4a) = &t.trak(&mp4).mdia.minf.stbl.stsd.contents else { return None };
        // 0x40 = AAC; MP3 und andere stecken in derselben Kiste.
        if mp4a.esds.as_ref().is_some_and(|e| !matches!(e.es_desc.dec_config.object_type_indication, 0x40 | 0x66..=0x68)) {
            return None;
        }
        let config = aac_config(mp4a)?;
        let (wait, start) = lead(t);
        audio_wait = wait;
        let packets = t.samples.iter().map(|s| (s.composition_timestamp.max(0) as f64 / s.timescale.max(1) as f64, s.offset, s.size));
        aac_clip(config, packets, start as f64 / t.timescale.max(1) as f64, source.clone())
    });

    let (video_wait, _) = lead(video);
    let shift = video_wait - audio_wait;
    let samples = video
        .samples
        .iter()
        .map(|s| Sample {
            offset: s.offset,
            size: s.size.min(u64::from(u32::MAX)) as u32,
            pts: s.composition_timestamp as f64 / s.timescale.max(1) as f64 + shift,
            key: s.is_sync,
        })
        .collect();

    // Drehung aus der Matrix (16.16); Schieflagen gibt es bei Videos nicht.
    let m = &trak.tkhd.matrix;
    let quarter_turns = match (m.a.signum(), m.b.signum(), m.c.signum(), m.d.signum()) {
        (0, 1, -1, 0) => 1,
        (-1, 0, 0, -1) => 2,
        (0, -1, 1, 0) => 3,
        _ => 0,
    };
    let (mut w, mut h) = (f64::from(trak.tkhd.width.value()), f64::from(trak.tkhd.height.value()));
    if w < 1.0 || h < 1.0 {
        (w, h) = (f64::from(video.width), f64::from(video.height));
    }
    if quarter_turns % 2 == 1 {
        std::mem::swap(&mut w, &mut h);
    }
    let color = find_colr(&source);
    Ok(Movie { source, codec, config, samples, color, quarter_turns, width: w, height: h, duration: 0.0, frame: 0.0, audio: Mutex::new(audio) })
}

/// Die `AudioSpecificConfig` (zwei Bytes genügen für AAC-LC; HE-AAC meldet sich im Datenstrom).
fn aac_config(mp4a: &re_mp4::Mp4aBox) -> Option<Vec<u8>> {
    let (object, freq, channels) = match &mp4a.esds {
        Some(e) => {
            let d = &e.es_desc.dec_config.dec_specific;
            (d.profile, d.freq_index, d.chan_conf)
        }
        // Ältere MOV-Dateien verstecken die Angaben; dann gilt, was im Tonkopf steht.
        None => (2, rusty_aac::sf_index_for_rate(u32::from(mp4a.samplerate.value()))?, mp4a.channelcount as u8),
    };
    (object < 32 && freq < 13).then(|| vec![(object << 3) | (freq >> 1), (freq << 7) | (channels << 3)])
}

fn aac_clip(config: Vec<u8>, packets: impl Iterator<Item = (f64, u64, u64)>, start: f64, source: Source) -> Option<audio::Clip> {
    // Rate und Kanäle stehen erst nach dem ersten Paket fest (HE-AAC verdoppelt beides).
    let mut probe = rusty_aac::AacDecoder::with_config_bytes(&config).ok()?;
    let mut reader = source.open().ok()?;
    let list: Vec<(f64, u64, u64)> = packets.filter(|p| (1..=MAX_AUDIO_PACKET as u64).contains(&p.2)).collect();
    let first = list.iter().take(8).find_map(|p| probe.decode(&reader.read_at(p.1, p.2 as usize).ok()?, None).ok())?;
    let rate = first.sample_rate;
    if rate == 0 || first.channels == 0 {
        return None;
    }
    let len = first.frames() as u64;
    let pre_skip = (start * f64::from(rate)).round() as usize;
    let packets: Vec<(u64, audio::Packet)> =
        list.iter().map(|(t, offset, size)| ((t * f64::from(rate)).round() as u64, audio::Packet::At { offset: *offset, size: *size as u32 })).collect();
    let total = (packets.last()?.0 + len).saturating_sub(pre_skip as u64);
    Some(audio::Clip { codec: audio::Codec::Aac(config), channels: usize::from(first.channels).min(2), rate, pre_skip, packets, total, source: Some(source) })
}

/// Farbangaben (`colr`) aus dem Kopf der Datei: der Zerleger reicht sie nicht durch. Bei H.264
/// stehen sie ausserdem im Datenstrom, bei H.265 (Handys, HDR) nur hier gut erreichbar.
fn find_colr(source: &Source) -> Option<(u16, bool)> {
    let mut r = source.open().ok()?;
    let mut at = 0u64;
    // Oberste Ebene durchgehen bis `moov`.
    let moov = loop {
        let head = r.read_at(at, 16).ok()?;
        if head.len() < 8 {
            return None;
        }
        let mut size = u64::from(u32::from_be_bytes(head[..4].try_into().ok()?));
        if size == 1 {
            size = u64::from_be_bytes(head.get(8..16)?.try_into().ok()?);
        }
        if &head[4..8] == b"moov" {
            break r.read_at(at, size.clamp(8, 64 << 20) as usize).ok()?;
        }
        if size < 8 {
            return None;
        }
        at = at.checked_add(size)?;
    };
    let i = moov.windows(8).position(|w| w == b"colrnclx" || w == b"colrnclc")?;
    let body = moov.get(i + 8..i + 14)?;
    let full = &moov[i + 4..i + 8] == b"nclx" && moov.get(i + 14).is_some_and(|b| b & 0x80 != 0);
    Some((u16::from_be_bytes([body[4], body[5]]), full))
}

// ---------------------------------------------------------------------------------------------
// WebM und MKV

/// Liest die EBML-Struktur der Reihe nach und merkt sich nur, wo die Bilder stehen. Unbekannte
/// Längen (Aufnahmen aus dem Browser) sind kein Problem, weil in Behälter einfach
/// hineingegangen wird.
struct Ebml<R> {
    r: R,
    pos: u64,
    end: u64,
}

impl<R: Read + Seek> Ebml<R> {
    fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        if self.pos + n as u64 > self.end {
            return None;
        }
        let mut b = vec![0u8; n];
        self.r.read_exact(&mut b).ok()?;
        self.pos += n as u64;
        Some(b)
    }

    fn goto(&mut self, pos: u64) -> Option<()> {
        self.r.seek(SeekFrom::Start(pos)).ok()?;
        self.pos = pos;
        Some(())
    }

    /// Zahl mit variabler Länge; mit `id` bleibt die Längenmarke drin. `u64::MAX` = unbekannt.
    fn vint(&mut self, id: bool) -> Option<u64> {
        let first = self.bytes(1)?[0];
        let len = first.leading_zeros() as usize + 1;
        if len > 8 {
            return None;
        }
        let mask = (1u64 << (8 - len)) - 1;
        let mut v = if id { u64::from(first) } else { u64::from(first) & mask };
        let mut ones = u64::from(first) & mask == mask;
        for b in self.bytes(len - 1)? {
            ones &= b == 0xFF;
            v = (v << 8) | u64::from(b);
        }
        Some(if ones && !id { u64::MAX } else { v })
    }
}

#[derive(Default)]
struct MkvTrack {
    number: u64,
    kind: u64,
    codec: String,
    private: Vec<u8>,
    width: f64,
    height: f64,
    display: (f64, f64),
    matrix: u16,
    full: bool,
    /// Vorlauf des Tons in Nanosekunden.
    delay: f64,
}

fn read_matroska(source: Source) -> Result<Movie, String> {
    let mut reader = source.open().map_err(|e| e.to_string())?;
    let end = reader.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    reader.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut e = Ebml { r: BufReader::with_capacity(16 << 10, reader), pos: 0, end };
    let uint = |b: &[u8]| b.iter().take(8).fold(0u64, |a, x| (a << 8) | u64::from(*x));
    let float = |b: &[u8]| match b.len() {
        4 => f64::from(f32::from_be_bytes(b.try_into().unwrap_or_default())),
        8 => f64::from_be_bytes(b.try_into().unwrap_or_default()),
        _ => 0.0,
    };
    let mut tracks: Vec<MkvTrack> = Vec::new();
    let (mut scale, mut duration, mut cluster) = (1_000_000f64, 0f64, 0f64);
    // (Spur, Zeit, Stelle, Grösse, Schlüsselbild laut Datei)
    let mut blocks: Vec<(u64, f64, u64, u64, bool)> = Vec::new();
    while let Some(id) = e.vint(true) {
        let Some(size) = e.vint(false) else { break };
        match id {
            // Segment, Info, Tracks, Cluster, BlockGroup, Video, Colour, Audio: hineingehen
            0x1853_8067 | 0x1549_A966 | 0x1654_AE6B | 0x1F43_B675 | 0xA0 | 0xE0 | 0x55B0 | 0xE1 => continue,
            0xAE => {
                tracks.push(MkvTrack::default());
                continue;
            }
            _ => {}
        }
        if size == u64::MAX {
            break;
        }
        let next = e.pos.saturating_add(size);
        match id {
            0xA3 | 0xA1 if size >= 4 => {
                let Some(track) = e.vint(false) else { break };
                let Some(h) = e.bytes(3) else { break };
                let t = cluster + f64::from(i16::from_be_bytes([h[0], h[1]]));
                // Zusammengefasste Pakete (Lacing) kommen nur bei exotischem Ton vor.
                if h[2] & 0x06 == 0 && next <= end {
                    blocks.push((track, t, e.pos, next - e.pos, h[2] & 0x80 != 0));
                }
            }
            // Kurze Werte lesen, alles andere überspringen
            0x2AD7B1 | 0x4489 | 0xE7 | 0xD7 | 0x83 | 0x86 | 0x63A2 | 0xB0 | 0xBA | 0x54B0 | 0x54BA | 0x55B1 | 0x55B9 | 0x56AA if size <= 1 << 20 => {
                let Some(b) = e.bytes(size as usize) else { break };
                match (id, tracks.last_mut()) {
                    (0x2AD7B1, _) => scale = uint(&b).max(1) as f64,
                    (0x4489, _) => duration = float(&b),
                    (0xE7, _) => cluster = uint(&b) as f64,
                    (0xD7, Some(t)) => t.number = uint(&b),
                    (0x83, Some(t)) => t.kind = uint(&b),
                    (0x86, Some(t)) => t.codec = String::from_utf8_lossy(&b).trim_end_matches('\0').to_string(),
                    (0x63A2, Some(t)) => t.private = b,
                    (0xB0, Some(t)) => t.width = uint(&b) as f64,
                    (0xBA, Some(t)) => t.height = uint(&b) as f64,
                    (0x54B0, Some(t)) => t.display.0 = uint(&b) as f64,
                    (0x54BA, Some(t)) => t.display.1 = uint(&b) as f64,
                    (0x55B1, Some(t)) => t.matrix = uint(&b) as u16,
                    (0x55B9, Some(t)) => t.full = uint(&b) == 2,
                    (0x56AA, Some(t)) => t.delay = uint(&b) as f64,
                    _ => {}
                }
            }
            _ => {}
        }
        if next > end || e.goto(next).is_none() {
            break;
        }
    }

    let secs = scale / 1e9;
    let video = tracks.iter().find(|t| t.kind == 1).ok_or_else(|| unsupported("ohne Bildspur"))?;
    let codec = match video.codec.as_str() {
        "V_VP9" => VideoCodec::Vp9,
        "V_MPEG4/ISO/AVC" => VideoCodec::H264,
        "V_MPEGH/ISO/HEVC" => VideoCodec::H265,
        other => return Err(unsupported(other.trim_start_matches("V_"))),
    };
    let mut r = source.open().map_err(|e| e.to_string())?;
    let mut samples = Vec::new();
    for (_, t, offset, size, key) in blocks.iter().filter(|b| b.0 == video.number) {
        // Bei VP9 steht im ersten Byte des Bildes, ob es ein Schlüsselbild ist.
        let key = if codec == VideoCodec::Vp9 { vp9_key(&r.read_at(*offset, 1).unwrap_or_default()) } else { *key };
        samples.push(Sample { offset: *offset, size: (*size).min(u64::from(u32::MAX)) as u32, pts: t * secs, key });
    }
    let audio = tracks.iter().filter(|t| t.kind == 2).find_map(|t| {
        let packets = blocks.iter().filter(|b| b.0 == t.number && (1..=MAX_AUDIO_PACKET as u64).contains(&b.3));
        let delay = t.delay / 1e9;
        match t.codec.as_str() {
            "A_OPUS" if t.private.starts_with(b"OpusHead") && t.private.len() >= 12 => {
                // Mehr als zwei Kanäle bräuchten einen anderen Dekoder.
                let channels = usize::from(t.private[9]);
                let pre_skip = usize::from(u16::from_le_bytes([t.private[10], t.private[11]]));
                let packets: Vec<_> = packets.map(|b| ((b.1 * secs * 48e3).round().max(0.0) as u64, audio::Packet::At { offset: b.2, size: b.3 as u32 })).collect();
                let total = packets.last()?.0 + 960;
                (1..=2).contains(&channels).then(|| audio::Clip { codec: audio::Codec::Opus, channels, rate: 48_000, pre_skip, packets, total: total.saturating_sub(pre_skip as u64), source: Some(source.clone()) })
            }
            "A_AAC" if !t.private.is_empty() => aac_clip(t.private.clone(), packets.map(|b| ((b.1 * secs).max(0.0), b.2, b.3)), delay, source.clone()),
            _ => None,
        }
    });
    let (w, h) = if video.display.0 >= 16.0 && video.display.1 >= 16.0 { video.display } else { (video.width, video.height) };
    let color = (video.matrix != 0 && video.matrix != 2).then_some((video.matrix, video.full));
    let config = video.private.clone();
    Ok(Movie { source, codec, config, samples, color, quarter_turns: 0, width: w, height: h, duration: duration * secs, frame: 0.0, audio: Mutex::new(audio) })
}

/// Schlüsselbild? (`frame_marker` 2 Bit, Profil 2 Bit, evtl. Reserve, `show_existing_frame`,
/// `frame_type` mit 0 = Schlüsselbild)
fn vp9_key(b: &[u8]) -> bool {
    let Some(&b) = b.first() else { return false };
    let profile3 = b & 0x30 == 0x30;
    let bits = if profile3 { b << 5 } else { b << 4 };
    b >> 6 == 2 && bits & 0x80 == 0 && bits & 0x40 == 0
}

// ---------------------------------------------------------------------------------------------
// Dekodieren

enum Planes {
    U8([Vec<u8>; 3]),
    /// 10 oder 12 Bit als zwei Bytes (LE).
    Le16([Vec<u8>; 3]),
    U16([Vec<u16>; 3]),
}

/// Ein dekodiertes Bild, wie es aus dem Dekoder kommt.
struct RawFrame {
    width: u32,
    height: u32,
    planes: Planes,
    /// Samples pro Zeile je Ebene.
    strides: [usize; 3],
    /// Die Farbebenen sind um so viele Bit kleiner.
    sub: (u32, u32),
    depth: u32,
}

impl RawFrame {
    /// Nach RGBA, dabei auf 1/`div` verkleinert (Mittelwert der Helligkeit über die Blöcke).
    fn to_image(&self, div: usize, color: Color) -> egui::ColorImage {
        let shift = self.depth.saturating_sub(8);
        match &self.planes {
            Planes::U8(p) => self.convert(div, color, |k, i| p[k].get(i).copied().unwrap_or(128)),
            Planes::Le16(p) => self.convert(div, color, |k, i| p[k].get(2 * i..2 * i + 2).map_or(128, |b| (u16::from_le_bytes([b[0], b[1]]) >> shift) as u8)),
            Planes::U16(p) => self.convert(div, color, |k, i| p[k].get(i).map_or(128, |v| (v >> shift) as u8)),
        }
    }

    fn convert(&self, div: usize, color: Color, at: impl Fn(usize, usize) -> u8) -> egui::ColorImage {
        let (w, h) = ((self.width as usize / div).max(1), (self.height as usize / div).max(1));
        // Festkomma mit 16 Bit.
        let fix = |v: f32| (v * 65536.0).round() as i32;
        let (ys, cs, y0) = if color.full { (1.0, 1.0, 0) } else { (255.0 / 219.0, 255.0 / 224.0, 16) };
        let kg = 1.0 - color.kr - color.kb;
        let y_mul = fix(ys);
        let rv = fix(2.0 * (1.0 - color.kr) * cs);
        let bu = fix(2.0 * (1.0 - color.kb) * cs);
        let gv = fix(2.0 * (1.0 - color.kr) * color.kr / kg * cs);
        let gu = fix(2.0 * (1.0 - color.kb) * color.kb / kg * cs);
        let mut pixels = Vec::with_capacity(w * h);
        let mut luma = vec![0i32; w];
        let mut chroma = vec![(0i32, 0i32); w];
        for y in 0..h {
            let sy = y * div;
            if div == 1 {
                let row = sy * self.strides[0];
                luma.iter_mut().enumerate().for_each(|(x, l)| *l = i32::from(at(0, row + x)));
            } else {
                // Vier Punkte je Block genügen gegen Flimmern und bleiben schnell.
                let half = div / 2;
                let (a, b) = (sy * self.strides[0], (sy + half) * self.strides[0]);
                luma.iter_mut().enumerate().for_each(|(x, l)| {
                    let sx = x * div;
                    let sum: i32 = [a + sx, a + sx + half, b + sx, b + sx + half].iter().map(|i| i32::from(at(0, *i))).sum();
                    *l = (sum + 2) >> 2;
                });
            }
            let cy = sy >> self.sub.1;
            let (ru, rv_) = (cy * self.strides[1], cy * self.strides[2]);
            chroma.iter_mut().enumerate().for_each(|(x, c)| {
                let cx = (x * div) >> self.sub.0;
                *c = (i32::from(at(1, ru + cx)) - 128, i32::from(at(2, rv_ + cx)) - 128);
            });
            pixels.extend(luma.iter().zip(&chroma).map(|(l, (u, v))| {
                let y = (l - y0) * y_mul + 32768;
                let c = |x: i32| (x >> 16).clamp(0, 255) as u8;
                egui::Color32::from_rgb(c(y + rv * v), c(y - gu * u - gv * v), c(y + bu * u))
            }));
        }
        egui::ColorImage::new([w, h], pixels)
    }
}

enum Codec {
    H264(Box<rust_h264::threading::ThreadedDecoder>, usize),
    H265(Box<rust_h265::Decoder>, u8),
    Vp9(Box<rusty_vp9::Vp9Decoder>),
}

/// Kleinste Zeit zuerst: Bilder kommen in Anzeigereihenfolge, gefüttert wird in Dekodierfolge.
struct Pts(f64);
impl PartialEq for Pts {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Pts {}
impl PartialOrd for Pts {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Pts {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0)
    }
}

struct Decoder {
    codec: Codec,
    reader: Reader,
    color: Color,
    /// Nächstes Bild in Dekodierreihenfolge.
    next: usize,
    key_pts: f64,
    pending: BinaryHeap<Pts>,
    out: VecDeque<(f64, RawFrame)>,
    flushed: bool,
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).clamp(1, 6)
}

impl Decoder {
    /// Dekoder, der beim Schlüsselbild `key` anfängt.
    fn new(m: &Movie, key: usize) -> Result<Decoder, String> {
        let mut color = m.color.map(|(matrix, full)| Color::new(matrix, full, m.height.min(m.width) as u32));
        let codec = match m.codec {
            VideoCodec::H264 => {
                let c = rust_h264::nal::parse_avcc_config(&m.config).map_err(|_| unreadable())?;
                let mut d = rust_h264::threading::ThreadedDecoder::new(threads());
                for n in c.sps_nals.iter().chain(&c.pps_nals) {
                    d.decode_nal(n).map_err(|e| unsupported(&format!("H.264: {e}")))?;
                }
                if color.is_none() {
                    if let Some(Ok(i)) = c.sps_nals.first().map(rust_h264::nal::parse_sps_info) {
                        color = Some(Color::new(u16::from(i.matrix), i.full_range, i.height.min(i.width)));
                    }
                }
                Codec::H264(Box::new(d), c.length_size)
            }
            VideoCodec::H265 => {
                let c = &m.config;
                let mut d = rust_h265::Decoder::new().with_display_order().with_threads(threads());
                let length_size = (c.get(21).ok_or_else(unreadable)? & 3) + 1;
                for nal in hvcc_nals(c) {
                    if let Some(n) = rust_h265::nal::parse_nal(nal) {
                        d.decode_nal(&n).map_err(|e| unsupported(&format!("H.265: {e}")))?;
                    }
                }
                Codec::H265(Box::new(d), length_size)
            }
            VideoCodec::Vp9 => Codec::Vp9(Box::default()),
        };
        let color = color.unwrap_or_else(|| Color::new(2, false, m.height.min(m.width) as u32));
        let key_pts = m.samples[key].pts;
        let reader = m.source.open().map_err(|e| e.to_string())?;
        Ok(Decoder { codec, reader, color, next: key, key_pts, pending: BinaryHeap::new(), out: VecDeque::new(), flushed: false })
    }

    /// Ein Paket weiter; fertige Bilder landen in `out`. false = das Video ist zu Ende.
    fn step(&mut self, m: &Movie) -> Result<bool, String> {
        let Some(s) = m.samples.get(self.next).copied() else {
            if !std::mem::replace(&mut self.flushed, true) {
                self.flush();
                return Ok(true);
            }
            return Ok(false);
        };
        self.next += 1;
        // Bilder, die nach dem Einstieg kommen, aber davor gezeigt würden, hängen von Bildern ab,
        // die es hier nicht gibt.
        if s.pts < self.key_pts - 1e-6 && !matches!(self.codec, Codec::Vp9(_)) {
            return Ok(true);
        }
        let data = self.reader.read_at(s.offset, s.size as usize).map_err(|e| e.to_string())?;
        self.pending.push(Pts(s.pts));
        let mut frames = Vec::new();
        // Ein kaputtes Bild hält das Video nicht an: das nächste Schlüsselbild räumt auf.
        match &mut self.codec {
            Codec::H264(d, len) => {
                for n in rust_h264::nal::parse_avcc(&data, *len) {
                    frames.extend(d.decode_nal(&n).unwrap_or_default().into_iter().map(from_h264));
                }
            }
            Codec::H265(d, len) => {
                for n in rust_h265::parse_hvcc(&data, *len) {
                    let _ = d.decode_nal(&n);
                    while let Some(f) = d.next_output() {
                        frames.push(from_h265(f));
                    }
                }
            }
            Codec::Vp9(d) => {
                let _ = d.push(&data, None);
                match d.next_frame() {
                    Ok(f) => frames.push(from_vp9(f)),
                    // Verstecktes oder kaputtes Bild: seine Zeit verfällt.
                    Err(_) => {
                        self.pending.pop();
                    }
                }
            }
        }
        self.take(frames);
        // Mehr als das kann kein Dekoder zurückhalten: verlorene Bilder nicht ewig mitzählen.
        while self.pending.len() > 40 {
            self.pending.pop();
        }
        Ok(true)
    }

    fn flush(&mut self) {
        let mut frames = Vec::new();
        match &mut self.codec {
            Codec::H264(d, _) => frames.extend(d.flush().into_iter().map(from_h264)),
            Codec::H265(d, _) => {
                while let Some(f) = d.flush() {
                    frames.push(from_h265(f));
                }
            }
            Codec::Vp9(_) => {}
        }
        self.take(frames);
    }

    fn take(&mut self, frames: Vec<RawFrame>) {
        for f in frames {
            if let Some(Pts(t)) = self.pending.pop() {
                self.out.push_back((t, f));
            }
        }
    }
}

/// Parametersätze aus dem `hvcC`-Kopf.
fn hvcc_nals(c: &[u8]) -> Vec<&[u8]> {
    let be = |i: usize| Some(usize::from(u16::from_be_bytes([*c.get(i)?, *c.get(i + 1)?])));
    let mut out = Vec::new();
    let mut i = 23;
    for _ in 0..c.get(22).copied().unwrap_or(0) {
        let Some(n) = be(i + 1) else { break };
        i += 3;
        for _ in 0..n {
            let Some(len) = be(i) else { return out };
            let Some(nal) = c.get(i + 2..i + 2 + len) else { return out };
            out.push(nal);
            i += 2 + len;
        }
    }
    out
}

fn from_h264(f: rust_h264::decoder::Frame) -> RawFrame {
    let v = u32::from(f.chroma_format == rust_h264::decoder::ChromaFormat::Yuv420);
    let (w, cw) = (f.width as usize, (f.width as usize).div_ceil(2));
    let planes = [f.y, f.u, f.v];
    RawFrame {
        width: f.width,
        height: f.height,
        planes: if f.bit_depth > 8 { Planes::Le16(planes) } else { Planes::U8(planes) },
        strides: [w, cw, cw],
        sub: (1, v),
        depth: u32::from(f.bit_depth),
    }
}

fn from_h265(f: rust_h265::Frame) -> RawFrame {
    use rust_h265::PixelData::{U16, U8};
    let sub = match f.chroma_format_idc {
        2 => (1, 0),
        3 => (0, 0),
        _ => (1, 1),
    };
    let w = f.width as usize;
    let cw = if sub.0 == 1 { w.div_ceil(2) } else { w };
    let planes = match (f.y, f.u, f.v) {
        (U8(y), U8(u), U8(v)) => Planes::U8([y, u, v]),
        (U16(y), U16(u), U16(v)) => Planes::U16([y, u, v]),
        // Schwarzweiss: die Farbebenen sind leer, `to_image` nimmt dann den neutralen Wert.
        (U8(y), ..) => Planes::U8([y, Vec::new(), Vec::new()]),
        (U16(y), ..) => Planes::U16([y, Vec::new(), Vec::new()]),
    };
    RawFrame { width: f.width, height: f.height, planes, strides: [w, cw, cw], sub, depth: u32::from(f.bit_depth) }
}

fn from_vp9(f: rusty_vp9::DecodedFrame) -> RawFrame {
    let wide = f.bit_depth > 8;
    let mut p = f.planes.into_iter();
    let planes = [p.next().unwrap_or_default(), p.next().unwrap_or_default(), p.next().unwrap_or_default()];
    let stride = |i: usize| f.strides.get(i).copied().unwrap_or(0) / if wide { 2 } else { 1 };
    RawFrame {
        width: f.width,
        height: f.height,
        planes: if wide { Planes::Le16(planes) } else { Planes::U8(planes) },
        strides: [stride(0), stride(1), stride(2)],
        sub: (f.subsampling_x, f.subsampling_y),
        depth: f.bit_depth,
    }
}

// ---------------------------------------------------------------------------------------------
// Abspielen

struct Shared {
    queue: VecDeque<(f64, egui::ColorImage)>,
    seek: Option<f64>,
    /// Zählt Sprünge: Bilder von vor dem letzten Sprung zählen nicht mehr.
    generation: u64,
    /// Stand der Uhr, damit der Dekoder zu späte Bilder überspringen kann.
    now: f64,
    playing: bool,
    /// Gewünschte Pixel der längeren Seite.
    want: u32,
    stop: bool,
    error: Option<String>,
}

struct Pipe {
    state: Mutex<Shared>,
    wake: Condvar,
}

impl Pipe {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Eine laufende oder angehaltene Wiedergabe. Den Takt gibt der Ton an, ohne Ton die Uhr.
pub struct Player {
    pub duration: f64,
    pipe: Arc<Pipe>,
    audio: Option<audio::Player>,
    playing: bool,
    ended: bool,
    speed: f64,
    /// Letzter bekannter Stand und wann er galt.
    anchor: (f64, Instant),
    /// Wann sich der Ton zuletzt bewegt hat (steht er, übernimmt die Uhr).
    audio_moved: Instant,
    /// Nach einem Sprung sofort das nächste Bild zeigen, egal ob es genau passt.
    show_next: bool,
}

impl Player {
    pub fn new(movie: Movie, repaint: impl Fn() + Send + 'static) -> Player {
        let duration = movie.duration;
        let audio = movie.audio.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take().map(|c| audio::Player::from_clip(String::new(), c));
        let state = Shared { queue: VecDeque::new(), seek: Some(0.0), generation: 0, now: 0.0, playing: false, want: 1280, stop: false, error: None };
        let pipe = Arc::new(Pipe { state: Mutex::new(state), wake: Condvar::new() });
        let p = pipe.clone();
        let _ = std::thread::Builder::new().name("video".into()).spawn(move || {
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_loop(&movie, &p, &repaint)));
            if let Err(e) = run.unwrap_or_else(|_| Err(unreadable())) {
                p.lock().error = Some(e);
                repaint();
            }
        });
        let now = Instant::now();
        Player { duration, pipe, audio, playing: false, ended: false, speed: 1.0, anchor: (0.0, now), audio_moved: now, show_next: true }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn error(&self) -> Option<String> {
        self.pipe.lock().error.clone()
    }

    pub fn position(&self) -> f64 {
        let ahead = if self.playing { self.anchor.1.elapsed().as_secs_f64() * self.speed } else { 0.0 };
        // Der Ton meldet sich in Schritten; dazwischen wird höchstens ein Stück weitergezählt.
        let ahead = if self.audio.is_some() { ahead.min(0.12 * self.speed) } else { ahead };
        (self.anchor.0 + ahead).clamp(0.0, self.duration)
    }

    pub fn play(&mut self) {
        if self.ended {
            self.seek(0.0);
        }
        self.playing = true;
        self.anchor.1 = Instant::now();
        self.audio_moved = Instant::now();
        if self.audio.as_mut().is_some_and(|a| a.play().is_err()) {
            // Kein Lautsprecher: das Bild läuft trotzdem.
            self.audio = None;
        }
        let mut s = self.pipe.lock();
        s.playing = true;
        self.pipe.wake.notify_all();
    }

    pub fn pause(&mut self) {
        self.anchor = (self.position(), Instant::now());
        self.playing = false;
        if let Some(a) = &mut self.audio {
            a.pause();
        }
        self.pipe.lock().playing = false;
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause()
        } else {
            self.play()
        }
    }

    pub fn seek(&mut self, t: f64) {
        let t = t.clamp(0.0, self.duration);
        self.ended = false;
        self.anchor = (t, Instant::now());
        self.audio_moved = Instant::now();
        self.show_next = true;
        if let Some(a) = &mut self.audio {
            a.seek(t);
        }
        let mut s = self.pipe.lock();
        s.seek = Some(t);
        s.generation += 1;
        s.now = t;
        s.queue.clear();
        self.pipe.wake.notify_all();
    }

    pub fn set_volume(&mut self, volume: f32, muted: bool) {
        if let Some(a) = &mut self.audio {
            a.set_volume(volume, muted);
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.anchor = (self.position(), Instant::now());
        self.speed = speed.clamp(0.25, 4.0);
        if let Some(a) = &mut self.audio {
            a.set_speed(self.speed);
        }
    }

    /// Wie viele Pixel die längere Seite auf dem Bildschirm hat.
    pub fn set_target(&mut self, px: f32) {
        self.pipe.lock().want = px.clamp(160.0, 4096.0) as u32;
    }

    fn tick(&mut self) {
        if !self.playing {
            return;
        }
        if let Some(a) = &self.audio {
            let p = a.position();
            if (p - self.anchor.0).abs() > 1e-9 {
                self.anchor = (p, Instant::now());
                self.audio_moved = Instant::now();
            } else if self.audio_moved.elapsed() > Duration::from_millis(1500) && a.is_playing() {
                // Die Soundkarte holt nichts ab (abgezogen, blockiert): nach der Uhr weiter.
                self.anchor.1 = Instant::now();
                self.audio = None;
            }
        }
        if self.position() >= self.duration - 1e-3 || self.audio.as_ref().is_some_and(|a| !a.is_playing()) {
            self.pause();
            self.anchor.0 = self.duration;
            self.ended = true;
        }
    }

    /// Das jetzt fällige Bild, falls es ein neues gibt, und wann wieder nachgesehen werden soll.
    pub fn frame(&mut self) -> (Option<egui::ColorImage>, Option<Duration>) {
        self.tick();
        let now = self.position();
        let mut s = self.pipe.lock();
        s.now = now;
        let mut due = None;
        while let Some((t, _)) = s.queue.front() {
            if *t > now + 0.004 && !self.show_next {
                break;
            }
            self.show_next = false;
            due = s.queue.pop_front().map(|(_, i)| i);
        }
        if due.is_some() {
            self.pipe.wake.notify_all();
        }
        let next = if self.playing {
            // Ohne fertiges Bild weckt der Dekoder; die Uhr in der Leiste läuft trotzdem.
            Some(s.queue.front().map_or(Duration::from_millis(100), |(t, _)| Duration::from_secs_f64(((t - now) / self.speed).clamp(0.001, 0.1))))
        } else {
            None
        };
        (due, next)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.pipe.lock().stop = true;
        self.pipe.wake.notify_all();
    }
}

fn decode_loop(m: &Movie, pipe: &Pipe, repaint: &impl Fn()) -> Result<(), String> {
    let mut dec: Option<Decoder> = None;
    let mut generation = 0;
    // Bilder vor dieser Zeit nur dekodieren, nicht umrechnen.
    let mut from = 0.0;
    // Nach einem Sprung zählt das erste Bild als Vorschau.
    let mut preview = false;
    let mut done = false;
    loop {
        let (now, playing, want) = {
            let mut s = pipe.lock();
            loop {
                if s.stop {
                    return Ok(());
                }
                if let Some(t) = s.seek.take() {
                    generation = s.generation;
                    drop(s);
                    let key = m.key_for(t);
                    dec = Some(Decoder::new(m, key)?);
                    from = t;
                    // Liegt das Ziel weit hinter dem Schlüsselbild, überbrückt dieses die Wartezeit.
                    preview = t - m.samples[key].pts > 0.3;
                    done = false;
                    s = pipe.lock();
                    continue;
                }
                if !done && s.queue.len() < QUEUE {
                    break;
                }
                s = pipe.wake.wait(s).unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            (s.now, s.playing, s.want)
        };
        let Some(d) = dec.as_mut() else { return Ok(()) };
        // Kommt der Rechner nicht nach, beim nächsten Schlüsselbild weitermachen.
        if playing {
            let at = m.samples.get(d.next).map_or(f64::MAX, |s| s.pts);
            if now - at > CATCH_UP {
                let key = m.key_for(now);
                if key > d.next {
                    *d = Decoder::new(m, key)?;
                }
            }
        }
        done = !d.step(m)?;
        let last = done || d.flushed;
        while let Some((t, raw)) = d.out.pop_front() {
            let over = t + m.frame <= from + 1e-6 || (playing && t + m.frame < now);
            // Das allerletzte Bild bleibt stehen, auch wenn hinter das Ende gesprungen wurde.
            if over && !preview && !(last && d.out.is_empty()) {
                continue;
            }
            preview = false;
            let img = raw.to_image(divisor(raw.width.max(raw.height), want), d.color);
            let mut s = pipe.lock();
            if s.generation != generation || s.stop {
                break;
            }
            s.queue.push_back((t, img));
            drop(s);
            repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)
    }

    /// Alle Bilder ab der Zeit `t` (Zeit, mittlere Farbe).
    fn frames(m: &Movie, t: f64) -> Vec<(f64, [f32; 3])> {
        let mut d = Decoder::new(m, m.key_for(t)).unwrap();
        let mut out = Vec::new();
        loop {
            let more = d.step(m).unwrap();
            while let Some((t, raw)) = d.out.pop_front() {
                out.push((t, mean(&raw.to_image(1, d.color))));
            }
            if !more {
                return out;
            }
        }
    }

    fn mean(i: &egui::ColorImage) -> [f32; 3] {
        let n = i.pixels().len() as f32;
        let mut s = [0f32; 3];
        for p in i.pixels() {
            for (k, v) in s.iter_mut().enumerate() {
                *v += f32::from(p.to_array()[k]) / n;
            }
        }
        s
    }

    /// Die Testvideos sind 160×90, 2 s, 10 Bilder/s: erst rot, dann (ab 1 s) blau, dazu ein Ton.
    fn check(name: &str, audio: bool) {
        let m = Movie::open(&clip(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!((m.duration - 2.0).abs() < 0.15, "{name}: {}", m.duration);
        assert_eq!((m.width, m.height), (160.0, 90.0), "{name}");
        let f = frames(&m, 0.0);
        assert_eq!(f.len(), 20, "{name}");
        assert!(f.windows(2).all(|w| w[0].0 < w[1].0), "{name}: Reihenfolge");
        for (t, [r, g, b]) in &f {
            let (hi, lo) = if *t < 0.95 { (r, b) } else { (b, r) };
            assert!(*hi > 235.0 && *lo < 20.0 && *g < 20.0, "{name} bei {t}: {r} {g} {b}");
        }
        // Sprung in die zweite Hälfte
        let g = frames(&m, 1.5);
        assert!(g.last().unwrap().1[2] > 235.0, "{name}");
        assert_eq!(m.audio.lock().unwrap().is_some(), audio, "{name}: Ton");
        if let Some(a) = m.audio.lock().unwrap().take() {
            assert!((a.duration() - m.duration).abs() < 0.01, "{name}");
            let w = audio::waveform(a, 10);
            assert!(w.iter().filter(|v| **v > 0.5).count() >= 8, "{name}: {w:?}");
        }
        let p = m.poster(80).unwrap();
        assert_eq!(p.resolution(), [80, 45], "{name}");
    }

    #[test]
    fn h264_mp4() {
        check("h264-aac.mp4", true);
    }

    #[test]
    fn h265_mov() {
        check("h265-10bit.mov", false);
    }

    #[test]
    fn vp9_webm() {
        check("vp9-opus.webm", true);
    }

    #[test]
    fn rotation_from_the_matrix() {
        let m = Movie::open(&clip("h264-hochkant.mp4")).unwrap();
        assert_eq!((m.width, m.height, m.quarter_turns), (90.0, 160.0, 1));
    }

    #[test]
    fn unsupported_and_broken_files_are_errors() {
        assert!(Movie::from_source(Source::Mem(b"kein video".to_vec().into())).is_err());
        assert!(Movie::from_source(Source::Mem(Vec::new().into())).is_err());
        // Abgeschnitten und verfälscht: Fehler oder weniger Bilder, aber nie ein Absturz.
        for name in ["h264-aac.mp4", "vp9-opus.webm", "h265-10bit.mov"] {
            let good = std::fs::read(clip(name)).unwrap();
            for cut in [good.len() / 3, good.len() / 2, good.len() - 10] {
                if let Ok(m) = Movie::from_source(Source::Mem(good[..cut].to_vec().into())) {
                    let _ = m.poster(200);
                }
            }
            let mut bad = good.clone();
            for i in (200..bad.len()).step_by(97) {
                bad[i] ^= 0x5A;
            }
            if let Ok(m) = Movie::from_source(Source::Mem(bad.into())) {
                let _ = m.poster(200);
            }
        }
    }

    #[test]
    fn player_shows_frames_in_time_and_stops() {
        let mut m = Movie::open(&clip("h264-aac.mp4")).unwrap();
        // Ohne Ton, damit der Test ohne Soundkarte gleich läuft.
        *m.audio.get_mut().unwrap() = None;
        let mut p = Player::new(m, || {});
        let wait = |p: &mut Player| {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                if let (Some(i), _) = p.frame() {
                    return mean(&i);
                }
                assert!(Instant::now() < end, "kein Bild");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        assert!(wait(&mut p)[0] > 235.0);
        p.seek(1.5);
        // Erst die Vorschau vom Schlüsselbild, dann das Ziel.
        let end = Instant::now() + Duration::from_secs(20);
        while wait(&mut p)[2] < 235.0 {
            assert!(Instant::now() < end);
        }
        assert!((p.position() - 1.5).abs() < 1e-6);
        p.set_speed(4.0);
        p.play();
        while p.is_playing() {
            p.frame();
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!((p.position() - p.duration).abs() < 1e-6);
        // Noch einmal abspielen fängt vorne an.
        p.play();
        assert!(p.position() < 1.0);
    }
}
