//! Text aus Office-Dateien lesen und gezielt ändern (main/ai/office/zip.ts und text.ts).
//!
//! .docx, .pptx, .xlsx und die OpenDocument-Gegenstücke sind ZIP-Archive voller XML. Der
//! Assistent braucht daraus den Inhalt und die Möglichkeit, eine Stelle zu ersetzen, ohne die
//! Datei neu zu bauen.

use anyhow::{anyhow, bail, Result};
use regex::Regex;
use std::io::{Read, Write};

#[derive(Clone, Debug, PartialEq)]
pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

const SIG_EOCD: u32 = 0x06054b50;
const SIG_CENTRAL: u32 = 0x02014b50;
const SIG_LOCAL: u32 = 0x04034b50;

fn crc32(buf: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb88320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    });
    let mut c = 0xffff_ffffu32;
    for b in buf {
        c = t[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffff_ffff
}

fn u16_at(b: &[u8], i: usize) -> Result<usize> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize).ok_or_else(|| anyhow!("Beschädigtes ZIP-Verzeichnis."))
}
fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| anyhow!("Beschädigtes ZIP-Verzeichnis."))
}

pub fn read_zip(buf: &[u8]) -> Result<Vec<ZipEntry>> {
    if buf.len() < 22 {
        bail!("Das ist keine ZIP-Datei (kein Endverzeichnis gefunden).");
    }
    let mut eocd = None;
    let lowest = (buf.len() as i64 - 22 - 0xffff).max(-1);
    let mut i = buf.len() as i64 - 22;
    while i >= 0 && i > lowest {
        if u32_at(buf, i as usize)? == SIG_EOCD {
            eocd = Some(i as usize);
            break;
        }
        i -= 1;
    }
    let eocd = eocd.ok_or_else(|| anyhow!("Das ist keine ZIP-Datei (kein Endverzeichnis gefunden)."))?;
    let count = u16_at(buf, eocd + 10)?;
    let mut offset = u32_at(buf, eocd + 16)? as usize;
    if count == 0xffff || offset == 0xffff_ffff {
        bail!("ZIP64-Archive werden hier nicht unterstützt.");
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(buf, offset)? != SIG_CENTRAL {
            bail!("Beschädigtes ZIP-Verzeichnis.");
        }
        let method = u16_at(buf, offset + 10)?;
        let comp = u32_at(buf, offset + 20)? as usize;
        let name_len = u16_at(buf, offset + 28)?;
        let extra_len = u16_at(buf, offset + 30)?;
        let comment_len = u16_at(buf, offset + 32)?;
        let local = u32_at(buf, offset + 42)? as usize;
        let name = String::from_utf8_lossy(buf.get(offset + 46..offset + 46 + name_len).ok_or_else(|| anyhow!("Beschädigtes ZIP-Verzeichnis."))?).into_owned();
        if u32_at(buf, local)? != SIG_LOCAL {
            bail!("Beschädigter Eintrag „{name}“.");
        }
        let data_at = local + 30 + u16_at(buf, local + 26)? + u16_at(buf, local + 28)?;
        let raw = buf.get(data_at..data_at + comp).ok_or_else(|| anyhow!("Beschädigter Eintrag „{name}“."))?;
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut d = Vec::new();
                flate2::read::DeflateDecoder::new(raw).read_to_end(&mut d)?;
                d
            }
            m => bail!("„{name}“ ist mit Verfahren {m} gepackt, das kennen wir nicht."),
        };
        out.push(ZipEntry { name, data });
        offset += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

