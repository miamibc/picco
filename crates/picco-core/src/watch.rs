//! Notices what other programs did in the folders of the library: photos that
//! came, went or changed, new folders, and changes to `.picasa.ini`.
//!
//! Folders are simply looked at again from time to time. System notifications
//! (inotify and the like) do not work on network drives, and need a watch for
//! every folder.

use crate::folders::FolderRules;
use crate::library::{self, Folder, MediaFile};
use crate::media::MediaKind;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Size and time of the last change: what tells a file changed.
pub type Stamp = (u64, Option<SystemTime>);

/// A file changed this recently is probably still being written: it waits for
/// the next look.
const SETTLING: Duration = Duration::from_secs(2);

/// What the library knows of a folder, to compare with the disk.
pub struct Known {
    files: HashMap<PathBuf, Stamp>,
    ini: Option<Stamp>,
}

pub fn known<'a>(folders: impl IntoIterator<Item = &'a Folder>) -> HashMap<PathBuf, Known> {
    folders
        .into_iter()
        .map(|folder| {
            let files = folder.files.iter().map(|f| (f.path.clone(), (f.size, f.modified))).collect();
            (folder.path.clone(), Known { files, ini: folder.ini_stamp })
        })
        .collect()
}

pub enum Change {
    /// A folder that was not in the library.
    Folder(Folder),
    /// Files that came or changed, files that went; the INI may have changed.
    Files { folder: PathBuf, found: Vec<MediaFile>, gone: Vec<PathBuf> },
}

/// Compares one folder with the disk, without the folders inside it.
pub fn look_at(dir: &Path, known: &HashMap<PathBuf, Known>) -> Vec<Change> {
    look(dir, known.get(dir)).ok().and_then(|(change, _)| change).into_iter().collect()
}

/// Compares the whole library with the disk. `visiting` are folders shown
/// without being in the library.
pub fn look_at_all(rules: &FolderRules, visiting: &[PathBuf], known: &HashMap<PathBuf, Known>) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut seen = HashSet::new();
    // Folders that cannot be read now, such as a drive that is not plugged
    // in: what was in them stays as it was.
    let mut unreadable = Vec::new();
    let mut pending: Vec<(PathBuf, bool)> = rules.watched.iter().map(|root| (root.clone(), true)).collect();
    pending.extend(visiting.iter().map(|dir| (dir.clone(), false)));
    while let Some((dir, deeper)) = pending.pop() {
        if deeper && rules.excluded.contains(&dir) || !seen.insert(dir.clone()) {
            continue;
        }
        match look(&dir, known.get(&dir)) {
            Ok((change, subfolders)) => {
                changes.extend(change);
                if deeper {
                    pending.extend(subfolders.into_iter().map(|sub| (sub, true)));
                }
            }
            Err(_) => unreadable.push(dir),
        }
    }
    for (dir, folder) in known {
        if !seen.contains(dir) && !unreadable.iter().any(|u| dir.starts_with(u)) {
            let gone = folder.files.keys().cloned().collect();
            changes.push(Change::Files { folder: dir.clone(), found: Vec::new(), gone });
        }
    }
    changes
}

fn look(dir: &Path, known: Option<&Known>) -> std::io::Result<(Option<Change>, Vec<PathBuf>)> {
    let (mut here, mut subfolders) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if !library::is_skipped_dir(&path) {
                subfolders.push(path);
            }
        } else if let Some(kind) = MediaKind::of(&path) {
            here.push((library::stamp(&path).unwrap_or_default(), path, kind));
        }
    }
    let ini = library::ini_stamp(dir);
    let now = SystemTime::now();
    let settled = |stamp: &Stamp| {
        let age = stamp.1.and_then(|at| now.duration_since(at).ok());
        age.is_none_or(|age| age >= SETTLING)
    };
    let Some(known) = known else {
        if !here.iter().any(|(stamp, ..)| settled(stamp)) {
            return Ok((None, subfolders));
        }
        let folder = library::scan_one(dir).map(|mut folder| {
            folder.files.retain(|f| settled(&(f.size, f.modified)));
            folder
        });
        return Ok((folder.filter(|f| !f.files.is_empty()).map(Change::Folder), subfolders));
    };
    let paths: HashSet<&PathBuf> = here.iter().map(|(_, path, _)| path).collect();
    let gone: Vec<PathBuf> = known.files.keys().filter(|path| !paths.contains(path)).cloned().collect();
    let found: Vec<MediaFile> = here
        .iter()
        .filter(|(stamp, path, _)| known.files.get(path) != Some(stamp) && settled(stamp))
        .map(|(_, path, kind)| MediaFile::new(path.clone(), *kind))
        .collect();
    let change = !gone.is_empty() || !found.is_empty() || ini != known.ini;
    Ok((change.then(|| Change::Files { folder: dir.to_path_buf(), found, gone }), subfolders))
}

