//! New versions of Picco: asks for them once a day at the start, offers to
//! update, and does it. The work itself is in `picco_core::update`.

use crate::app::{ShowDialog, dialog_window};
use crate::toast::Toasts;
use eframe::egui;
use picco_core::config::Settings;
use picco_core::update::{self, Version};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: u64 = 24 * 60 * 60;
/// How long "Not Now" keeps the question away.
const NOT_NOW: u64 = 7 * DAY;

/// Tells the new Picco that the old one is about to quit, so that it waits
/// for its turn instead of handing over to it (see `single`).
pub const RESTARTED: &str = "PICCO_RESTARTED";
/// The program to start once this one has closed its window.
static RESTART: OnceLock<PathBuf> = OnceLock::new();

enum State {
    Idle,
    /// Whether the user asked, and so hears about any outcome.
    Checking(bool, Receiver<Result<Version, String>>),
    Found(Version),
    Installing(Version, Receiver<Result<PathBuf, String>>),
    Installed(Version, PathBuf),
    Failed(Version, String),
}

pub struct Updates {
    /// Whether Picco asks by itself.
    pub enabled: bool,
    /// When to ask next, in seconds since 1970.
    next: u64,
    state: State,
}

impl Default for Updates {
    fn default() -> Self {
        Self { enabled: true, next: 0, state: State::Idle }
    }
}

impl Updates {
    pub fn settings(&self, set: &mut impl FnMut(&str, String)) {
        set("check_updates", self.enabled.to_string());
        set("next_update_check", self.next.to_string());
    }

    pub fn apply_settings(&mut self, settings: &Settings) {
        self.enabled = settings.get("check_updates").is_none_or(|v| v == "true");
        self.next = settings.get("next_update_check").and_then(|v| v.parse().ok()).unwrap_or(0);
    }

    /// The check at the start, if it is time for one.
    pub fn check_when_due(&mut self, ctx: &egui::Context) {
        // A clock set back must not put the check off for years.
        let due = self.next <= now() || self.next > now() + NOT_NOW;
        if self.enabled && due {
            self.check(ctx, false);
        }
    }

    pub fn check_now(&mut self, ctx: &egui::Context) {
        match &mut self.state {
            // The one under way speaks up, too.
            State::Checking(asked, _) => *asked = true,
            State::Installing(..) | State::Installed(..) => {}
            _ => self.check(ctx, true),
        }
    }

    pub fn checking(&self) -> bool {
        matches!(self.state, State::Checking(..))
    }

    fn check(&mut self, ctx: &egui::Context, asked: bool) {
        self.state = State::Checking(asked, in_background(ctx, update::newest));
    }

    pub fn poll(&mut self, toasts: &mut Toasts) {
        match &self.state {
            State::Checking(asked, rx) => {
                let Ok(answer) = rx.try_recv() else { return };
                let asked = *asked;
                self.state = State::Idle;
                match answer {
                    Ok(version) => {
                        self.next = now() + DAY;
                        if version > Version::running() {
                            self.state = State::Found(version);
                        } else if asked {
                            toasts.say(tr!("This is the newest Picco"));
                        }
                    }
                    // Without the internet Picco works as well: only an
                    // answer to a question tells about it.
                    Err(e) if asked => toasts.warn(tr!("Could not ask for new versions: {e}", e = e)),
                    Err(_) => {}
                }
            }
            State::Installing(version, rx) => {
                let Ok(answer) = rx.try_recv() else { return };
                self.state = match answer {
                    Ok(program) => State::Installed(*version, program),
                    Err(e) => State::Failed(*version, e),
                };
            }
            _ => {}
        }
    }

    pub fn dialog(&mut self, ctx: &egui::Context) {
        if matches!(self.state, State::Idle | State::Checking(..)) {
            return;
        }
        if let State::Installing(version, _) = &self.state {
            let text = tr!("Downloading Picco {version}…", version = version);
            crate::app::progress_window(ctx, tr!("Updating Picco"), &text, None);
            return;
        }
        let mut next = None;
        dialog_window(ctx, tr!("New Version of Picco")).resizable(false).show_dialog(ctx, |ui| {
            ui.set_width(400.0);
            next = self.question(ui);
        });
        // Esc puts it off, as the button does.
        if next.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            next = Some(self.put_off());
        }
        if let Some(next) = next {
            self.state = next;
        }
    }

    fn put_off(&mut self) -> State {
        if let State::Found(_) = self.state {
            self.next = now() + NOT_NOW;
        }
        State::Idle
    }

    /// What the window says; the state to go on with once a button is
    /// clicked.
    fn question(&mut self, ui: &mut egui::Ui) -> Option<State> {
        let mut next = None;
        match &self.state {
            State::Found(version) => {
                let version = *version;
                ui.strong(tr!("Picco {version} is out", version = version));
                ui.label(tr!("You have {version}.", version = env!("PICCO_VERSION")));
                ui.hyperlink_to(tr!("What's new"), version.page());
                ui.add_space(8.0);
                ui.checkbox(&mut self.enabled, tr!("Check for new versions once a day"));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr!("Update")).clicked() {
                        let rx = in_background(ui.ctx(), move || update::install(version));
                        next = Some(State::Installing(version, rx));
                    }
                    if ui.button(tr!("Not Now")).on_hover_text(tr!("Picco reminds you in a week")).clicked() {
                        next = Some(self.put_off());
                    }
                });
            }
            State::Installed(version, program) => {
                ui.strong(tr!("Picco {version} is installed", version = version));
                ui.label(tr!("It starts the next time you open Picco, or right now."));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr!("Restart Picco")).clicked() {
                        let _ = RESTART.set(program.clone());
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button(tr!("Later")).clicked() {
                        next = Some(State::Idle);
                    }
                });
            }
            State::Failed(version, error) => {
                ui.strong(tr!("Picco could not update itself"));
                ui.label(error);
                ui.label(tr!("Nothing has changed. You can download the new version from its page."));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr!("Open the Page")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(version.page()));
                        next = Some(State::Idle);
                    }
                    if ui.button(tr!("Close")).clicked() {
                        next = Some(State::Idle);
                    }
                });
            }
            State::Idle | State::Checking(..) | State::Installing(..) => {}
        }
        next
    }

    #[cfg(test)]
    pub fn found(&mut self, version: &str) {
        self.state = State::Found(Version::parse(version).unwrap());
    }

    #[cfg(test)]
    pub fn waits_a_week(&self) -> bool {
        self.next > now() + 6 * DAY
    }
}

/// Starts the updated Picco, if the user asked for that; called when the
/// window is closed.
pub fn restart() {
    if let Some(program) = RESTART.get() {
        let _ = std::process::Command::new(program).env(RESTARTED, "1").spawn();
    }
}

fn in_background<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Receiver<Result<T, String>> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work().map_err(|e| e.to_string()));
        ctx.request_repaint();
    });
    rx
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
