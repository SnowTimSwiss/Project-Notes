//! Farben, Schriften und Abstände — aus `styles.css` der Electron-Fassung übernommen.

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Light,
    Dark,
}

/// Die Farbrollen aus `:root` bzw. `:root[data-theme='dark']`.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub mode: Mode,
    pub bg: Color32,
    pub surface: Color32,
    pub surface2: Color32,
    pub paper: Color32,
    pub text: Color32,
    pub accent: Color32,
    pub accent600: Color32,
    pub accent700: Color32,
    pub accent_tint: Color32,
    pub divider: Color32,
    pub divider_soft: Color32,
    pub hover: Color32,
    pub hover_strong: Color32,
    pub dim: Color32,
}

/// `color-mix(in srgb, a p%, transparent)` → Farbe a mit Deckkraft p.
pub fn mix_t(c: Color32, p: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (p * 255.0).round() as u8)
}

/// `color-mix(in srgb, a p%, b)`.
pub fn mix(a: Color32, p: f32, b: Color32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 * p + y as f32 * (1.0 - p)).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Hintergrund der Notizbuch-Leiste: hell deutlich grauer als die Seite.
pub fn side_bg(p: &Palette) -> Color32 {
    if p.paper.r() > 128 { mix(p.surface2, 0.75, p.bg) } else { p.bg }
}

/// Hintergrund der Seitenliste, des Assistenten und der Datei-Navigation: zwischen Leiste und Seite.
pub fn list_bg(p: &Palette) -> Color32 {
    if p.paper.r() > 128 { mix(p.surface, 0.8, p.paper) } else { mix(p.paper, 0.6, p.bg) }
}

/// Ecken: kleine Elemente (Zeilen, Knöpfe), Karten und Felder, Fenster und Dialoge.
pub const R_SM: f32 = 6.0;
pub const R_MD: f32 = 8.0;
pub const R_LG: f32 = 12.0;

pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Palette {
    pub fn light() -> Palette {
        let text = hex(0x1f1f22);
        Palette {
            mode: Mode::Light,
            bg: hex(0xf7f6f4),
            surface: hex(0xf0efec),
            surface2: hex(0xe7e5e1),
            paper: hex(0xffffff),
            text,
            accent: hex(0xe8371f),
            accent600: hex(0xcf2f19),
            accent700: hex(0xb9281a),
            accent_tint: hex(0xfdecea),
            divider: mix_t(text, 0.22),
            divider_soft: mix_t(text, 0.09),
            hover: mix_t(text, 0.05),
            hover_strong: mix_t(text, 0.09),
            dim: mix_t(text, 0.66),
        }
    }
    pub fn dark() -> Palette {
        let text = hex(0xececef);
        Palette {
            mode: Mode::Dark,
            bg: hex(0x141518),
            surface: hex(0x24252a),
            surface2: hex(0x2c2d33),
            paper: hex(0x1b1c20),
            text,
            accent: hex(0xff5a3c),
            accent600: hex(0xff755c),
            accent700: hex(0xff9d89),
            accent_tint: hex(0x3a1d19),
            divider: mix_t(text, 0.22),
            divider_soft: mix_t(text, 0.09),
            hover: mix_t(text, 0.05),
            hover_strong: mix_t(text, 0.09),
            dim: mix_t(text, 0.55),
        }
    }
    pub fn dark_mode(&self) -> bool {
        self.mode == Mode::Dark
    }

    /// Füllung eines Akzent-Knopfs. Hell etwas dunkler als der Akzent, damit weisse Schrift
    /// mindestens 4,5:1 erreicht (WCAG AA); dunkel bleibt der helle Akzent.
    pub fn btn_fill(&self, hover: bool) -> Color32 {
        match (self.dark_mode(), hover) {
            (false, false) => self.accent600,
            (false, true) => self.accent700,
            (true, false) => self.accent,
            (true, true) => self.accent600,
        }
    }

    /// Schrift und Symbole auf `btn_fill`: hell weiss, dunkel fast schwarz (5,9:1 statt 3,1:1).
    pub fn on_btn(&self) -> Color32 {
        if self.dark_mode() { hex(0x141518) } else { Color32::WHITE }
    }

    /// Rahmen von Knöpfen und Eingabefeldern: mindestens 3:1 zum Untergrund (WCAG 1.4.11).
    /// Trennlinien und Kartenränder bleiben bewusst leiser (`divider`, `divider_soft`).
    pub fn control(&self) -> Color32 {
        mix_t(self.text, if self.dark_mode() { 0.50 } else { 0.55 })
    }
}

