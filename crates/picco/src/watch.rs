//! When to look at the folders for changes made by other programs: the open
//! one often, the whole library now and then. What is looked for is in
//! `picco_core::watch`.

use eframe::egui;
use picco_core::folders::FolderRules;
use picco_core::library::Folder;
use picco_core::watch::{self, Change};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

const OPEN_FOLDER: Duration = Duration::from_secs(3);
const LIBRARY: Duration = Duration::from_secs(60);
/// A library slow to look through (a network drive) is looked at less often:
/// this many times as long as the look takes.
const REST: u32 = 20;

pub struct Watch {
    /// The look going on, when it started and whether it is at everything.
    job: Option<(Receiver<Vec<Change>>, Instant, bool)>,
    found: Option<Vec<Change>>,
    next_open: Instant,
    next_all: Instant,
}

impl Default for Watch {
    fn default() -> Self {
        let now = Instant::now();
        Self { job: None, found: None, next_open: now + OPEN_FOLDER, next_all: now + LIBRARY }
    }
}

impl Watch {
    /// Everything was just read anew, or is about to be.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// Looks when it is time to; call every frame.
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        open: Option<&Path>,
        folders: &[Folder],
        rules: &FolderRules,
        visiting: &[PathBuf],
    ) {
        if let Some((job, started, all)) = &self.job {
            match job.try_recv() {
                Err(TryRecvError::Empty) => return,
                answer => {
                    let now = Instant::now();
                    self.next_open = now + OPEN_FOLDER;
                    if *all {
                        self.next_all = now + LIBRARY.max(started.elapsed() * REST);
                    }
                    self.found = answer.ok().filter(|changes| !changes.is_empty());
                    self.job = None;
                }
            }
        }
        // What was found waits to be taken in before the next look.
        if self.found.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
            return;
        }
        let now = Instant::now();
        let all = now >= self.next_all;
        let next = if open.is_some() { self.next_open.min(self.next_all) } else { self.next_all };
        if now < next {
            ctx.request_repaint_after(next - now);
            return;
        }
        let (tx, rx) = channel();
        let of_interest = folders.iter().filter(|f| all || Some(f.path.as_path()) == open);
        let known = watch::known(of_interest);
        let (open, rules, visiting) = (open.map(Path::to_path_buf), rules.clone(), visiting.to_vec());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let changes = match open {
                Some(open) if !all => watch::look_at(&open, &known),
                _ => watch::look_at_all(&rules, &visiting, &known),
            };
            let _ = tx.send(changes);
            ctx.request_repaint();
        });
        self.job = Some((rx, now, all));
    }

    /// The changes found, once.
    pub fn take(&mut self) -> Option<Vec<Change>> {
        self.found.take()
    }

    #[cfg(test)]
    pub fn hurry(&mut self) {
        self.next_all = Instant::now();
    }
}