pub fn write_zip(entries: &[ZipEntry]) -> Vec<u8> {
    let mut ordered: Vec<&ZipEntry> = entries.iter().collect();
    // „mimetype“ zuerst und ungepackt (OpenDocument).
    ordered.sort_by_key(|e| e.name != "mimetype");
    let mut locals: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for e in &ordered {
        let name = e.name.as_bytes();
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        let _ = enc.write_all(&e.data);
        let packed = enc.finish().unwrap_or_default();
        let deflate = e.name != "mimetype" && packed.len() < e.data.len();
        let body: &[u8] = if deflate { &packed } else { &e.data };
        let crc = crc32(&e.data);
        let offset = locals.len() as u32;
        let method: u16 = if deflate { 8 } else { 0 };

        let mut local = vec![0u8; 30];
        local[0..4].copy_from_slice(&SIG_LOCAL.to_le_bytes());
        local[4..6].copy_from_slice(&20u16.to_le_bytes());
        local[8..10].copy_from_slice(&method.to_le_bytes());
        local[14..18].copy_from_slice(&crc.to_le_bytes());
        local[18..22].copy_from_slice(&(body.len() as u32).to_le_bytes());
        local[22..26].copy_from_slice(&(e.data.len() as u32).to_le_bytes());
        local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
        locals.extend_from_slice(&local);
        locals.extend_from_slice(name);
        locals.extend_from_slice(body);

        let mut dir = vec![0u8; 46];
        dir[0..4].copy_from_slice(&SIG_CENTRAL.to_le_bytes());
        dir[4..6].copy_from_slice(&20u16.to_le_bytes());
        dir[6..8].copy_from_slice(&20u16.to_le_bytes());
        dir[10..12].copy_from_slice(&method.to_le_bytes());
        dir[16..20].copy_from_slice(&crc.to_le_bytes());
        dir[20..24].copy_from_slice(&(body.len() as u32).to_le_bytes());
        dir[24..28].copy_from_slice(&(e.data.len() as u32).to_le_bytes());
        dir[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        dir[42..46].copy_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&dir);
        central.extend_from_slice(name);
    }
    let dir_at = locals.len() as u32;
    let mut eocd = vec![0u8; 22];
    eocd[0..4].copy_from_slice(&SIG_EOCD.to_le_bytes());
    eocd[8..10].copy_from_slice(&(ordered.len() as u16).to_le_bytes());
    eocd[10..12].copy_from_slice(&(ordered.len() as u16).to_le_bytes());
    eocd[12..16].copy_from_slice(&(central.len() as u32).to_le_bytes());
    eocd[16..20].copy_from_slice(&dir_at.to_le_bytes());
    let mut out = locals;
    out.extend_from_slice(&central);
    out.extend_from_slice(&eocd);
    out
}

