//! Finding photos by color: the choice next to the search, `color:red` in the
//! search, and the colors of the library's photos, looked at in the background
//! once somebody asks for one.

use crate::icons;
use eframe::egui;
use picco_core::colors::{Color, Colors};
use picco_core::filters::FilterStack;
use picco_core::library::MediaFile;
use picco_core::thumbnail;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

/// What a photo's colors were told by: its edits change them.
type Edits = (u8, FilterStack);
type Seen = (PathBuf, Edits, Colors);

fn edits(file: &MediaFile) -> Edits {
    (file.meta.rotate, file.meta.filters.clone())
}

struct Job {
    seen: Receiver<Seen>,
    stop: Arc<AtomicBool>,
    done: usize,
    total: usize,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct ColorFilter {
    /// The color chosen next to the search.
    pub chosen: Option<Color>,
    known: HashMap<PathBuf, (Edits, Colors)>,
    job: Option<Job>,
}

impl ColorFilter {
    /// Whether the photo has all the `wanted` colors; not yet, while they are
    /// not known.
    pub fn matches(&self, file: &MediaFile, wanted: Colors) -> bool {
        wanted.is_empty() || self.known.get(&file.path).is_some_and(|(_, colors)| colors.has(wanted))
    }

    /// Looks at the photos whose colors are not known, in the order given,
    /// on half the processor's cores. Call every frame while a color is
    /// wanted; `disk_cache` as for the thumbnails.
    pub fn look_at<'a>(&mut self, ctx: &egui::Context, files: impl FnOnce() -> Vec<&'a MediaFile>, disk_cache: bool) {
        if let Some(job) = &mut self.job {
            loop {
                match job.seen.try_recv() {
                    Ok((path, edits, colors)) => {
                        job.done += 1;
                        self.known.insert(path, (edits, colors));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
            self.job = None;
        }
        let is_new =
            |f: &&MediaFile| self.known.get(&f.path).is_none_or(|(e, _)| e.0 != f.meta.rotate || e.1 != f.meta.filters);
        let files: Vec<MediaFile> = files().into_iter().filter(is_new).cloned().collect();
        if files.is_empty() {
            return;
        }
        let (tx, seen) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.job = Some(Job { seen, stop: Arc::clone(&stop), done: 0, total: files.len() });
        let (files, next) = (Arc::new(files), Arc::new(AtomicUsize::new(0)));
        let workers = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
        for _ in 0..workers {
            let (files, next, stop, tx, ctx) =
                (Arc::clone(&files), Arc::clone(&next), Arc::clone(&stop), tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed)
                    && let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let render = if disk_cache { thumbnail::cached } else { thumbnail::generate };
                    // A file that does not open has no colors.
                    let colors = render(&file.path, file.kind, &file.meta, thumbnail::DEFAULT_SIZE)
                        .map(|img| Colors::of(&img))
                        .unwrap_or_default();
                    if tx.send((file.path.clone(), edits(file), colors)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                // The end of the job is news, too.
                drop(tx);
                ctx.request_repaint();
            });
        }
    }

    /// Nobody asks for a color any more; what is known stays.
    pub fn forget(&mut self, path: &std::path::Path) {
        self.known.remove(path);
    }

    pub fn rest(&mut self) {
        self.job = None;
    }

    /// Photos looked at and how many there are, while looking.
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.job.as_ref().map(|job| (job.done, job.total))
    }

    /// The button next to the search with the colors to choose from. True
    /// when the choice changed.
    pub fn button(&mut self, ui: &mut egui::Ui) -> bool {
        let before = self.chosen;
        let icon = match self.chosen {
            Some(color) => icons::atom_in(icons::PALETTE, shown(color)),
            None => icons::atom(icons::PALETTE),
        };
        let button = egui::Button::selectable(self.chosen.is_some(), icon).min_size(egui::vec2(34.0, 34.0));
        let (button, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
            ui.set_width(5.0 * 34.0);
            egui::Grid::new("colors").spacing([6.0, 6.0]).show(ui, |ui| {
                for (i, color) in Color::ALL.into_iter().enumerate() {
                    if swatch(ui, color, self.chosen == Some(color)).clicked() {
                        self.chosen = (self.chosen != Some(color)).then_some(color);
                        ui.close();
                    }
                    if i % 5 == 4 {
                        ui.end_row();
                    }
                }
            });
            if ui.add_enabled(self.chosen.is_some(), egui::Button::new(tr!("Any color"))).clicked() {
                self.chosen = None;
                ui.close();
            }
        });
        icons::named(button, tr!("Photos of one color"));
        before != self.chosen
    }
}

fn shown(color: Color) -> egui::Color32 {
    let [r, g, b] = color.sample();
    egui::Color32::from_rgb(r, g, b)
}

fn swatch(ui: &mut egui::Ui, color: Color, chosen: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
    let p = crate::theme::palette(ui);
    let edge = if response.hovered() { p.text } else { p.float_line };
    ui.painter().circle(rect.center(), 11.0, shown(color), egui::Stroke::new(1.0, edge));
    if chosen {
        ui.painter().circle_stroke(rect.center(), 13.5, egui::Stroke::new(2.0, p.accent));
    }
    icons::named(response.on_hover_cursor(egui::CursorIcon::PointingHand), name(color))
}

fn name(color: Color) -> &'static str {
    crate::i18n::tr(match color {
        Color::Red => tr_mark!("red"),
        Color::Orange => tr_mark!("orange"),
        Color::Yellow => tr_mark!("yellow"),
        Color::Green => tr_mark!("green"),
        Color::Blue => tr_mark!("blue"),
        Color::Purple => tr_mark!("purple"),
        Color::Pink => tr_mark!("pink"),
        Color::White => tr_mark!("white"),
        Color::Gray => tr_mark!("gray"),
        Color::Black => tr_mark!("black"),
    })
}

/// Takes the colors out of a search in small letters: `color:red cats` is red
/// and "cats". The words may be English or the interface's own; one that is no
/// color stays among the words.
pub fn from_search(query: &str) -> (Colors, String) {
    let mut colors = Colors::default();
    let own = tr!("color:").to_lowercase();
    let is_color = |word: &str| {
        let word = word.strip_prefix("color:").or_else(|| word.strip_prefix(&own))?;
        Color::ALL.into_iter().find(|c| c.name() == word || name(*c) == word)
    };
    let mut rest = Vec::new();
    for word in query.split_whitespace() {
        match is_color(word) {
            Some(color) => colors = colors.with(color),
            None => rest.push(word),
        }
    }
    // Without a color the query stays as typed, spaces and all.
    let rest = if colors.is_empty() { query.to_owned() } else { rest.join(" ") };
    (colors, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_colors_out_of_a_search() {
        let (colors, words) = from_search("color:red big  boat color:white");
        assert_eq!((colors, words.as_str()), (Colors::default().with(Color::Red).with(Color::White), "big boat"));
        // No color: the search is left as it was typed.
        assert_eq!(from_search("color:re  x"), (Colors::default(), "color:re  x".to_owned()));
    }
}
