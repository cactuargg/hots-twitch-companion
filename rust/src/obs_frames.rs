//! Native RGBA sources for OBS. Keep each canvas size constant so that hiding
//! and restoring a source never changes its crop, anchor or scene transform.
use crate::journal::Preferences;
use ab_glyph::FontArc;
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{
    codecs::png::{CompressionType, FilterType, PngEncoder},
    imageops, ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, Rgba, RgbaImage,
};
use imageproc::drawing::{draw_filled_rect_mut, draw_line_segment_mut, draw_text_mut, text_size};
use imageproc::rect::Rect;
use serde_json::Value;
use std::{io::Cursor, path::PathBuf, sync::OnceLock};

pub(crate) const SCORE_SIZE: (u32, u32) = (800, 160);
pub(crate) const LOBBY_SIZE: (u32, u32) = (720, 936);
pub(crate) const MASK_SIZE: (u32, u32) = (1280, 720);

type Ink = Rgba<u8>;
const WHITE: Ink = Rgba([243, 246, 255, 255]);
const SOFT: Ink = Rgba([177, 191, 219, 255]);
const CYAN: Ink = Rgba([114, 220, 255, 255]);
const PINK: Ink = Rgba([255, 145, 178, 255]);
const VIOLET: Ink = Rgba([185, 164, 255, 255]);
const MINT: Ink = Rgba([111, 228, 201, 255]);
const EDGE: Ink = Rgba([51, 63, 94, 255]);

fn canvas((w, h): (u32, u32)) -> RgbaImage {
    RgbaImage::new(w, h)
}

fn png(frame: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            frame.as_raw(),
            frame.width(),
            frame.height(),
            ExtendedColorType::Rgba8,
        )?;
    Ok(bytes)
}

