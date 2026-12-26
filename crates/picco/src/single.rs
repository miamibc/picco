//! One Picco at a time. The first one holds a lock in Picco's settings
//! folder. A later start leaves what it was asked to open (photos, folders,
//! or nothing, only to bring Picco to the front) as a letter in the inbox
//! there, waits for the first one to take it, and quits. The folder belongs
//! to the user alone, so no one else can send Picco anything.

use eframe::egui;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

/// How often the first Picco looks into its inbox, and how long a later
/// one waits for it to take the letter.
const LOOK: Duration = Duration::from_millis(200);
const WAIT: Duration = Duration::from_secs(3);
/// Letters and drafts older than this are from a start that gave up
/// waiting; they are thrown away unread.
const STALE: Duration = Duration::from_secs(30);
/// The most a letter may hold.
const MOST: u64 = 1 << 20;

pub enum Start {
    /// This is the only Picco; it keeps the lock while it runs.
    First(First),
    /// Another Picco runs; this is its inbox.
    Second(PathBuf),
    /// No settings folder to meet in: Picco runs on its own.
    Alone,
}

/// What a later start asks of the Picco that runs.
#[derive(Debug, PartialEq)]
pub enum Letter {
    /// To open these photos and folders and to come to the front.
    Open(Vec<PathBuf>),
    /// To read these folders' `.picasa.ini` again: a command changed them.
    Changed(Vec<PathBuf>),
    /// To read the lists of folders again.
    Folders,
}

impl Letter {
    /// The ending of the letter's file.
    fn kind(&self) -> &'static str {
        match self {
            Self::Open(_) => "letter",
            Self::Changed(_) => "changed",
            Self::Folders => "folders",
        }
    }
}

pub struct First {
    lock: File,
    inbox: PathBuf,
}

pub fn start() -> Start {
    let Some(dir) = picco_core::config::config_dir() else { return Start::Alone };
    let inbox = dir.join("inbox");
    if private_dir(&inbox).is_err() {
        return Start::Alone;
    }
    let Ok(lock) = File::options().create(true).write(true).truncate(false).open(dir.join("instance.lock")) else {
        return Start::Alone;
    };
    // After an update the old Picco may still be on its way out.
    let patience = std::env::var_os(crate::updates::RESTARTED).map_or(Duration::ZERO, |_| Duration::from_secs(10));
    let deadline = Instant::now() + patience;
    let mut locked = lock.try_lock();
    while matches!(locked, Err(fs::TryLockError::WouldBlock)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        locked = lock.try_lock();
    }
    match locked {
        Ok(()) => Start::First(First { lock, inbox }),
        Err(fs::TryLockError::WouldBlock) => Start::Second(inbox),
        Err(_) => Start::Alone,
    }
}

/// Hands `args` (photos and folders, as given on the command line) to the
/// Picco that runs; false if it did not take them in time.
pub fn hand_over(inbox: &Path, args: &[PathBuf]) -> bool {
    let paths = args.iter().filter_map(|path| std::path::absolute(path).ok()).collect();
    let Ok(path) = post(inbox, &Letter::Open(paths)) else { return false };
    allow_to_come_forward();
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if !path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Taken at the last moment, or not at all.
    fs::remove_file(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Puts a letter into the inbox; returns its file, which goes away once the
/// letter is taken.
fn post(inbox: &Path, letter: &Letter) -> std::io::Result<PathBuf> {
    let paths = match letter {
        Letter::Open(paths) | Letter::Changed(paths) => paths.as_slice(),
        Letter::Folders => &[],
    };
    let text = paths.iter().map(|path| to_bytes(path)).collect::<Vec<_>>().join(&0u8);
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let name = format!("{}-{nanos}", std::process::id());
    let (draft, path) = (inbox.join(format!("{name}.tmp")), inbox.join(format!("{name}.{}", letter.kind())));
    // Written whole before it shows up as a letter.
    fs::write(&draft, &text).and_then(|()| fs::rename(&draft, &path)).inspect_err(|_| {
        let _ = fs::remove_file(&draft);
    })?;
    Ok(path)
}

/// Tells the Picco that runs, if one does, that a command changed what is
/// known of `photos`. It would write its own, older idea over it otherwise.
pub fn tell_photos_changed(photos: &[PathBuf]) {
    let mut folders: Vec<PathBuf> = photos.iter().filter_map(|p| Some(p.parent()?.to_owned())).collect();
    folders.dedup();
    if !folders.is_empty() {
        tell(&Letter::Changed(folders));
    }
}

/// The same for the lists of folders in the library.
pub fn tell_folders_changed() {
    tell(&Letter::Folders);
}

/// Tests change photos too, and must not write to a real Picco's inbox.
#[cfg(test)]
fn tell(_letter: &Letter) {}

#[cfg(not(test))]
fn tell(letter: &Letter) {
    let Some(dir) = picco_core::config::config_dir() else { return };
    let Ok(lock) = File::options().write(true).open(dir.join("instance.lock")) else { return };
    // The lock is free: no Picco runs. Let go of at once.
    if matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)) {
        let _ = post(&dir.join("inbox"), letter);
    }
}

