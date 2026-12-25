//! `picco export`: photos with their edits into a folder, without a window,
//! for scripts. Its words are English whatever the interface speaks, so that
//! scripts can count on them.

use picco_core::export::{self, ExportOptions, Quality, Videos};
use picco_core::library::{self, MediaFile};
use picco_core::media::MediaKind;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

const HELP: &str = "\
Usage: picco export --to DIR [options] FOLDERS/FILES...

Writes photos as JPEG with all their edits from .picasa.ini. A folder is
exported with the folders inside it, which keep their places in DIR; of several
folders each gets a folder of its own there. Files that exist are never
overwritten: the new one gets a number after its name.

  --to DIR              where to; made if it is not there
  --max-side N          longest side in pixels; the original size without it
  --quality Q           auto (as the original, the default), normal, maximum,
                        minimum, or 1 to 100
  --watermark TEXT      text in the lower right corner
  --numbers             numbers before the file names, to keep the order
  --sort name|date      the order; by name without it
  --starred             only starred photos
  --hidden              hidden photos, too
  --videos copy|frame|mp4
                        copy videos as they are (the default), take the first
                        frame as a photo, or encode MP4 (H.264) cut at the trim
                        points; mp4 follows --max-side and --quality
  --quiet               only errors
  --help                this text

The exit code is 0 when all went well, 1 when a file failed, 2 when the command
is wrong.
";

#[derive(Default)]
struct Job {
    to: PathBuf,
    options: ExportOptions,
    by_date: bool,
    starred: bool,
    hidden: bool,
    quiet: bool,
    paths: Vec<PathBuf>,
}

/// Whether the command line asks for an export rather than a window. A
/// folder that is really called "export" still opens on its own.
pub fn wanted(args: &[OsString]) -> bool {
    args.first().is_some_and(|a| a == "export") && (args.len() > 1 || !Path::new("export").exists())
}

/// Runs `picco export` with what follows the word; returns the exit code.
pub fn export(args: &[OsString], out: &mut impl Write, err: &mut impl Write) -> i32 {
    let job = match parse(args) {
        Ok(Some(job)) => job,
        Ok(None) => {
            let _ = write!(out, "{HELP}");
            return 0;
        }
        Err(message) => {
            let _ = writeln!(err, "picco export: {message}\nTry: picco export --help");
            return 2;
        }
    };
    let mut failed = false;
    let mut files: Vec<(PathBuf, MediaFile)> = Vec::new();
    let folders = job.paths.iter().filter(|p| p.is_dir()).count();
    for path in &job.paths {
        match find(path, &job.to, folders > 1) {
            Ok(found) => files.extend(found),
            Err(message) => {
                let _ = writeln!(err, "{}: {message}", path.display());
                failed = true;
            }
        }
    }
    files.retain(|(_, f)| (job.hidden || !f.meta.hidden) && (!job.starred || f.meta.star));
    if job.by_date {
        // Within each folder; the folders stay in their order.
        for folder in files.chunk_by_mut(|a, b| a.0 == b.0) {
            folder.sort_by_cached_key(|(_, f)| f.sort_date());
        }
    }
    // Each folder of the export counts its own photos.
    let mut done = 0;
    for folder in files.chunk_by(|a, b| a.0 == b.0) {
        for (i, (dir, file)) in folder.iter().enumerate() {
            match export::export(file, dir, &job.options, (i + 1, folder.len())) {
                Ok(target) => {
                    done += 1;
                    if !job.quiet {
                        let _ = writeln!(out, "{}", target.display());
                    }
                }
                Err(e) => {
                    failed = true;
                    let _ = writeln!(err, "{}: {e}", file.path.display());
                }
            }
        }
    }
    if !job.quiet {
        let _ = writeln!(err, "Exported {done} of {} to {}", files.len(), job.to.display());
    }
    failed.into()
}

/// The photos at `path`, each with the folder it goes to.
fn find(path: &Path, to: &Path, apart: bool) -> Result<Vec<(PathBuf, MediaFile)>, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    if path.is_dir() {
        let base = match path.file_name() {
            Some(name) if apart => to.join(name),
            _ => to.to_owned(),
        };
        let folders = library::scan(&path);
        if folders.is_empty() {
            return Err("no photos or videos here".into());
        }
        let place = |dir: &Path| match dir.strip_prefix(&path) {
            Ok(inside) if inside != Path::new("") => base.join(inside),
            _ => base.clone(),
        };
        return Ok(folders
            .into_iter()
            .flat_map(|f| {
                let dir = place(&f.path);
                f.files.into_iter().map(move |file| (dir.clone(), file))
            })
            .collect());
    }
    if !path.is_file() {
        return Err("no such file or folder".into());
    }
    MediaKind::of(&path).ok_or("not a photo or a video Picco knows")?;
    let folder = path.parent().and_then(library::scan_one).ok_or("could not read its folder")?;
    let file = folder.files.into_iter().find(|f| f.path == path).ok_or("could not read it")?;
    Ok(vec![(to.to_owned(), file)])
}