/* ---------- Text ---------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfficeKind {
    Docx,
    Pptx,
    Xlsx,
    Odt,
    Ods,
    Odp,
}

pub fn office_kind(ext: &str) -> Option<OfficeKind> {
    match ext.to_lowercase().as_str() {
        "docx" | "docm" => Some(OfficeKind::Docx),
        "pptx" | "pptm" => Some(OfficeKind::Pptx),
        "xlsx" | "xlsm" => Some(OfficeKind::Xlsx),
        "odt" => Some(OfficeKind::Odt),
        "ods" => Some(OfficeKind::Ods),
        "odp" => Some(OfficeKind::Odp),
        _ => None,
    }
}

fn decode(xml: &str) -> String {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"&#(\d+);").unwrap());
    let s = xml.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    let s = re.replace_all(&s, |c: &regex::Captures| c[1].parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default());
    s.replace("&amp;", "&")
}

fn encode(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn part_of(entries: &[ZipEntry], name: &str) -> Option<String> {
    entries.iter().find(|e| e.name == name).map(|e| String::from_utf8_lossy(&e.data).into_owned())
}

fn tag_re(tag: &str) -> Regex {
    let t = regex::escape(tag);
    Regex::new(&format!(r"(<{t}(?:\s[^>]*)?>)([^<]*)(</{t}>)")).unwrap()
}

fn texts_of(xml: &str, tag: &str) -> Vec<String> {
    tag_re(tag).captures_iter(xml).map(|c| decode(&c[2])).collect()
}

fn num_of(name: &str) -> u64 {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d+)\.xml$").unwrap()).captures(name).and_then(|c| c[1].parse().ok()).unwrap_or(0)
}

fn docx_text(entries: &[ZipEntry]) -> Result<String> {
    let xml = part_of(entries, "word/document.xml").ok_or_else(|| anyhow!("In der .docx fehlt word/document.xml."))?;
    Ok(xml.split("</w:p>").map(|p| texts_of(p, "w:t").concat()).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n"))
}

fn pptx_text(entries: &[ZipEntry]) -> Result<String> {
    let re = Regex::new(r"^ppt/slides/slide\d+\.xml$").unwrap();
    let mut slides: Vec<&ZipEntry> = entries.iter().filter(|e| re.is_match(&e.name)).collect();
    if slides.is_empty() {
        bail!("In der .pptx sind keine Folien zu finden.");
    }
    slides.sort_by_key(|e| num_of(&e.name));
    let n = slides.len();
    Ok(slides
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let xml = String::from_utf8_lossy(&s.data);
            let blocks: Vec<String> = xml.split("</p:sp>").map(|sh| texts_of(sh, "a:t").concat()).filter(|t| !t.trim().is_empty()).collect();
            let notes = part_of(entries, &format!("ppt/notesSlides/notesSlide{}.xml", i + 1)).map(|x| texts_of(&x, "a:t").join(" ").trim().to_string()).unwrap_or_default();
            format!("--- Folie {} von {n} ---\n{}{}", i + 1, blocks.join("\n"), if notes.is_empty() { String::new() } else { format!("\n[Notizen] {notes}") })
        })
        .collect::<Vec<_>>()
        .join("\n\n"))
}

fn xlsx_text(entries: &[ZipEntry]) -> Result<String> {
    let strings: Vec<String> = part_of(entries, "xl/sharedStrings.xml").map(|s| s.split("</si>").map(|si| texts_of(si, "t").concat()).collect()).unwrap_or_default();
    let re = Regex::new(r"^xl/worksheets/sheet\d+\.xml$").unwrap();
    let mut sheets: Vec<&ZipEntry> = entries.iter().filter(|e| re.is_match(&e.name)).collect();
    if sheets.is_empty() {
        bail!("In der .xlsx sind keine Blätter zu finden.");
    }
    sheets.sort_by_key(|e| num_of(&e.name));
    let names: Vec<String> = part_of(entries, "xl/workbook.xml")
        .map(|w| Regex::new(r#"<sheet[^>]*name="([^"]*)""#).unwrap().captures_iter(&w).map(|c| decode(&c[1])).collect())
        .unwrap_or_default();
    let cell = Regex::new(r"(?s)<c\b([^>]*)>(.*?)</c>").unwrap();
    let v = Regex::new(r"<v>([^<]*)</v>").unwrap();
    Ok(sheets
        .iter()
        .enumerate()
        .map(|(i, sh)| {
            let xml = String::from_utf8_lossy(&sh.data);
            let rows: Vec<String> = xml
                .split("</row>")
                .map(|row| {
                    cell.captures_iter(row)
                        .map(|c| {
                            let attrs = &c[1];
                            let body = &c[2];
                            let value = v.captures(body).map(|m| m[1].to_string());
                            if attrs.contains("t=\"s\"") {
                                value.and_then(|n| n.parse::<usize>().ok()).and_then(|n| strings.get(n).cloned()).unwrap_or_default()
                            } else if attrs.contains("t=\"inlineStr\"") {
                                texts_of(body, "t").concat()
                            } else {
                                value.map(|v| decode(&v)).unwrap_or_default()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" | ")
                })
                .filter(|r| r.chars().any(|c| !c.is_whitespace() && c != '|'))
                .collect();
            format!("--- Blatt {} ---\n{}", names.get(i).cloned().unwrap_or_else(|| (i + 1).to_string()), rows.join("\n"))
        })
        .collect::<Vec<_>>()
        .join("\n\n"))
}

fn plain_text(xml: &str) -> String {
    static RE: std::sync::OnceLock<[Regex; 2]> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| [Regex::new(r"<[^>]+>").unwrap(), Regex::new(r"[ \t]+").unwrap()]);
    let s = decode(&re[0].replace_all(xml, ""));
    re[1].replace_all(&s, " ").trim().to_string()
}

/// Teilt vor jedem `<tag` (gefolgt von Leerraum oder `>`), das Stück davor fällt weg.
fn split_open<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let needle = format!("<{tag}");
    let mut starts = Vec::new();
    let mut from = 0;
    while let Some(i) = xml[from..].find(&needle) {
        let at = from + i;
        let next = xml[at + needle.len()..].chars().next();
        if matches!(next, Some(c) if c.is_whitespace() || c == '>') {
            starts.push(at + needle.len());
        }
        from = at + needle.len();
    }
    let mut out = Vec::new();
    for (k, s) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map(|n| n - needle.len()).unwrap_or(xml.len());
        out.push(&xml[*s..end]);
    }
    out
}

fn odf_text(kind: OfficeKind, entries: &[ZipEntry]) -> Result<String> {
    let xml = part_of(entries, "content.xml").ok_or_else(|| anyhow!("In der OpenDocument-Datei fehlt content.xml."))?;
    if kind == OfficeKind::Ods {
        let name_re = Regex::new(r#"table:name="([^"]*)""#).unwrap();
        let cell_re = Regex::new(r"(?s)<table:table-cell\b[^>]*>(.*?)</table:table-cell>").unwrap();
        return Ok(split_open(&xml, "table:table")
            .iter()
            .enumerate()
            .map(|(i, sheet)| {
                let name = name_re.captures(sheet).map(|c| c[1].to_string()).unwrap_or_else(|| (i + 1).to_string());
                let rows: Vec<String> = sheet
                    .split("</table:table-row>")
                    .map(|row| cell_re.captures_iter(row).map(|c| plain_text(&c[1])).collect::<Vec<_>>().join(" | "))
                    .filter(|r| r.chars().any(|c| !c.is_whitespace() && c != '|'))
                    .collect();
                format!("--- Blatt {name} ---\n{}", rows.join("\n"))
            })
            .collect::<Vec<_>>()
            .join("\n\n"));
    }
    if kind == OfficeKind::Odp {
        let slides = split_open(&xml, "draw:page");
        let n = slides.len();
        return Ok(slides
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let s = match s.find('>') {
                    Some(p) => &s[p + 1..],
                    None => s,
                };
                let blocks: Vec<String> = s.split("</draw:frame>").map(plain_text).filter(|t| !t.is_empty()).collect();
                format!("--- Folie {} von {n} ---\n{}", i + 1, blocks.join("\n"))
            })
            .collect::<Vec<_>>()
            .join("\n\n"));
    }
    Ok(xml.split("</text:p>").map(plain_text).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n"))
}

pub fn office_text(kind: OfficeKind, entries: &[ZipEntry]) -> Result<String> {
    match kind {
        OfficeKind::Docx => docx_text(entries),
        OfficeKind::Pptx => pptx_text(entries),
        OfficeKind::Xlsx => xlsx_text(entries),
        _ => odf_text(kind, entries),
    }
}

/* ---------- Ändern ---------- */