impl First {
    /// Watches the inbox; each letter comes out of the receiver and wakes `ctx`. The lock goes with the watcher and holds while Picco runs.
    pub fn listen(self, ctx: egui::Context) -> Receiver<Letter> {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _lock = self.lock;
            loop {
                for letter in letters(&self.inbox) {
                    if tx.send(letter).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                std::thread::sleep(LOOK);
            }
        });
        rx
    }
}

/// The letters in `inbox`, each taken out as it is read.
fn letters(inbox: &Path) -> Vec<Letter> {
    let Ok(entries) = fs::read_dir(inbox) else { return Vec::new() };
    let mut letters = Vec::new();
    for path in entries.flatten().map(|entry| entry.path()) {
        let age = fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let stale = age.is_none_or(|age| age > STALE);
        match path.extension().and_then(|e| e.to_str()) {
            Some(kind @ ("letter" | "changed" | "folders")) if !stale => {
                let mut bytes = Vec::new();
                let read = File::open(&path).and_then(|file| file.take(MOST).read_to_end(&mut bytes));
                // Removed before it counts, so no letter is read twice.
                if read.is_ok() && fs::remove_file(&path).is_ok() {
                    let paths = bytes.split(|&b| b == 0).filter(|p| !p.is_empty()).map(from_bytes).collect();
                    letters.push(match kind {
                        "letter" => Letter::Open(paths),
                        "changed" => Letter::Changed(paths),
                        _ => Letter::Folders,
                    });
                }
            }
            // Left over from a start that gave up; a fresh draft is still
            // being written.
            Some("letter" | "changed" | "folders" | "tmp") if stale => {
                let _ = fs::remove_file(&path);
            }
            _ => {}
        }
    }
    letters
}

/// A folder only its owner can enter.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(unix)]
fn to_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn to_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(not(unix))]
fn from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Lets the Picco that runs bring its window to the front: Windows allows
/// that only to the program the user just started, which is this one.
fn allow_to_come_forward() {
    #[cfg(windows)]
    // SAFETY: a plain call without pointers.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
            windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_carries_paths_and_is_read_once() {
        let inbox = std::env::temp_dir().join(format!("picco-inbox-{}", std::process::id()));
        private_dir(&inbox).unwrap();
        let reader = {
            let inbox = inbox.clone();
            std::thread::spawn(move || {
                let deadline = Instant::now() + WAIT;
                loop {
                    let found = letters(&inbox);
                    if !found.is_empty() || Instant::now() > deadline {
                        return found;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        };
        let args = [PathBuf::from("/tmp/a photo.jpg"), PathBuf::from("/tmp/Фото")];
        assert!(hand_over(&inbox, &args), "taken");
        let found = reader.join().unwrap();
        assert_eq!(found, [Letter::Open(args.iter().map(|p| std::path::absolute(p).unwrap()).collect())]);
        assert!(letters(&inbox).is_empty(), "read once");
        let changed = Letter::Changed(args.to_vec());
        for letter in [changed, Letter::Folders] {
            assert!(!post(&inbox, &letter).unwrap().with_extension("tmp").exists());
            assert_eq!(letters(&inbox), [letter]);
        }
        // With no one to take it, the letter is taken back.
        assert!(!hand_over(&inbox, &[]));
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
        fs::remove_dir_all(&inbox).unwrap();
    }
}
