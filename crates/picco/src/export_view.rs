//! The Export to Folder dialog, with the choices Picasa's has.

use picco_core::export::{ExportOptions, Quality, Videos};

pub struct ExportDialog {
    pub dir: String,
    /// Everything the grid shows instead of the selected photos.
    pub whole: bool,
    pub options: ExportOptions,
}

/// The sizes offered, as the longest side.
const SIZES: [u32; 7] = [640, 800, 1024, 1200, 1600, 2048, 3840];

const QUALITIES: [(Quality, &str, &str); 4] = [
    (Quality::Automatic, tr_mark!("Automatic"), tr_mark!("Keeps the quality of the original")),
    (Quality::Normal, tr_mark!("Normal"), tr_mark!("Good balance of quality and size")),
    (Quality::Maximum, tr_mark!("Maximum"), tr_mark!("Very large files, fine detail stays")),
    (Quality::Minimum, tr_mark!("Minimum"), tr_mark!("The smallest files, some quality is lost")),
];

const VIDEOS: [(Videos, &str); 3] = [
    (Videos::Copy, tr_mark!("Copy as they are")),
    (Videos::FirstFrame, tr_mark!("First frame as a photo")),
    (Videos::Mp4, tr_mark!("MP4 (H.264), trimmed")),
];

impl ExportDialog {
    /// Draws the dialog; `counts` are the photos selected and shown. True
    /// when Export is pressed.
    pub fn ui(&mut self, ui: &mut egui::Ui, browse: &mut bool, counts: (usize, usize)) -> bool {
        let tr = crate::i18n::tr;
        ui.label(tr!("Folder:"));
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.dir).desired_width(300.0));
            *browse = ui.button(tr!("Browse…")).clicked();
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(counts.0 > 0, |ui| {
                ui.radio_value(&mut self.whole, false, tr!("Only selected ({n})", n = counts.0));
            });
            ui.radio_value(&mut self.whole, true, tr!("The whole gallery ({n})", n = counts.1));
        });
        ui.add_space(4.0);
        let options = &mut self.options;
        egui::Grid::new("export options").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label(tr!("Image size:"));
            ui.horizontal(|ui| {
                let side = options.max_side;
                let custom = side.is_some_and(|s| !SIZES.contains(&s));
                let pixels = |n: u32| tr!("{n} pixels", n = n);
                let text = match side {
                    None => tr!("Original size").to_owned(),
                    Some(_) if custom => tr!("Custom").to_owned(),
                    Some(n) => pixels(n),
                };
                egui::ComboBox::from_id_salt("export size").selected_text(text).show_ui(ui, |ui| {
                    ui.selectable_value(&mut options.max_side, None, tr!("Original size"));
                    for n in SIZES {
                        ui.selectable_value(&mut options.max_side, Some(n), pixels(n));
                    }
                    if ui.selectable_label(custom, tr!("Custom")).clicked() && !custom {
                        options.max_side = Some(side.unwrap_or(1200) + 1);
                    }
                });
                if let Some(side) = options.max_side.as_mut().filter(|_| custom) {
                    ui.add(egui::DragValue::new(side).range(16..=20000));
                    ui.label(tr!("longest side, px"));
                }
            });
            ui.end_row();

            ui.label(tr!("Image quality:"));
            ui.horizontal(|ui| {
                let known = QUALITIES.iter().find(|(q, ..)| *q == options.quality);
                egui::ComboBox::from_id_salt("export quality")
                    .selected_text(known.map_or(tr!("Custom"), |(_, name, _)| tr(name)))
                    .show_ui(ui, |ui| {
                        for (quality, name, hint) in QUALITIES {
                            ui.selectable_value(&mut options.quality, quality, tr(name)).on_hover_text(tr(hint));
                        }
                        if ui.selectable_label(known.is_none(), tr!("Custom")).clicked() && known.is_some() {
                            options.quality = Quality::Custom(85);
                        }
                    });
                match (&mut options.quality, known) {
                    (Quality::Custom(q), _) => {
                        ui.add(egui::Slider::new(q, 10..=100));
                    }
                    (_, Some((.., hint))) => {
                        ui.weak(tr(hint));
                    }
                    _ => {}
                }
            });
            ui.end_row();

            ui.label(tr!("Videos:"));
            let name = VIDEOS.iter().find(|(v, _)| *v == options.videos).map_or("", |(_, name)| tr(name));
            egui::ComboBox::from_id_salt("export videos").selected_text(name).show_ui(ui, |ui| {
                for (videos, name) in VIDEOS {
                    ui.selectable_value(&mut options.videos, videos, tr(name));
                }
            });
            ui.end_row();

            ui.label(tr!("Watermark:"));
            let text = options.watermark.get_or_insert_default();
            ui.add(egui::TextEdit::singleline(text).hint_text(tr!("Your name, a site or ©")).desired_width(260.0));
            ui.end_row();
        });
        ui.checkbox(&mut options.numbers, tr!("Add numbers to file names to preserve order"));
        ui.add_space(4.0);
        ui.weak(tr!("Edits are applied; the originals stay untouched."));
        let count = if self.whole { counts.1 } else { counts.0 };
        let button = egui::Button::new(tr!("Export {pictures}", pictures = crate::app::plural(count, "picture")));
        ui.add_enabled(count > 0 && !self.dir.trim().is_empty(), button).clicked()
    }
}

/// Keeps the choices among the settings.
pub fn settings(options: &ExportOptions, set: &mut impl FnMut(&str, String)) {
    set("export_side", options.max_side.unwrap_or(0).to_string());
    set("export_quality", options.quality.key());
    set("export_watermark", options.watermark.clone().unwrap_or_default());
    set("export_numbers", options.numbers.to_string());
    set("export_videos", options.videos.key().into());
}

pub fn from_settings<'a>(get: impl Fn(&str) -> Option<&'a str>) -> ExportOptions {
    ExportOptions {
        max_side: get("export_side").and_then(|v| v.parse().ok()).filter(|side| *side > 0),
        quality: get("export_quality").and_then(Quality::from_key).unwrap_or_default(),
        watermark: get("export_watermark").filter(|t| !t.is_empty()).map(str::to_owned),
        numbers: get("export_numbers") == Some("true"),
        videos: get("export_videos").and_then(Videos::from_key).unwrap_or_default(),
    }
}