fn text_parts(kind: OfficeKind, entries: &[ZipEntry]) -> Vec<(usize, &'static str)> {
    let re = match kind {
        OfficeKind::Docx => Regex::new(r"^word/(document|header\d*|footer\d*|footnotes|endnotes)\.xml$").unwrap(),
        OfficeKind::Pptx => Regex::new(r"^ppt/(slides|notesSlides)/\w+\d+\.xml$").unwrap(),
        OfficeKind::Odt | OfficeKind::Ods | OfficeKind::Odp => {
            return entries.iter().enumerate().filter(|(_, e)| e.name == "content.xml").flat_map(|(i, _)| [(i, "text:span"), (i, "text:p")]).collect();
        }
        OfficeKind::Xlsx => Regex::new(r"^xl/sharedStrings\.xml$").unwrap(),
    };
    let tag = match kind {
        OfficeKind::Docx => "w:t",
        OfficeKind::Pptx => "a:t",
        _ => "t",
    };
    entries.iter().enumerate().filter(|(_, e)| re.is_match(&e.name)).map(|(i, _)| (i, tag)).collect()
}

/// Ersetzt über Textläufe hinweg; das Ergebnis landet im ersten beteiligten Lauf.
fn replace_in_part(xml: &str, tag: &str, find: &str, replace: &str) -> (String, usize) {
    struct Run {
        open: String,
        text: Vec<u16>,
        start: usize,
        end: usize,
    }
    let runs: Vec<Run> = tag_re(tag)
        .captures_iter(xml)
        .map(|c| {
            let m = c.get(0).unwrap();
            Run { open: c[1].to_string(), text: decode(&c[2]).encode_utf16().collect(), start: m.start(), end: m.end() }
        })
        .collect();
    if runs.is_empty() || find.is_empty() {
        return (xml.to_string(), 0);
    }
    let mut full: Vec<u16> = Vec::new();
    let spans: Vec<(usize, usize)> = runs
        .iter()
        .map(|r| {
            let s = (full.len(), full.len() + r.text.len());
            full.extend_from_slice(&r.text);
            s
        })
        .collect();
    let f: Vec<u16> = find.encode_utf16().collect();
    let rep: Vec<u16> = replace.encode_utf16().collect();
    let mut hits = Vec::new();
    let mut at = 0;
    while at + f.len() <= full.len() {
        if full[at..at + f.len()] == f[..] {
            hits.push(at);
            at += f.len();
        } else {
            at += 1;
        }
    }
    if hits.is_empty() {
        return (xml.to_string(), 0);
    }
    let mut next: Vec<Vec<u16>> = runs.iter().map(|r| r.text.clone()).collect();
    for &at in &hits {
        let to = at + f.len();
        let mut first = true;
        for i in 0..runs.len() {
            let (from, end) = spans[i];
            if end <= at || from >= to {
                continue;
            }
            let lf = at.saturating_sub(from);
            let lt = (to - from).min(runs[i].text.len());
            // Wie in der Electron-Fassung: Positionen gelten für den ursprünglichen Lauf.
            let cur = &next[i];
            let lf = lf.min(cur.len());
            let lt = lt.min(cur.len()).max(lf);
            let mut v: Vec<u16> = cur[..lf].to_vec();
            if first {
                v.extend_from_slice(&rep);
            }
            v.extend_from_slice(&cur[lt..]);
            next[i] = v;
            first = false;
        }
    }
    let mut out = xml.to_string();
    for i in (0..runs.len()).rev() {
        if next[i] == runs[i].text {
            continue;
        }
        let open = if runs[i].open.contains("xml:space") { runs[i].open.clone() } else { format!("{} xml:space=\"preserve\">", &runs[i].open[..runs[i].open.len() - 1]) };
        let text = String::from_utf16_lossy(&next[i]);
        out = format!("{}{}{}</{}>{}", &out[..runs[i].start], open, encode(&text), tag, &out[runs[i].end..]);
    }
    (out, hits.len())
}