/// `None` when help is asked for.
fn parse(args: &[OsString]) -> Result<Option<Job>, String> {
    let mut job = Job::default();
    let mut args = args.iter();
    let mut only_paths = false;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if only_paths || !text.starts_with("--") {
            job.paths.push(arg.into());
            continue;
        }
        let (name, joined) = match text.split_once('=') {
            Some((name, value)) => (name, Some(OsString::from(value))),
            None => (&*text, None),
        };
        let flag = matches!(name, "--" | "--help" | "--numbers" | "--starred" | "--hidden" | "--quiet");
        if flag && joined.is_some() {
            return Err(format!("{name} takes no value"));
        }
        let mut value = || joined.clone().or_else(|| args.next().cloned()).ok_or(format!("{name} needs a value"));
        let words = |value: OsString| value.to_string_lossy().into_owned();
        let wrong = |value: &str| format!("{name}: {value:?} is not one of its values");
        match name {
            "--" => only_paths = true,
            "--help" => return Ok(None),
            "--numbers" => job.options.numbers = true,
            "--starred" => job.starred = true,
            "--hidden" => job.hidden = true,
            "--quiet" => job.quiet = true,
            "--to" => job.to = value()?.into(),
            "--watermark" => job.options.watermark = Some(words(value()?)),
            "--max-side" => {
                let v = words(value()?);
                job.options.max_side = Some(v.parse().ok().filter(|n| *n >= 2).ok_or_else(|| wrong(&v))?);
            }
            "--quality" => {
                let v = words(value()?);
                job.options.quality = Quality::from_key(&v).ok_or_else(|| wrong(&v))?;
            }
            "--videos" => {
                let v = words(value()?);
                job.options.videos = Videos::from_key(&v).ok_or_else(|| wrong(&v))?;
            }
            "--sort" => {
                let v = words(value()?);
                job.by_date = match v.as_str() {
                    "date" => true,
                    "name" => false,
                    _ => return Err(wrong(&v)),
                };
            }
            _ => return Err(format!("unknown option {name}")),
        }
    }
    if job.to.as_os_str().is_empty() {
        return Err("--to DIR is missing".into());
    }
    if job.paths.is_empty() {
        return Err("no folders or files given".into());
    }
    Ok(Some(job))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use picco_core::image;

    fn run(args: &[&str]) -> (i32, String, String) {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = export(&args, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn exports_folders_with_edits() {
        let dir = std::env::temp_dir().join(format!("picco-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let gallery = dir.join("gallery");
        std::fs::create_dir_all(gallery.join("inner")).unwrap();
        for name in ["a.png", "b.png", "c.png", "inner/d.png"] {
            RgbImage::from_pixel(60, 40, Rgb([200, 40, 40])).save(gallery.join(name)).unwrap();
        }
        let ini = "[a.png]\r\nstar=yes\r\nfilters=bw=1;\r\n[b.png]\r\nstar=yes\r\nrotate=rotate(1)\r\n[c.png]\r\nhidden=yes\r\n";
        std::fs::write(gallery.join(".picasa.ini"), ini).unwrap();
        let (from, to) = (gallery.to_str().unwrap(), dir.join("out"));
        let to = to.to_str().unwrap();

        let (code, out, err) = run(&["--to", to, "--max-side=30", "--numbers", from]);
        assert_eq!((code, out.lines().count()), (0, 3), "{err}");
        let gray = image::open(dir.join("out/1-a.jpg")).unwrap().to_rgb8();
        assert_eq!(gray.dimensions(), (30, 20));
        assert!(gray.get_pixel(5, 5).0[0].abs_diff(gray.get_pixel(5, 5).0[2]) < 6);
        assert_eq!(image::image_dimensions(dir.join("out/2-b.jpg")).unwrap(), (20, 30));
        assert!(dir.join("out/inner/1-d.jpg").is_file() && !dir.join("out/3-c.jpg").exists());

        // One file by name, starred only, and a path that is not there.
        let to = dir.join("one");
        let photo = gallery.join("c.png");
        let args = ["--to", to.to_str().unwrap(), "--hidden", "--quiet", photo.to_str().unwrap(), "/no/such"];
        let (code, out, err) = run(&args);
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains("/no/such: no such file") && to.join("c.jpg").is_file(), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_what_is_wrong_with_the_command() {
        for (args, says) in [
            (&["x"][..], "--to DIR is missing"),
            (&["--to", "out"], "no folders"),
            (&["--to"], "--to needs a value"),
            (&["--to", "out", "--quality", "200", "x"], "--quality: \"200\""),
            (&["--starred=yes", "x"], "takes no value"),
            (&["--overwrite", "x"], "unknown option --overwrite"),
        ] {
            let (code, _, err) = run(args);
            assert!(code == 2 && err.contains(says), "{args:?}: {err}");
        }
        assert!(run(&["--help"]).1.starts_with("Usage: picco export"));
    }
}