fn fonts() -> Result<&'static Fonts> {
    static FONTS: OnceLock<Option<Fonts>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let root = std::env::var_os("WINDIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("C:/Windows"))
                .join("Fonts");
            let load = |paths: &[&str]| {
                paths.iter().find_map(|file| {
                    let data = std::fs::read(root.join(file)).ok()?;
                    FontArc::try_from_vec(data).ok()
                })
            };
            let regular = load(&[
                "segoeui.ttf",
                "arial.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ])?;
            let bold = load(&[
                "segoeuib.ttf",
                "arialbd.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            ])
            .unwrap_or_else(|| regular.clone());
            Some(Fonts { regular, bold })
        })
        .as_ref()
        .context("Segoe UI or Arial is required for OBS text")
}

struct Fonts {
    regular: FontArc,
    bold: FontArc,
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

// Measure the glyphs before drawing. No byte slicing of Russian names.
// Reserve the column width even when a long name requires an ellipsis.
fn text(
    frame: &mut RgbaImage,
    font: &FontArc,
    content: &str,
    area: (i32, i32, u32),
    align: Align,
    size: f32,
    ink: Ink,
) {
    let (x, y, width) = area;
    let mut visible: String = content
        .chars()
        .filter(|ch| !ch.is_control())
        .take(96)
        .collect();
    if text_size(size, font, &visible).0 > width {
        while visible.pop().is_some() {
            if text_size(size, font, &visible).0 + text_size(size, font, "…").0 <= width {
                visible.push('…');
                break;
            }
        }
    }
    let spare = width.saturating_sub(text_size(size, font, &visible).0) as i32;
    let dx = match align {
        Align::Left => 0,
        Align::Center => spare / 2,
        Align::Right => spare,
    };
    // A soft keyline keeps light text readable over bright gameplay.
    draw_text_mut(
        frame,
        Rgba([4, 7, 17, 168]),
        x + dx,
        y + 2,
        size,
        font,
        &visible,
    );
    draw_text_mut(frame, ink, x + dx, y, size, font, &visible);
}

fn rect(frame: &mut RgbaImage, x: i32, y: i32, w: u32, h: u32, ink: Ink) {
    if w > 0 && h > 0 {
        draw_filled_rect_mut(frame, Rect::at(x, y).of_size(w, h), ink);
    }
}

fn line(frame: &mut RgbaImage, a: (i32, i32), b: (i32, i32), ink: Ink) {
    draw_line_segment_mut(
        frame,
        (a.0 as f32, a.1 as f32),
        (b.0 as f32, b.1 as f32),
        ink,
    );
}

fn panel(frame: &mut RgbaImage, width: u32, height: u32, minimal: bool) {
    // Chamfered corners, dark indigo at the leading edge and navy on the right.
    let cut: u32 = if minimal { 3 } else { 12 };
    for y in 0..height {
        let inset = cut.saturating_sub(y.min(height - 1 - y));
        for x in inset..(width - inset) {
            let shade = (20 * (width - x) / width + 9 * (height - y) / height) as u8;
            let ink = if minimal {
                Rgba([10, 15, 29, 215])
            } else if x == inset || x + inset + 1 == width || y == 0 || y + 1 == height {
                Rgba([92, 102, 158, 238])
            } else {
                Rgba([11 + shade / 2, 17 + shade / 3, 35 + shade, 246])
            };
            frame.put_pixel(x, y, ink);
        }
    }
}

fn color(v: &Value, fallback: Ink) -> Ink {
    let Some(hex) = v.as_str().and_then(|s| s.strip_prefix('#')) else {
        return fallback;
    };
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return fallback;
    }
    match u32::from_str_radix(hex, 16) {
        Ok(rgb) => Rgba([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]),
        Err(_) => fallback,
    }
}

fn percent(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| (0.0..=100.0).contains(n))
}

pub(crate) fn render_score(state: &Value, ru: bool) -> Result<Vec<u8>> {
    let mut frame = canvas(SCORE_SIZE);
    let prefs = &state["preferences"];
    if prefs["enabled"] != true {
        return png(&frame);
    }
    let f = fonts()?;
    let minimal = prefs["style"] == "minimal";
    let labels = prefs["labels"] != false;
    let chance = percent(&state["chance"]["percent"])
        .filter(|_| state["chance"]["visibleForMS"].as_i64().unwrap_or(0) > 0);
    let unit: u32 = if minimal { 184 } else { 218 };
    let height: u32 = if minimal { 124 } else { 152 };
    let width = 2 * unit + if chance.is_some() { 320 } else { 0 };
    let mut card = canvas((width, height));
    if prefs["backdrop"] != false {
        panel(&mut card, width, height, minimal);
    }
    let sides = [
        (
            "wins",
            if ru { "ПОБЕДЫ" } else { "WINS" },
            color(&prefs["winColor"], CYAN),
        ),
        (
            "losses",
            if ru { "ПОРАЖЕНИЯ" } else { "LOSSES" },
            color(&prefs["lossColor"], PINK),
        ),
    ];
    let center = height as i32 / 2;
    for (i, (key, label, ink)) in sides.into_iter().enumerate() {
        let left = (i as u32 * unit) as i32;
        let count = state[key].as_u64().unwrap_or_default();
        let value = count.to_string();
        let size = if minimal { 70.0_f32 } else { 88.0_f32 };
        let measured = text_size(size, &f.bold, &value).0.max(1);
        let size = size * ((unit - 40) as f32 / measured as f32).min(1.0);
        let y = center - (size / 2.0) as i32 - if labels { 16 } else { 0 };
        text(
            &mut card,
            &f.bold,
            &value,
            (left + 14, y, unit - 28),
            Align::Center,
            size,
            ink,
        );
        if labels {
            text(
                &mut card,
                &f.bold,
                label,
                (left + 8, height as i32 - 46, unit - 16),
                Align::Center,
                24.0,
                SOFT,
            );
        }
        if !minimal {
            rect(&mut card, left + 36, height as i32 - 6, unit - 72, 4, ink);
        }
    }
    for i in 0..3 {
        line(
            &mut card,
            (unit as i32 + 8 + i, center - 27),
            (unit as i32 - 9 + i, center + 27),
            SOFT,
        );
    }
    if let Some(chance) = chance {
        let start = (unit * 2) as i32;
        rect(&mut card, start, 20, 2, height - 40, EDGE);
        let label = if ru {
            "ШАНС ПОБЕДЫ"
        } else {
            "WIN ESTIMATE"
        };
        text(
            &mut card,
            &f.bold,
            label,
            (start + 8, center - 48, 304),
            Align::Center,
            22.0,
            SOFT,
        );
        text(
            &mut card,
            &f.bold,
            &format!("{chance:.0}%"),
            (start + 8, center - 28, 304),
            Align::Center,
            57.0,
            VIOLET,
        );
        rect(&mut card, start + 61, center + 40, 198, 5, EDGE);
        rect(
            &mut card,
            start + 61,
            center + 40,
            (1.98 * chance).round() as u32,
            5,
            VIOLET,
        );
    }
    // Rasterize at the maximum setting, then downsample, anchoring upper left.
    let scale = prefs["scale"].as_u64().unwrap_or(100).clamp(50, 200) as u32;
    let card = imageops::resize(
        &card,
        width * scale / 200,
        height * scale / 200,
        imageops::FilterType::Triangle,
    );
    imageops::overlay(&mut frame, &card, 4, 4);
    png(&frame)
}

fn name<'a>(v: &'a Value, fallback: &'a str) -> &'a str {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

fn rate(stats: &Value, ru: bool) -> String {
    if stats["games"].as_u64().unwrap_or(0) == 0 {
        return "—".into();
    }
    let Some(value) = percent(&stats["winRate"]) else {
        return "—".into();
    };
    let label = format!("{value:.1}%");
    if ru {
        label.replace('.', ",")
    } else {
        label
    }
}

fn games(stats: &Value, ru: bool) -> String {
    let n = stats["games"].as_u64().unwrap_or(0);
    let noun = match (ru, n % 100, n % 10) {
        (true, 11..=14, _) => "игр",
        (true, _, 1) => "игра",
        (true, _, 2..=4) => "игры",
        (true, _, _) => "игр",
        (false, _, _) if n == 1 => "game",
        _ => "games",
    };
    format!("{n} {noun}")
}

fn mode(id: &Value, ru: bool) -> &'static str {
    match id.as_u64() {
        Some(50091) => "Storm League",
        Some(50001) => {
            if ru {
                "Быстрая игра"
            } else {
                "Quick Match"
            }
        }
        Some(50051) => {
            if ru {
                "Без рейтинга"
            } else {
                "Unranked Draft"
            }
        }
        Some(50101) => "ARAM",
        _ => {
            if ru {
                "Другой режим"
            } else {
                "Other mode"
            }
        }
    }
}

pub(crate) fn render_lobby(widget: &Value, ru: bool) -> Result<Vec<u8>> {
    let mut frame = canvas(LOBBY_SIZE);
    if widget["enabled"] != true {
        return png(&frame);
    }
    let f = fonts()?;
    let tr = |en: &'static str, local: &'static str| if ru { local } else { en };
    let live = widget["phase"] == "live" && widget["streamer"].is_object();
    let familiar = widget["familiar"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let rows = &familiar[..familiar.len().min(9)];
    let height = if live {
        318 + 64 * rows.len().max(1) as u32
    } else {
        124
    };
    panel(&mut frame, 716, height, false);
    rect(&mut frame, 0, 20, 6, 32, VIOLET);
    text(
        &mut frame,
        &f.bold,
        tr("LOBBY STATS", "СТАТИСТИКА ЛОББИ"),
        (30, 18, 360),
        Align::Left,
        23.0,
        VIOLET,
    );
    if !live {
        let message = if widget["phase"] == "unavailable" {
            tr("Statistics unavailable", "Статистика недоступна")
        } else {
            tr("Waiting for the next match", "Ожидание следующего матча")
        };
        text(
            &mut frame,
            &f.regular,
            message,
            (30, 61, 650),
            Align::Left,
            28.0,
            WHITE,
        );
        return png(&frame);
    }

    text(
        &mut frame,
        &f.regular,
        mode(&widget["mode"], ru),
        (400, 18, 284),
        Align::Right,
        23.0,
        SOFT,
    );
    let me = &widget["streamer"];
    let confirmed = me["onHero"].is_object() && widget["heroPending"] != true;
    let stats = if confirmed {
        &me["onHero"]
    } else {
        &me["overall"]
    };
    let title = name(&me["name"], tr("Streamer", "Стример"));
    let hero = name(
        &me["hero"],
        tr("Hero not confirmed", "Герой не подтверждён"),
    );
    text(
        &mut frame,
        &f.bold,
        title,
        (29, 55, 418),
        Align::Left,
        43.0,
        WHITE,
    );
    text(
        &mut frame,
        &f.regular,
        hero,
        (31, 108, 419),
        Align::Left,
        28.0,
        CYAN,
    );
    text(
        &mut frame,
        &f.bold,
        &rate(stats, ru),
        (458, 49, 228),
        Align::Right,
        52.0,
        MINT,
    );
    let scope = if confirmed {
        tr("On hero", "На герое")
    } else {
        tr("All heroes", "Все герои")
    };
    let sample = format!("{scope} · {}", games(stats, ru));
    text(
        &mut frame,
        &f.regular,
        &sample,
        (385, 110, 301),
        Align::Right,
        21.0,
        SOFT,
    );
    rect(&mut frame, 30, 153, 655, 1, EDGE);

    let estimate = &widget["estimate"];
    let heading = tr("Win estimate", "Шанс победы");
    let (main, detail) = if let Some(chance) = percent(&estimate["percent"]) {
        let count = estimate["matches"].as_u64().unwrap_or(0);
        let covered = estimate["coverage"].as_u64().unwrap_or(0).min(10);
        let info = if ru {
            format!("Матчей {count}  ·  Учтено {covered}/10")
        } else {
            format!("{count} matches  ·  Coverage {covered}/10")
        };
        (format!("{heading}   {chance:.0}%"), info)
    } else {
        (
            heading.to_owned(),
            tr("Insufficient data", "Недостаточно данных").to_owned(),
        )
    };
    text(
        &mut frame,
        &f.bold,
        &main,
        (30, 170, 315),
        Align::Left,
        27.0,
        VIOLET,
    );
    text(
        &mut frame,
        &f.regular,
        &detail,
        (350, 173, 335),
        Align::Right,
        21.0,
        SOFT,
    );
    rect(&mut frame, 30, 213, 655, 1, EDGE);
    for (x, w, label, align) in [
        (30, 314, tr("KNOWN PLAYERS", "ЗНАКОМЫЕ ИГРОКИ"), Align::Left),
        (348, 148, tr("OVERALL", "ВСЕГО"), Align::Right),
        (519, 166, tr("ON HERO", "НА ГЕРОЕ"), Align::Right),
    ] {
        text(&mut frame, &f.bold, label, (x, 231, w), align, 19.0, SOFT);
    }

    if rows.is_empty() {
        text(
            &mut frame,
            &f.regular,
            tr("No familiar players yet", "Знакомых игроков пока нет"),
            (30, 277, 648),
            Align::Left,
            25.0,
            WHITE,
        );
    }
    for (i, player) in rows.iter().enumerate() {
        let y = 266 + i as i32 * 64;
        let team = match (me["team"].as_str(), player["team"].as_str()) {
            (Some("T1"), Some("T1")) | (Some("T2"), Some("T2")) => CYAN,
            (Some("T1"), Some("T2")) | (Some("T2"), Some("T1")) => PINK,
            _ => SOFT,
        };
        rect(&mut frame, 30, y + 6, 4, 38, team);
        text(
            &mut frame,
            &f.bold,
            name(&player["name"], tr("Player", "Игрок")),
            (47, y - 2, 297),
            Align::Left,
            26.0,
            WHITE,
        );
        let hero = name(&player["hero"], "—");
        let count = player["meetings"].as_u64().unwrap_or(0);
        let detail = if ru {
            format!("{hero} · Встреч {count}")
        } else {
            format!("{hero} · Met {count}×")
        };
        text(
            &mut frame,
            &f.regular,
            &detail,
            (47, y + 26, 297),
            Align::Left,
            19.0,
            SOFT,
        );
        for (x, w, tally, ink) in [
            (348, 148, &player["overall"], WHITE),
            (519, 166, &player["onHero"], MINT),
        ] {
            text(
                &mut frame,
                &f.bold,
                &rate(tally, ru),
                (x, y - 2, w),
                Align::Right,
                25.0,
                ink,
            );
            if tally.is_object() {
                text(
                    &mut frame,
                    &f.regular,
                    &games(tally, ru),
                    (x, y + 26, w),
                    Align::Right,
                    19.0,
                    SOFT,
                );
            }
        }
        rect(&mut frame, 30, y + 55, 655, 1, EDGE);
    }
    let note = if stats["games"].as_u64().unwrap_or(0) < 20 {
        tr(
            "Local replays · Small sample · Experimental estimate",
            "Свои повторы · Мало игр · Экспериментальная оценка",
        )
    } else {
        tr(
            "Local replays · Experimental estimate",
            "Свои повторы · Экспериментальная оценка",
        )
    };
    text(
        &mut frame,
        &f.regular,
        note,
        (30, height as i32 - 40, 658),
        Align::Left,
        20.0,
        SOFT,
    );
    png(&frame)
}

// Validate dimensions before pixel allocation. Crop the input first: resizing
// a very thin image to cover the output before cropping can exhaust memory.
fn cover(raw: &str) -> Result<RgbaImage> {
    let (kind, data) = raw.split_once(',').context("Missing image data")?;
    let format = match kind {
        "data:image/png;base64" => ImageFormat::Png,
        "data:image/jpeg;base64" => ImageFormat::Jpeg,
        "data:image/webp;base64" => ImageFormat::WebP,
        "data:image/gif;base64" => ImageFormat::Gif,
        _ => bail!("Unsupported image format"),
    };
    ensure!(data.len() <= 2_796_204, "Mask image too large");
    let bytes = STANDARD.decode(data)?;
    ensure!(bytes.len() <= 2 * 1024 * 1024, "Mask image too large");
    let reader = ImageReader::with_format(Cursor::new(bytes.as_slice()), format);
    let (w, h) = reader.into_dimensions()?;
    ensure!(
        (1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 16_777_216,
        "Unsupported mask dimensions"
    );
    let src = image::load_from_memory_with_format(&bytes, format)?.into_rgba8();
    ensure!(src.dimensions() == (w, h), "Mask dimensions changed");
    let (tw, th) = MASK_SIZE;
    let cw = w.min(h * tw / th).max(1);
    let ch = h.min(w * th / tw).max(1);
    let crop = imageops::crop_imm(&src, (w - cw) / 2, (h - ch) / 2, cw, ch);
    Ok(imageops::resize(
        &*crop,
        tw,
        th,
        imageops::FilterType::Triangle,
    ))
}

fn draft_panel(frame: &mut RgbaImage, ru: bool) {
    // Abstract faceted artwork. No bundled game art or font files.
    let (w, h) = MASK_SIZE;
    for (x, y, pixel) in frame.enumerate_pixels_mut() {
        let dx = x.abs_diff(w / 2);
        let dy = y.abs_diff(h / 2);
        let distance = dx * 3 / 5 + dy;
        let light = 480u32.saturating_sub(distance);
        let ridge = if (distance + 4) % 96 < 2 { 10 } else { 0 };
        *pixel = Rgba([
            (13 + light / 10 + ridge) as u8,
            (17 + light / 16 + ridge) as u8,
            (38 + light / 5 + ridge) as u8,
            255,
        ]);
    }
    for i in 0..4 {
        let r = 51 + i;
        line(frame, (640 - r, 221), (640, 221 - r), CYAN);
        line(frame, (640, 221 - r), (640 + r, 221), CYAN);
        line(frame, (640 + r, 221), (640, 221 + r), VIOLET);
        line(frame, (640, 221 + r), (640 - r, 221), VIOLET);
        line(frame, (615, 221 + i), (665, 221 + i), WHITE);
    }
    rect(frame, 0, 0, w, 4, VIOLET);
    rect(frame, 0, h as i32 - 4, w, 4, VIOLET);
    rect(frame, 315, 486, 650, 2, VIOLET);
    if let Ok(f) = fonts() {
        text(
            frame,
            &f.bold,
            "H E R O E S   O F   T H E   S T O R M",
            (80, 298, 1120),
            Align::Center,
            31.0,
            SOFT,
        );
        text(
            frame,
            &f.bold,
            "N E X U S",
            (80, 333, 1120),
            Align::Center,
            121.0,
            WHITE,
        );
        text(
            frame,
            &f.regular,
            if ru {
                "ВЫБОР ГЕРОЕВ"
            } else {
                "DRAFT IN PROGRESS"
            },
            (80, 512, 1120),
            Align::Center,
            37.0,
            CYAN,
        );
    }
}

pub(crate) fn render_mask(prefs: &Preferences, visible: bool, ru: bool) -> Result<Vec<u8>> {
    if !visible {
        return png(&canvas(MASK_SIZE));
    }
    let (w, h) = MASK_SIZE;
    let mut frame = RgbaImage::from_pixel(w, h, Rgba([15, 17, 34, 255]));
    if let Ok(art) = cover(&prefs.mask_image) {
        imageops::overlay(&mut frame, &art, 0, 0);
    } else {
        draft_panel(&mut frame, ru);
    }
    // Even antialiased glyph edges, transparent custom art and broken imports
    // must not expose any pixel of the draft underneath a visible mask.
    for pixel in frame.pixels_mut() {
        pixel.0[3] = 255;
    }
    png(&frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn decode(bytes: Vec<u8>, size: (u32, u32)) -> RgbaImage {
        let image = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert_eq!(image.dimensions(), size);
        image
    }

    #[test]
    fn disabled_sources_keep_size_and_clear_every_pixel() {
        for (frame, size) in [
            (
                render_score(&json!({"preferences":{"enabled":false},"wins":8}), false),
                SCORE_SIZE,
            ),
            (
                render_lobby(&json!({"enabled":false,"phase":"live"}), true),
                LOBBY_SIZE,
            ),
            (render_mask(&Preferences::default(), false, true), MASK_SIZE),
        ] {
            assert!(decode(frame.unwrap(), size).pixels().all(|p| p[3] == 0));
        }
    }

    #[test]
    fn visible_mask_stays_opaque_with_invalid_and_partly_transparent_art() {
        let mut sample = RgbaImage::from_pixel(32, 18, Rgba([255, 0, 0, 0]));
        rect(&mut sample, 16, 0, 16, 18, PINK);
        let valid = format!(
            "data:image/png;base64,{}",
            STANDARD.encode(png(&sample).unwrap())
        );
        for data in ["", "data:image/png;base64,iVBORw0KGgo=", &valid] {
            let prefs = Preferences {
                mask_image: data.to_owned(),
                ..Default::default()
            };
            let mask = decode(render_mask(&prefs, true, true).unwrap(), MASK_SIZE);
            assert!(mask.pixels().all(|p| p[3] == 255));
            if data == valid {
                assert_eq!(mask.get_pixel(80, 80).0, [15, 17, 34, 255]);
                assert_eq!(*mask.get_pixel(1200, 80), PINK);
            }
        }
    }

    #[test]
    fn score_keeps_configured_colors_and_hides_expired_estimates() {
        let mut state = json!({
            "preferences":{"enabled":true, "style":"nexus","scale":200,
                "labels":true,"backdrop":true,"winColor":"#33ffaa","lossColor":"#ff6633"},
            "wins":7,"losses":3,"chance":{"percent":57,"visibleForMS":5000}
        });
        let active = decode(render_score(&state, true).unwrap(), SCORE_SIZE);
        assert!(active.pixels().any(|p| p.0 == [51, 255, 170, 255]));
        assert!(active.pixels().any(|p| p.0 == [255, 102, 51, 255]));
        assert!(active.get_pixel(690, 80)[3] > 0);
        state["chance"]["visibleForMS"] = json!(0);
        let expired = decode(render_score(&state, true).unwrap(), SCORE_SIZE);
        assert_eq!(expired.get_pixel(690, 80)[3], 0);
    }

    #[test]
    fn lobby_fits_all_nine_rows_and_removes_them_between_games() {
        let player = json!({"name":"Очень длинное имя".repeat(12), "team":"T1", "hero":"Мурадин",
            "overall":{"games":36,"winRate":50.0}, "onHero":{"games":7,"winRate":71.4}});
        let mut widget = json!({"enabled":true, "phase":"live", "mode":50091, "streamer":player,
            "familiar":vec![player.clone(); 9],"estimate":{"percent":52,"matches":89,"coverage":8}});
        let live = decode(render_lobby(&widget, true).unwrap(), LOBBY_SIZE);
        assert_eq!(*live.get_pixel(30, 266 + 8 * 64 + 10), CYAN);
        assert_eq!(live.get_pixel(0, LOBBY_SIZE.1 - 1)[3], 0);
        widget["phase"] = json!("waiting");
        let waiting = decode(render_lobby(&widget, false).unwrap(), LOBBY_SIZE);
        assert!(waiting.get_pixel(100, 50)[3] > 0);
        assert_eq!(waiting.get_pixel(100, 780)[3], 0);
    }
}