/// CSS `filter: invert(1) hue-rotate(180deg)`.
pub fn invert_hue(c: Color32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let (r, g, b) = (1.0 - r as f32 / 255.0, 1.0 - g as f32 / 255.0, 1.0 - b as f32 / 255.0);
    let nr = -0.574 * r + 1.430 * g + 0.144 * b;
    let ng = 0.426 * r + 0.430 * g + 0.144 * b;
    let nb = 0.426 * r + 1.430 * g - 0.856 * b;
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(q(nr), q(ng), q(nb), a)
}

/// `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()/rgba()` und ein paar Namen.
pub fn parse_css_color(s: &str) -> Option<Color32> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        return match h.len() {
            3 => Some(Color32::from_rgb(v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17)),
            4 => Some(Color32::from_rgba_unmultiplied(v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17, v(3, 1)? * 17)),
            6 => Some(Color32::from_rgb(v(0, 2)?, v(2, 2)?, v(4, 2)?)),
            8 => Some(Color32::from_rgba_unmultiplied(v(0, 2)?, v(2, 2)?, v(4, 2)?, v(6, 2)?)),
            _ => None,
        };
    }
    if let Some(inner) = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb(")) {
        let inner = inner.trim_end_matches(')');
        let parts: Vec<f32> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .filter_map(|p| {
                if let Some(pc) = p.strip_suffix('%') {
                    pc.parse::<f32>().ok().map(|v| v / 100.0)
                } else {
                    p.parse::<f32>().ok()
                }
            })
            .collect();
        if parts.len() >= 3 {
            let a = parts.get(3).copied().unwrap_or(1.0);
            let a = if a <= 1.0 { a } else { a / 255.0 };
            return Some(Color32::from_rgba_unmultiplied(parts[0] as u8, parts[1] as u8, parts[2] as u8, (a * 255.0) as u8));
        }
        return None;
    }
    Some(match s.as_str() {
        "black" => Color32::BLACK,
        "white" => Color32::WHITE,
        "red" => hex(0xff0000),
        "green" => hex(0x008000),
        "blue" => hex(0x0000ff),
        "yellow" => hex(0xffff00),
        "orange" => hex(0xffa500),
        "purple" => hex(0x800080),
        "gray" | "grey" => hex(0x808080),
        "transparent" => Color32::TRANSPARENT,
        _ => return None,
    })
}

/* ---------- Schriften ---------- */

pub const BOLD: &str = "bold";
pub const SEMIBOLD: &str = "semibold";
pub const ITALIC: &str = "italic";
pub const BOLD_ITALIC: &str = "bolditalic";

pub fn family(bold: bool, italic: bool) -> FontFamily {
    match (bold, italic) {
        (false, false) => FontFamily::Proportional,
        (true, false) => FontFamily::Name(BOLD.into()),
        (false, true) => FontFamily::Name(ITALIC.into()),
        (true, true) => FontFamily::Name(BOLD_ITALIC.into()),
    }
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Systemschriften als Rückfall für Zeichen, die Inter nicht hat (Symbole, CJK, Emoji).
/// Die Dateien werden eingeblendet statt gelesen: Eine CJK-Schrift hat schnell 20 MB, davon
/// braucht man meist nur ein paar Seiten.
fn load_font(path: &std::path::Path) -> Option<&'static [u8]> {
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: Schriftdateien werden beim Aktualisieren ersetzt, nicht überschrieben; die
    // Einblendung lebt bis zum Programmende (absichtlich geleakt).
    match unsafe { memmap2::Mmap::map(&file) } {
        Ok(m) => Some(&**Box::leak(Box::new(m))),
        Err(_) => std::fs::read(path).ok().map(|b| &*Box::leak(b.into_boxed_slice())),
    }
}

fn load_fonts(paths: &[String]) -> Vec<&'static [u8]> {
    paths.iter().filter_map(|p| load_font(std::path::Path::new(p))).collect()
}

