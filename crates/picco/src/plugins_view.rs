//! The list of format plugins in Options: which programs open which files.

use crate::icons;
use picco_core::plugins::{self, Plugin};

/// The rows being edited; they are put to use when the dialog closes.
pub struct PluginsDialog {
    rows: Vec<Plugin>,
    was: Vec<Plugin>,
    ready_made: Vec<(&'static str, Plugin)>,
}

impl PluginsDialog {
    pub fn open() -> Self {
        let rows = plugins::all();
        Self { was: rows.clone(), rows, ready_made: plugins::ready_made() }
    }

    /// The new list, if anything changed: without empty rows.
    pub fn changed(self) -> Option<Vec<Plugin>> {
        let rows = plugins::parse(&plugins::format(&self.rows));
        (rows != self.was).then_some(rows)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.set_width(560.0);
        ui.label(tr!(
            "A program can open files for Picco: it gets the path to a photo and gives back a picture (PNG or PPM). Photos and exports go through it; thumbnails stay quick and use it only for files Picco cannot open itself."
        ));
        ui.add_space(4.0);
        let mut gone = None;
        for (i, row) in self.rows.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    let extensions = egui::TextEdit::singleline(&mut row.extensions).hint_text("cr2, nef");
                    ui.add(extensions.desired_width(140.0)).on_hover_text(tr!("Extensions"));
                    let command = egui::TextEdit::singleline(&mut row.command).hint_text("dcraw_emu -w -Z - {file}");
                    let room = ui.available_width() - 44.0;
                    ui.add(command.desired_width(room)).on_hover_text(tr!("Command"));
                    if icons::named(ui.button(icons::atom(icons::X)), tr!("Remove")).clicked() {
                        gone = Some(i);
                    }
                });
                if !row.command.trim().is_empty() && row.program().is_none() {
                    ui.colored_label(ui.visuals().warn_fg_color, tr!("This program is not found"));
                }
            });
        }
        if let Some(i) = gone {
            self.rows.remove(i);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button((icons::atom(icons::PLUS), tr!("Add"))).clicked() {
                self.rows.push(Plugin::default());
            }
            for (name, plugin) in &self.ready_made {
                if !self.rows.iter().any(|row| row.command == plugin.command)
                    && ui.button(tr!("Develop RAW with {program}", program = name)).clicked()
                {
                    self.rows.push(plugin.clone());
                }
            }
        });
        ui.add_space(4.0);
        ui.weak(tr!(
            "{file} in a command stands for the photo, {out} for a PNG file the program is to write, {temp} for an empty folder. The first row with the file's extension is used."
        ));
    }
}