/// The photos to draw anew.
#[derive(Default)]
pub struct Touched {
    /// Files that came, changed or went.
    pub files: HashSet<PathBuf>,
    /// Photos with other settings in the INI: edits, tags and so on.
    pub settings: HashSet<PathBuf>,
}

/// Takes the changes into the library.
pub fn take_in(folders: &mut Vec<Folder>, changes: Vec<Change>) -> Touched {
    let mut touched = Touched::default();
    let mut came = false;
    for change in changes {
        match change {
            Change::Folder(new) => {
                if !folders.iter().any(|f| f.path == new.path) {
                    touched.files.extend(new.files.iter().map(|f| f.path.clone()));
                    folders.push(new);
                    came = true;
                }
            }
            Change::Files { folder, mut found, mut gone } => {
                let Some(folder) = folders.iter_mut().find(|f| f.path == folder) else { continue };
                // Since the look, Picco itself may have moved or deleted some.
                found.retain(|f| f.path.exists());
                gone.retain(|path| !path.exists());
                let replaced: HashSet<&PathBuf> = gone.iter().chain(found.iter().map(|f| &f.path)).collect();
                folder.files.retain(|f| !replaced.contains(&f.path));
                touched.files.extend(replaced.into_iter().cloned());
                if !found.is_empty() {
                    folder.files.append(&mut found);
                    library::sort_files(&mut folder.files);
                }
                if folder.files.is_empty() {
                    continue;
                }
                // Read here rather than in the look: Picco may have written it since.
                if let Ok(changed) = folder.reload_ini() {
                    touched.settings.extend(changed.into_iter().map(|i| folder.files[i].path.clone()));
                }
            }
        }
    }
    folders.retain(|f| !f.files.is_empty());
    if came {
        library::sort_folders(folders);
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(path: &Path, side: u32) {
        crate::image::RgbImage::new(side, side).save(path).unwrap();
        // Written a while ago, not just now.
        let then = SystemTime::now() - Duration::from_secs(60);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(then).unwrap();
    }

    #[test]
    fn takes_in_what_changed_on_disk() {
        let dir = std::env::temp_dir().join(format!("picco-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["in/one", "in/two", "in/out", "drive"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            photo(&dir.join(sub).join("a.png"), 4);
        }
        photo(&dir.join("in/one/c.png"), 4);
        let rules =
            FolderRules { watched: vec![dir.join("in"), dir.join("drive")], excluded: vec![dir.join("in/out")] };
        let mut folders: Vec<Folder> =
            rules.watched.iter().flat_map(|root| library::scan_excluding(root, &rules.excluded)).collect();
        library::sort_folders(&mut folders);
        let names = |folders: &[Folder]| -> Vec<String> {
            let name = |f: &MediaFile| f.path.strip_prefix(&dir).unwrap().display().to_string().replace('\\', "/");
            folders.iter().flat_map(|f| f.files.iter().map(name)).collect()
        };
        let look = |folders: &[Folder]| look_at_all(&rules, &[], &known(folders));
        assert_eq!(names(&folders), ["drive/a.png", "in/one/a.png", "in/one/c.png", "in/two/a.png"]);
        assert!(look(&folders).is_empty());

        // A file comes, one changes, one goes; a folder comes, one goes; a
        // drive is unplugged; a photo gets a star; one is still being copied.
        photo(&dir.join("in/one/b.png"), 4);
        photo(&dir.join("in/one/a.png"), 40);
        std::fs::remove_file(dir.join("in/one/c.png")).unwrap();
        std::fs::create_dir_all(dir.join("in/new")).unwrap();
        photo(&dir.join("in/new/n.png"), 4);
        std::fs::remove_dir_all(dir.join("in/two")).unwrap();
        std::fs::remove_dir_all(dir.join("drive")).unwrap();
        std::fs::write(dir.join("in/one/.picasa.ini"), "[Picasa]\r\nname=First\r\n[b.png]\r\nstar=yes\r\n").unwrap();
        std::fs::write(dir.join("in/one/half.png"), "half").unwrap();
        let changes = look(&folders);
        let touched = take_in(&mut folders, changes);
        assert_eq!(names(&folders), ["drive/a.png", "in/new/n.png", "in/one/a.png", "in/one/b.png"]);
        assert_eq!(touched.files.len(), 5, "{:?}", touched.files);
        let one = &folders[2];
        assert!(one.name == "First" && one.files[1].meta.star && !one.files[0].meta.star);
        assert!(look(&folders).is_empty());

        // The INI alone, in the one folder looked at.
        std::fs::remove_file(dir.join("in/one/.picasa.ini")).unwrap();
        let changes = look_at(&dir.join("in/one"), &known(&folders));
        let touched = take_in(&mut folders, changes);
        assert_eq!((touched.files.len(), touched.settings), (0, HashSet::from([dir.join("in/one/b.png")])));
        assert_eq!(folders[2].name, "one");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