/// Pfade der Rückfallschriften auf diesem System.
fn fallback_paths() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        // msyh hat Han und Kana, aber kein Hangul (malgun); meiryo springt für Kana ein, wenn die
        // chinesischen Schriften fehlen.
        ["seguisym.ttf", "segoeui.ttf", "msyh.ttc", "malgun.ttf", "meiryo.ttc", "seguiemj.ttf"]
            .iter()
            .map(|f| format!("C:\\Windows\\Fonts\\{f}"))
            .collect()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // Die Abfragen laufen gleichzeitig; jede startet fc-match einzeln. Ohne „family“ zählt jede
        // Antwort: Nicht jedes System hat Noto, aber meist irgendeine Schrift für die Sprache.
        let queries: [(&str, Option<&str>); 5] = [
            ("DejaVu Sans", Some("dejavu")),
            ("Noto Sans Symbols2", Some("noto")),
            ("Noto Sans CJK SC", Some("noto")),
            (":lang=ja", None),
            (":lang=ko", None),
        ];
        let mut found: Vec<Option<String>> = std::thread::scope(|s| {
            let hs: Vec<_> = queries
                .into_iter()
                .map(|(pattern, family)| {
                    s.spawn(move || {
                        let o = std::process::Command::new("fc-match").arg("-f").arg("%{file}").arg(pattern).output().ok()?;
                        let path = String::from_utf8_lossy(&o.stdout).to_string();
                        let lower = path.to_lowercase();
                        let wanted = family.is_none_or(|f| lower.contains(f));
                        (wanted && (lower.ends_with(".ttf") || lower.ends_with(".otf") || lower.ends_with(".ttc"))).then_some(path)
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().ok().flatten()).collect()
        });
        let mut seen = std::collections::HashSet::new();
        found.retain(|p| p.as_ref().is_some_and(|p| seen.insert(p.clone())));
        found.into_iter().flatten().collect()
    }
    #[cfg(target_os = "macos")]
    Vec::new()
}

const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
const INTER_ITALIC: &[u8] = include_bytes!("../../assets/fonts/Inter-Italic.ttf");
const INTER_BOLDITALIC: &[u8] = include_bytes!("../../assets/fonts/Inter-BoldItalic.ttf");

/// Mitgelieferte Schriften, die man pro Textstelle wählen kann. Fest eingebaut, damit Text auf
/// jedem Gerät gleich umbricht. Je Zeile: normal, fett, kursiv, fett-kursiv.
const FACES: [(&str, [&str; 4], [&[u8]; 4]); 3] = [
    (
        "serif",
        ["serif", "serif-b", "serif-i", "serif-bi"],
        [
            include_bytes!("../../assets/fonts/PTSerif-Regular.ttf"),
            include_bytes!("../../assets/fonts/PTSerif-Bold.ttf"),
            include_bytes!("../../assets/fonts/PTSerif-Italic.ttf"),
            include_bytes!("../../assets/fonts/PTSerif-BoldItalic.ttf"),
        ],
    ),
    (
        "mono",
        ["mono", "mono-b", "mono-i", "mono-bi"],
        [
            include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
            include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf"),
            include_bytes!("../../assets/fonts/JetBrainsMono-Italic.ttf"),
            include_bytes!("../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
        ],
    ),
    // Die Handschrift gibt es nur in einem Schnitt.
    ("hand", ["hand", "hand", "hand", "hand"], [include_bytes!("../../assets/fonts/PatrickHand-Regular.ttf"); 4]),
];

/// Familie für eine gewählte Schrift (`None` = Inter).
pub fn face(font: Option<&str>, bold: bool, italic: bool) -> FontFamily {
    let i = usize::from(bold) + 2 * usize::from(italic);
    match FACES.iter().find(|f| Some(f.0) == font) {
        Some(f) if f.0 == "mono" && i == 0 => FontFamily::Monospace,
        Some(f) => FontFamily::Name(f.1[i].into()),
        None => family(bold, italic),
    }
}

/// Die eingebaute Schrift einer Familie (für den PDF-Export); `None` für unbekannte Familien.
pub fn font_bytes(family: &FontFamily) -> Option<&'static [u8]> {
    Some(match family {
        FontFamily::Proportional => INTER_REGULAR,
        FontFamily::Monospace => FACES[1].2[0],
        FontFamily::Name(n) => match n.as_ref() {
            name if FACES.iter().any(|f| f.1.contains(&name)) => {
                let f = FACES.iter().find(|f| f.1.contains(&name))?;
                f.2[f.1.iter().position(|n| *n == name)?]
            }
            BOLD => INTER_BOLD,
            SEMIBOLD => INTER_SEMIBOLD,
            ITALIC => INTER_ITALIC,
            BOLD_ITALIC => INTER_BOLDITALIC,
            _ => return None,
        },
    })
}

/// Setzt Inter und die Systemschriften für seltene Zeichen. Unter Linux ist das Suchen teuer
/// (fc-match, mehrere Prozesse): Die Pfade vom letzten Mal stehen in einer Datei und gelten
/// sofort. Ob sie noch stimmen, prüft ein Thread, wenn der Start vorbei ist. So werden die
/// Schriften beim Start nur einmal gerastert.
pub fn install_fonts(ctx: &egui::Context) {
    if cfg!(not(all(unix, not(target_os = "macos")))) {
        ctx.set_fonts(font_definitions(&load_fonts(&fallback_paths())));
        return;
    }
    let cache = pn_core::platform::user_data_dir().join("fallback-fonts.txt");
    let known: Option<Vec<String>> = std::fs::read_to_string(&cache).ok().map(|s| s.lines().map(String::from).collect());
    ctx.set_fonts(font_definitions(&load_fonts(known.as_deref().unwrap_or_default())));
    let c = ctx.clone();
    let _ = std::thread::Builder::new().name("schriften".into()).spawn(move || {
        if known.is_some() {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        let paths = fallback_paths();
        if known.as_ref() == Some(&paths) {
            return;
        }
        let _ = pn_core::fsutil::write_atomic(&cache, &paths.join("\n"));
        if !paths.is_empty() || known.is_some() {
            c.set_fonts(font_definitions(&load_fonts(&paths)));
            c.request_repaint();
        }
    });
}

/// Wie [`install_fonts`], aber alles sofort (für Tests, die feste Schriften brauchen).
#[cfg(test)]
pub fn install_fonts_now(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions(&load_fonts(&fallback_paths())));
}

fn font_definitions(fallbacks: &[&'static [u8]]) -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let add = |fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(&mut fonts, "inter", INTER_REGULAR);
    add(&mut fonts, "inter-bold", INTER_BOLD);
    add(&mut fonts, "inter-semibold", INTER_SEMIBOLD);
    add(&mut fonts, "inter-italic", INTER_ITALIC);
    add(&mut fonts, "inter-bolditalic", INTER_BOLDITALIC);
    let mut fallback = Vec::new();
    for (i, b) in fallbacks.iter().enumerate() {
        let name = format!("sys{i}");
        fonts.font_data.insert(name.clone(), Arc::new(FontData::from_static(b)));
        fallback.push(name);
    }
    let chain = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, chain("inter"));
    for (_, names, bytes) in &FACES {
        for (name, b) in names.iter().zip(bytes) {
            add(&mut fonts, name, b);
            // Zeichen, die der Schrift fehlen, kommen aus Inter und den Systemschriften.
            let mut v = chain(name);
            v.insert(1, "inter".into());
            fonts.families.insert(FontFamily::Name((*name).into()), v);
        }
    }
    let mut mono = chain("mono");
    mono.insert(1, "inter".into());
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts.families.insert(FontFamily::Name(BOLD.into()), chain("inter-bold"));
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), chain("inter-semibold"));
    fonts.families.insert(FontFamily::Name(ITALIC.into()), chain("inter-italic"));
    fonts.families.insert(FontFamily::Name(BOLD_ITALIC.into()), chain("inter-bolditalic"));
    fonts
}

