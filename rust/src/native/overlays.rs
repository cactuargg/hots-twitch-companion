//! OBS uses local images. No scene changes are sent until Save is clicked.
use super::{Command, View};
use crate::journal::Preferences;
use base64::{engine::general_purpose::STANDARD, Engine};
use eframe::egui;
use image::{ImageFormat, ImageReader, Limits};
use serde_json::json;
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::mpsc,
};

const MAX_FILE: u64 = 2 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
enum PhotoError {
    Read,
    Size,
    Format,
}

fn photo(path: &Path) -> Result<String, PhotoError> {
    let file = File::open(path).map_err(|_| PhotoError::Read)?;
    if !file.metadata().map_err(|_| PhotoError::Read)?.is_file() {
        return Err(PhotoError::Read);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PhotoError::Read)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(PhotoError::Size);
    }
    let mut reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|_| PhotoError::Format)?;
    let mime = match reader.format() {
        Some(ImageFormat::Png) => "png",
        Some(ImageFormat::Jpeg) => "jpeg",
        _ => return Err(PhotoError::Format),
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    // Validate the entire stream instead of accepting an image signature alone.
    reader.decode().map_err(|_| PhotoError::Format)?;
    Ok(format!(
        "data:image/{mime};base64,{}",
        STANDARD.encode(bytes)
    ))
}

fn tr(ru: bool, en: &'static str, russian: &'static str) -> &'static str {
    if ru {
        russian
    } else {
        en
    }
}

fn color(ui: &mut egui::Ui, name: &str, value: &mut String) -> bool {
    ui.label(name);
    let mut rgb = [0u8; 3];
    if let Some(hex) = value.strip_prefix('#') {
        let _ = hex::decode_to_slice(hex, &mut rgb);
    }
    if !ui.color_edit_button_srgb(&mut rgb).changed() {
        return false;
    }
    *value = format!("#{}", hex::encode(rgb));
    true
}

#[derive(Default)]
pub struct Overlays {
    draft: Option<Preferences>,
    edited: bool,
    path: String,
    loading: Option<mpsc::Receiver<Result<String, PhotoError>>>,
    error: Option<PhotoError>,
}