pub struct Replacement {
    pub find: String,
    pub replace: String,
}

pub fn office_replace(kind: OfficeKind, entries: &[ZipEntry], pairs: &[Replacement]) -> Result<(Vec<ZipEntry>, Vec<usize>)> {
    let parts = text_parts(kind, entries);
    if parts.is_empty() {
        bail!("In dieser Datei ist kein änderbarer Text zu finden.");
    }
    let mut counts = vec![0; pairs.len()];
    let mut out = entries.to_vec();
    for (idx, tag) in parts {
        let mut xml = String::from_utf8_lossy(&out[idx].data).into_owned();
        let mut touched = false;
        for (i, p) in pairs.iter().enumerate() {
            let (next, n) = replace_in_part(&xml, tag, &p.find, &p.replace);
            counts[i] += n;
            if n > 0 {
                xml = next;
                touched = true;
            }
        }
        if touched {
            out[idx].data = xml.into_bytes();
        }
    }
    Ok((out, counts))
}

pub fn append_paragraphs(kind: OfficeKind, entries: &[ZipEntry], text: &str) -> Result<Vec<ZipEntry>> {
    let odf = kind == OfficeKind::Odt;
    let part = if odf { "content.xml" } else { "word/document.xml" };
    let closing = if odf { "</office:text>" } else { "</w:body>" };
    let idx = entries.iter().position(|e| e.name == part).ok_or_else(|| anyhow!("In der Datei fehlt {part}."))?;
    let paragraphs: String = text
        .split('\n')
        .map(|l| if odf { format!("<text:p>{}</text:p>", encode(l)) } else { format!("<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", encode(l)) })
        .collect();
    let xml = String::from_utf8_lossy(&entries[idx].data).into_owned();
    if !xml.contains(closing) {
        bail!("Das Dokument hat keinen erkennbaren Textkörper.");
    }
    let next = xml.replacen(closing, &format!("{paragraphs}{closing}"), 1);
    let mut out = entries.to_vec();
    out[idx].data = next.into_bytes();
    Ok(out)
}

