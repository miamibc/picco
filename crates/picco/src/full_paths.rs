//! Asks at the start to rewrite short paths in the folder lists as full ones.
//! Picco used to keep folders from the command line as they were typed, and
//! `Photos/Club` means another folder, or none, when Picco starts elsewhere.

use crate::cli::full_path;
use eframe::egui;
use picco_core::config;
use picco_core::folders::FolderRules;
use std::path::{Path, PathBuf};

struct Row {
    /// The path as the list has it.
    short: PathBuf,
    /// Whether it is a folder left out of the library.
    excluded: bool,
    /// The full path to write; empty takes the entry out.
    full: String,
    /// Folders left out inside this one; they move along with it.
    inside: usize,
}

pub struct FullPaths {
    rows: Vec<Row>,
}

impl FullPaths {
    /// `None` when all the paths are full, as they should be.
    pub fn check(rules: &FolderRules) -> Option<Self> {
        let bases = bases(rules);
        let row = |short: &PathBuf, excluded| Row {
            short: short.clone(),
            excluded,
            full: guess(short, &bases).map(|p| p.display().to_string()).unwrap_or_default(),
            inside: 0,
        };
        let mut rows: Vec<Row> = rules.watched.iter().filter(|p| !p.is_absolute()).map(|p| row(p, false)).collect();
        for path in rules.excluded.iter().filter(|p| !p.is_absolute()) {
            match nearest(&mut rows, path) {
                Some(watched) => watched.inside += 1,
                None => rows.push(row(path, true)),
            }
        }
        (!rows.is_empty()).then_some(Self { rows })
    }

    /// The rules with full paths; an entry the list has already is not
    /// doubled.
    pub fn apply(&mut self, rules: &FolderRules) -> FolderRules {
        let mut new = FolderRules::default();
        for path in &rules.watched {
            let row = self.rows.iter().find(|r| !r.excluded && &r.short == path);
            add(&mut new.watched, row.map_or(Some(path.clone()), Row::target));
        }
        for path in &rules.excluded {
            let own = self.rows.iter().position(|r| r.excluded && &r.short == path);
            let row = match own {
                Some(i) => Some(&mut self.rows[i]),
                None => nearest(&mut self.rows, path),
            };
            let full = match row {
                Some(row) => row.target().map(|full| match path.strip_prefix(&row.short) {
                    Ok(inside) if inside != Path::new("") => full.join(inside),
                    _ => full,
                }),
                None => Some(path.clone()),
            };
            add(&mut new.excluded, full);
        }
        new
    }

    /// Draws the question; `Some(true)` to rewrite, `Some(false)` for later.
    pub fn ui(&mut self, ui: &mut egui::Ui, rules: &FolderRules) -> Option<bool> {
        ui.set_width(520.0);
        ui.label(tr!(
            "Some folders in Picco's list have a short path. It is counted from the folder Picco was started in: from a terminal the photos may be there, and from the menu they are gone. A full path always leads to the same folder."
        ));
        ui.label(tr!("Only Picco's list of folders changes. The folders and photos stay as they are."));
        ui.add_space(8.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for row in &mut self.rows {
                row.ui(ui, rules);
            }
        });
        ui.separator();
        let ready = self.rows.iter().all(|row| row.target().is_none_or(|p| p.is_absolute()));
        ui.horizontal(|ui| {
            let write = ui.add_enabled(ready, egui::Button::new(tr!("Write Full Paths"))).clicked();
            let later = ui.button(tr!("Later")).on_hover_text(tr!("Picco asks again at the next start")).clicked();
            (write || later).then_some(write)
        })
        .inner
    }
}

impl Row {
    fn target(&self) -> Option<PathBuf> {
        let text = self.full.trim();
        // Without the slash at the end.
        (!text.is_empty()).then(|| Path::new(text).components().collect())
    }

    fn ui(&mut self, ui: &mut egui::Ui, rules: &FolderRules) {
        ui.horizontal(|ui| {
            ui.strong(self.short.display().to_string());
            if self.excluded {
                ui.weak(tr!("left out of Picco"));
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.full).hint_text(tr!("Full path")).desired_width(ui.available_width()),
        );
        let list = if self.excluded { &rules.excluded } else { &rules.watched };
        let note = match self.target() {
            None => tr!("The folder was not found. Type its full path, or leave this empty to take it off the list."),
            Some(path) if !path.is_absolute() => tr!("This is not a full path"),
            Some(path) if list.contains(&path) => tr!("The list has this folder already; the short path goes away"),
            Some(path) if !path.is_dir() => tr!("There is no such folder now"),
            Some(_) => "",
        };
        if !note.is_empty() {
            ui.weak(note);
        }
        if self.inside > 0 {
            ui.weak(trn!(
                "With {n} folder inside it that is left out of Picco",
                "With {n} folders inside it that are left out of Picco",
                self.inside
            ));
        }
        ui.add_space(8.0);
    }
}

fn add(list: &mut Vec<PathBuf>, path: Option<PathBuf>) {
    if let Some(path) = path.filter(|p| !list.contains(p)) {
        list.push(path);
    }
}

/// The watched row whose folder holds `path`, the closest one.
fn nearest<'a>(rows: &'a mut [Row], path: &Path) -> Option<&'a mut Row> {
    rows.iter_mut().filter(|r| !r.excluded && path.starts_with(&r.short)).max_by_key(|r| r.short.components().count())
}

/// Where a short path may have been counted from: the folder Picco starts in,
/// the home and picture folders, and those that hold the other folders.
fn bases(rules: &FolderRules) -> Vec<PathBuf> {
    let known = [std::env::current_dir().ok(), config::home_dir(), config::default_pictures_dir()];
    let beside = rules.watched.iter().filter(|p| p.is_absolute()).filter_map(|p| p.parent());
    known.into_iter().flatten().chain(beside.map(Path::to_owned)).collect()
}

fn guess(short: &Path, bases: &[PathBuf]) -> Option<PathBuf> {
    bases.iter().filter_map(|base| full_path(&base.join(short))).find(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_paths_become_full() {
        let dir = std::env::temp_dir().join(format!("picco-full-paths-{}", std::process::id()));
        for name in ["Known", "picco-club/old", "picco-trip"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        let list = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        let known = dir.join("Known");
        let mut watched = vec![known.clone(), dir.join("picco-trip")];
        assert!(FullPaths::check(&FolderRules { watched: watched.clone(), excluded: vec![] }).is_none());

        // Found beside a known folder; one is in the list already, one is lost.
        watched.extend(list(&["picco-club/", "picco-trip", "picco-lost"]));
        let excluded = list(&["picco-club/old", "picco-club/gone", "picco-lost/x"]);
        let rules = FolderRules { watched, excluded };
        let mut asked = FullPaths::check(&rules).unwrap();
        assert_eq!(asked.rows.iter().map(|r| r.inside).collect::<Vec<_>>(), [2, 0, 1]);
        let club = dir.join("picco-club");
        let new = asked.apply(&rules);
        assert_eq!(new.watched, [known, dir.join("picco-trip"), club.clone()]);
        assert_eq!(new.excluded, [club.join("old"), club.join("gone")]);
        assert!(FullPaths::check(&new).is_none());

        // A path typed for the lost one keeps it, with what is left out in it.
        let typed = dir.join("elsewhere");
        asked.rows[2].full = format!("{}/", typed.display());
        let new = asked.apply(&rules);
        assert!(new.watched.contains(&typed) && new.excluded.contains(&typed.join("x")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