impl Overlays {
    pub fn dirty(&self) -> bool {
        self.edited || self.loading.is_some()
    }
    pub fn applied(&mut self) {
        *self = Self::default();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, view: &View, send: &mut Option<Command>, dir: &Path) {
        let ru = view.ru;
        let j = &view.journal;
        ui.heading(tr(ru, "OBS image sources", "Источники изображений OBS"));
        ui.label(tr(ru, "In OBS, add an Image source for each file you need. Paste its path in Image File. Keep Companion running and check your scene before going live.",
            "В OBS добавь для каждого нужного файла источник «Изображение». Вставь путь в поле файла. Оставь Companion запущенным и проверь сцену до эфира."));
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr(ru, "Open folder", "Открыть папку")).clicked() {
                *send = Some(Command::OpenFolder);
            }
            ui.small(dir.display().to_string());
        });
        for (file, size) in [
            ("score.png", "800 × 160"),
            ("mask.png", "1280 × 720"),
            ("lobby.png", "720 × 936"),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(file);
                ui.label(size);
                if ui.button(tr(ru, "Copy path", "Скопировать путь")).clicked() {
                    ui.ctx().copy_text(dir.join(file).display().to_string());
                }
            });
        }
        if let Some(msg) = j["overlayError"].as_str().filter(|v| !v.is_empty()) {
            ui.colored_label(ui.visuals().error_fg_color, msg);
        }
        if self.draft.is_none() {
            self.draft = serde_json::from_value(j["preferences"].clone()).ok();
        }
        let Some(p) = self.draft.as_mut() else {
            ui.label(tr(
                ru,
                "Waiting for OBS settings…",
                "Ожидаем настройки OBS…",
            ));
            return;
        };
        if let Some(rx) = &self.loading {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(PhotoError::Read)),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.loading = None;
                match result {
                    Ok(data) => {
                        p.mask_image = data;
                        self.path.clear();
                        self.edited = true;
                    }
                    Err(reason) => self.error = Some(reason),
                }
            }
        }
        ui.separator();
        ui.strong(tr(
            ru,
            "All changes take effect after saving.",
            "Все изменения применятся после сохранения.",
        ));
        ui.label(format!(
            "{} {} – {}    ·    {}",
            tr(ru, "Score", "Счёт"),
            j["wins"],
            j["losses"],
            if j["maskVisible"] == true {
                tr(ru, "Mask shown", "Маска показана")
            } else {
                tr(ru, "Mask hidden", "Маска скрыта")
            }
        ));
        let dirty = &mut self.edited;
        let mut load = None;
        let waiting = self.loading.is_some();
        let mut discard = false;
        ui.add_enabled_ui(!view.busy, |ui| {
            ui.group(|ui| {
                ui.heading(tr(ru, "Session score", "Счёт сессии"));
                ui.horizontal_wrapped(|ui| {
                    *dirty |= ui.checkbox(&mut p.enabled, tr(ru, "Count matches", "Считать матчи")).changed();
                    *dirty |= ui.checkbox(&mut p.ranked_only, tr(ru, "Storm League only", "Только Storm League")).changed();
                });
                ui.horizontal_wrapped(|ui| {
                    *dirty |= ui.selectable_value(&mut p.style, "nexus".into(), "Nexus").changed();
                    *dirty |= ui.selectable_value(&mut p.style, "minimal".into(), tr(ru, "Minimal", "Минимализм")).changed();
                    *dirty |= ui.checkbox(&mut p.backdrop, tr(ru, "Background", "Подложка")).changed();
                    *dirty |= ui.checkbox(&mut p.labels, tr(ru, "Labels", "Подписи")).changed();
                });
                *dirty |= ui.add(egui::Slider::new(&mut p.scale, 50..=200).suffix("%").text(tr(ru, "Scale", "Масштаб"))).changed();
                ui.horizontal_wrapped(|ui| {
                    *dirty |= color(ui, tr(ru, "Wins", "Победы"), &mut p.win_color);
                    *dirty |= color(ui, tr(ru, "Losses", "Поражения"), &mut p.loss_color);
                });
                if !p.css.is_empty() || !p.score_themes.is_empty() {
                    ui.small(tr(ru, "Older CSS themes are preserved but do not apply to images.",
                        "Старые темы CSS сохраняются, но к изображениям не применяются."));
                }
                *dirty |= ui.checkbox(&mut p.chance_enabled, tr(ru, "Show local win estimate on the score", "Показывать на счётчике оценку шанса победы")).changed();
                if p.chance_enabled {
                    let (mut a, mut b, mut c) = p.timing();
                    if ui.add(egui::Slider::new(&mut a, 1..=60).text(tr(ru, "Initial display, s", "Первый показ, с"))).changed() {
                        p.chance_initial_seconds = a; *dirty = true;
                    }
                    if ui.add(egui::Slider::new(&mut b, 30..=1800).text(tr(ru, "Interval, s", "Интервал, с"))).changed() {
                        p.chance_interval_seconds = b; *dirty = true;
                    }
                    if ui.add(egui::Slider::new(&mut c, 1..=60).text(tr(ru, "Repeat duration, s", "Повторный показ, с"))).changed() {
                        p.chance_duration_seconds = c; *dirty = true;
                    }
                }
            });
            ui.group(|ui| {
                ui.heading(tr(ru, "Draft mask", "Маска драфта"));
                ui.horizontal_wrapped(|ui| {
                    *dirty |= ui.checkbox(&mut p.mask_enabled, tr(ru, "Enable mask", "Включить маску")).changed();
                    *dirty |= ui.checkbox(&mut p.mask_ranked_only, tr(ru, "Storm League only", "Только Storm League")).changed();
                });
                ui.horizontal_wrapped(|ui| {
                    for (mode, label) in [("auto",tr(ru,"Auto","Авто")), ("show",tr(ru,"Show","Показать")), ("hide",tr(ru,"Hide","Скрыть"))] {
                        *dirty |= ui.selectable_value(&mut p.mask_mode, mode.into(), label).changed();
                    }
                });
                ui.small(tr(ru, "Auto covers the scene until the match is detected. Place mask.png above the game.",
                    "В режиме «Авто» маска закрывает сцену до обнаружения матча. Размести mask.png над игрой."));
                ui.label(if p.mask_image.is_empty() { tr(ru,"Default image","Стандартная картинка") }
                    else { tr(ru,"Custom image","Своя картинка") });
                ui.small(tr(ru, "Drop a PNG or JPEG here or enter a path. Up to 2 MiB and 4096 × 4096.",
                    "Перетащи PNG или JPEG сюда либо введи путь. До 2 МиБ и 4096 × 4096."));
                if waiting {
                    ui.spinner();
                } else {
                    load = ui.ctx().input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()));
                    ui.text_edit_singleline(&mut self.path);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!self.path.trim().is_empty(), egui::Button::new(tr(ru, "Load", "Загрузить"))).clicked() {
                            load = Some(self.path.trim().trim_matches('"').into());
                        }
                        if ui.button(tr(ru, "Use default", "Стандартная картинка")).clicked() {
                            *dirty |= !p.mask_image.is_empty();
                            p.mask_image.clear();
                            self.path.clear();
                            self.error = None;
                        }
                    });
                }
                if let Some(error) = self.error {
                    ui.colored_label(ui.visuals().error_fg_color, match error {
                        PhotoError::Read => tr(ru,"Cannot read file. Check the path.","Не удалось прочитать файл. Проверь путь."),
                        PhotoError::Size => tr(ru,"Image exceeds 2 MiB.","Картинка больше 2 МиБ."),
                        PhotoError::Format => tr(ru,"Invalid PNG/JPEG or dimensions too large.","Повреждённый PNG/JPEG или слишком большой размер."),
                    });
                }
            });
            *dirty |= ui.checkbox(&mut p.lobby_widget_enabled, tr(ru, "Show lobby statistics in lobby.png", "Показывать статистику лобби в lobby.png")).changed();
            let (a,b,c) = p.timing();
            let valid = b > a.max(c) && (!p.enabled || !j["player"].as_str().unwrap_or_default().is_empty());
            if b <= a.max(c) {
                ui.label(tr(ru, "The interval must exceed both display durations.", "Интервал должен быть больше длительности обоих показов."));
            } else if !valid {
                ui.label(tr(ru, "Choose a player in Settings before enabling the counter.", "Для включения счётчика выбери игрока в настройках."));
            }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(*dirty && valid && !waiting && load.is_none(), egui::Button::new(tr(ru, "Save OBS settings", "Сохранить настройки OBS"))).clicked() {
                    *send = Some(Command::Post("sessions/preferences", json!({"preferences": &*p})));
                }
                discard = ui.add_enabled(*dirty || waiting, egui::Button::new(tr(ru, "Discard edits", "Отменить правки"))).clicked();
                if *dirty { ui.strong(tr(ru, "Unsaved changes", "Есть несохранённые изменения")); }
            });
        });
        if discard {
            self.applied();
        } else if let Some(path) = load.filter(|_| !view.busy) {
            let (tx, rx) = mpsc::channel();
            self.loading = Some(rx);
            self.error = None;
            let context = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(photo(&path));
                context.request_repaint();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn validates_contents_even_when_the_filename_is_misleading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mask.png");
        fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        assert_eq!(photo(&path), Err(PhotoError::Format));
        fs::write(&path, vec![0u8; MAX_FILE as usize + 1]).unwrap();
        assert_eq!(photo(&path), Err(PhotoError::Size));
        image::RgbImage::new(MAX_SIDE + 1, 1).save(&path).unwrap();
        assert_eq!(photo(&path), Err(PhotoError::Format));
        for (format, mime) in [
            (ImageFormat::Png, "image/png"),
            (ImageFormat::Jpeg, "image/jpeg"),
        ] {
            image::RgbImage::new(32, 18)
                .save_with_format(&path, format)
                .unwrap();
            let image = photo(&path).unwrap();
            let (detected, bytes) = crate::journal::decode_image(&image).unwrap();
            assert_eq!(detected, mime);
            assert_eq!(bytes, fs::read(&path).unwrap());
        }
    }

    #[test]
    fn pending_image_counts_as_an_unsaved_change_until_discarded() {
        let mut editor = Overlays::default();
        assert!(!editor.dirty());
        let (_tx, rx) = mpsc::channel();
        editor.loading = Some(rx);
        assert!(editor.dirty());
        editor.applied();
        assert!(!editor.dirty());
    }
}