pub fn append_row(kind: OfficeKind, entries: &[ZipEntry], cells: &[String]) -> Result<Vec<ZipEntry>> {
    let part = if kind == OfficeKind::Ods { "content.xml" } else { "xl/worksheets/sheet1.xml" };
    let idx = entries.iter().position(|e| e.name == part).ok_or_else(|| anyhow!("In der Datei fehlt {part}."))?;
    let xml = String::from_utf8_lossy(&entries[idx].data).into_owned();
    let next = if kind == OfficeKind::Ods {
        if !xml.contains("</table:table>") {
            bail!("Kein Tabellenblatt gefunden.");
        }
        let row: String = format!(
            "<table:table-row>{}</table:table-row>",
            cells.iter().map(|c| format!("<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", encode(c))).collect::<String>()
        );
        xml.replacen("</table:table>", &format!("{row}</table:table>"), 1)
    } else {
        if !xml.contains("</sheetData>") {
            bail!("Kein Blattinhalt gefunden.");
        }
        let last = Regex::new(r#"<row[^>]*\sr="(\d+)""#).unwrap().captures_iter(&xml).filter_map(|c| c[1].parse::<u64>().ok()).max().unwrap_or(0);
        let no = last + 1;
        let row = format!(
            "<row r=\"{no}\">{}</row>",
            cells
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let name = if i < 26 { ((b'A' + i as u8) as char).to_string() } else { format!("{}{}", (64 + (i / 26) as u8) as char, (b'A' + (i % 26) as u8) as char) };
                    format!("<c r=\"{name}{no}\" t=\"inlineStr\"><is><t>{}</t></is></c>", encode(c))
                })
                .collect::<String>()
        );
        xml.replacen("</sheetData>", &format!("{row}</sheetData>"), 1)
    };
    let mut out = entries.to_vec();
    out[idx].data = next.into_bytes();
    Ok(out)
}

pub fn office_suggest(kind: OfficeKind, entries: &[ZipEntry], find: &str) -> Vec<String> {
    let words: Vec<String> = find.split(|c: char| c.is_whitespace() || c == '|').filter(|w| w.chars().count() >= 4).map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return vec![];
    }
    let mut seen: Vec<String> = Vec::new();
    for (idx, tag) in text_parts(kind, entries) {
        let xml = String::from_utf8_lossy(&entries[idx].data).into_owned();
        for t in texts_of(&xml, tag) {
            let clean = t.trim().to_string();
            if !clean.is_empty() && words.iter().any(|w| clean.to_lowercase().contains(w)) && !seen.contains(&clean) {
                seen.push(clean);
            }
            if seen.len() >= 5 {
                return seen;
            }
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docx(body: &str) -> Vec<ZipEntry> {
        vec![
            ZipEntry { name: "[Content_Types].xml".into(), data: b"<Types/>".to_vec() },
            ZipEntry { name: "word/document.xml".into(), data: format!("<w:document><w:body>{body}</w:body></w:document>").into_bytes() },
        ]
    }

    #[test]
    fn zip_roundtrip_and_docx() {
        let e = docx("<w:p><w:r><w:t>Kommu</w:t></w:r><w:r><w:t>tativität &amp; mehr</w:t></w:r></w:p><w:p><w:r><w:t>Zweiter</w:t></w:r></w:p>");
        let bytes = write_zip(&e);
        let back = read_zip(&bytes).unwrap();
        assert_eq!(back, e);
        assert_eq!(office_text(OfficeKind::Docx, &back).unwrap(), "Kommutativität & mehr\nZweiter");
        let (next, counts) = office_replace(OfficeKind::Docx, &back, &[Replacement { find: "Kommutativität".into(), replace: "Assoziativität".into() }]).unwrap();
        assert_eq!(counts, vec![1]);
        assert_eq!(office_text(OfficeKind::Docx, &next).unwrap(), "Assoziativität & mehr\nZweiter");
        let app = append_paragraphs(OfficeKind::Docx, &next, "Neu <1>").unwrap();
        assert!(office_text(OfficeKind::Docx, &app).unwrap().ends_with("Neu <1>"));
        assert_eq!(office_suggest(OfficeKind::Docx, &app, "Zweiter Absatz"), vec!["Zweiter".to_string()]);
    }

    #[test]
    fn xlsx_rows() {
        let e = vec![
            ZipEntry { name: "xl/sharedStrings.xml".into(), data: b"<sst><si><t>Name</t></si><si><t>Anna</t></si></sst>".to_vec() },
            ZipEntry { name: "xl/workbook.xml".into(), data: b"<sheets><sheet name=\"Liste\" sheetId=\"1\"/></sheets>".to_vec() },
            ZipEntry { name: "xl/worksheets/sheet1.xml".into(), data: b"<sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"><v>3</v></c></row><row r=\"2\"><c r=\"A2\" t=\"s\"><v>1</v></c></row></sheetData>".to_vec() },
        ];
        assert_eq!(office_text(OfficeKind::Xlsx, &e).unwrap(), "--- Blatt Liste ---\nName | 3\nAnna");
        let more = append_row(OfficeKind::Xlsx, &e, &["Bert".into(), "1".into()]).unwrap();
        assert!(office_text(OfficeKind::Xlsx, &more).unwrap().ends_with("Anna\nBert | 1"));
    }
}