pub fn apply_style(ctx: &egui::Context, p: &Palette) {
    let mut v = if p.dark_mode() { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.paper;
    v.extreme_bg_color = p.paper;
    v.faint_bg_color = p.surface;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent700;
    v.selection.bg_fill = mix_t(p.accent, 0.25);
    v.selection.stroke = egui::Stroke::new(1.0, p.accent);
    v.window_corner_radius = egui::CornerRadius::same(12);
    v.menu_corner_radius = egui::CornerRadius::same(9);
    v.window_stroke = egui::Stroke::new(1.0, p.divider_soft);
    v.window_shadow = egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(if p.dark_mode() { 110 } else { 34 }) };
    v.popup_shadow = v.window_shadow;
    v.text_cursor.stroke = egui::Stroke::new(1.5, p.text);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = egui::CornerRadius::same(6);
        w.fg_stroke.color = p.text;
    }
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.divider_soft);
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_fill = p.surface;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, p.control());
    v.widgets.hovered.weak_bg_fill = p.hover;
    v.widgets.hovered.bg_fill = p.hover_strong;
    v.widgets.hovered.bg_stroke = egui::Stroke::NONE;
    v.widgets.active.weak_bg_fill = p.hover_strong;
    v.widgets.active.bg_fill = p.hover_strong;
    v.widgets.active.bg_stroke = egui::Stroke::NONE;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 4.0);
        s.spacing.interact_size.y = 22.0;
        s.text_styles.insert(egui::TextStyle::Body, body(14.0));
        s.text_styles.insert(egui::TextStyle::Button, body(13.0));
        s.text_styles.insert(egui::TextStyle::Small, body(11.5));
        s.text_styles.insert(egui::TextStyle::Heading, bold(20.0));
        s.text_styles.insert(egui::TextStyle::Monospace, body(13.0));
        s.interaction.selectable_labels = false;
    });
}
