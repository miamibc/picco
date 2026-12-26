//! `picco collage` and `picco movie`: new pictures and films from photos.

use super::args::{Args, Stop, Word};
use super::{Command, Out, by_date};
use picco_core::collage::{self, Background, Border, CollageOptions, Item, Layout};
use picco_core::image::DynamicImage;
use picco_core::library::MediaFile;
use picco_core::media::MediaKind;
use picco_core::movie::{self, MovieOptions};
use picco_core::photos::Photos;
use picco_core::{export, video};
use std::path::{Path, PathBuf};

pub const COLLAGE: Command = Command {
    name: "collage",
    help: "\
Usage: picco collage --to FILE [options] FOLDERS/PHOTOS...

Puts photos with their edits on one page and saves it as a new picture: JPEG,
PNG or WebP, by the ending of FILE. A file that exists is not overwritten.

  --to FILE             the new picture
  --layout LAYOUT       mosaic (the default), frame, grid, contact or exposure
  --width N             width of the page in pixels; 3000 without it
  --aspect W:H          shape of the page; 3:2 without it
  --border BORDER       white (the default), instant or none
  --background RRGGBB   color of the page; ffffff without it
  --spacing N           gap between the photos, 0 to 10 percent; 1 without it
  --captions            write the photos' captions under them
  --no-shadows          no shadows behind the photos
  --title TEXT          header of a contact sheet
  --shuffle N           mix the photos; another number, another order
  --sort name|date      the order; as given without it
  -q, --quiet           only errors
  -h, --help            this text
",
    run: make_collage,
};

pub const MOVIE: Command = Command {
    name: "movie",
    help: "\
Usage: picco movie --to FILE.mp4 [options] FOLDERS/PHOTOS...

Makes an MP4 film of photos with their edits; videos are left out. It needs
ffmpeg. A file that exists is not overwritten.

  --to FILE.mp4         the new film
  --size 720|1080       height of the picture; 720 without it
  --seconds N           time for each photo; 3 without it
  --fade N              seconds of crossfade, 0 for none; 1 without it
  --audio FILE          music; it is cut at the end of the film
  --sort name|date      the order; as given without it
  -q, --quiet           only errors
  -h, --help            this text
",
    run: make_movie,
};

/// What both commands take.
#[derive(Default)]
struct Job {
    to: PathBuf,
    by_date: bool,
    paths: Vec<PathBuf>,
}

impl Job {
    fn read(
        args: &mut Args,
        io: &mut Out,
        mut option: impl FnMut(&str, &mut Args) -> Result<(), Stop>,
    ) -> Result<Self, Stop> {
        let mut job = Self::default();
        while let Some(word) = args.next()? {
            match word {
                Word::Path(path) => job.paths.push(path),
                Word::Option(name) => match name.as_str() {
                    "--to" => job.to = args.value()?.into(),
                    "--sort" => job.by_date = args.read(by_date)?,
                    "-q" | "--quiet" => io.quiet = true,
                    name => option(name, args)?,
                },
            }
        }
        if job.to.as_os_str().is_empty() {
            return Err(Stop::Wrong("--to FILE is missing".into()));
        }
        if job.paths.is_empty() {
            return Err(Stop::Wrong("no folders or photos given".into()));
        }
        Ok(job)
    }

    /// The photos to use, once it is sure that the result has a place.
    fn photos(&self, endings: &[&str], io: &mut Out) -> Result<Vec<MediaFile>, Stop> {
        let ending = self.to.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
        if !endings.contains(&ending.as_str()) {
            return Err(Stop::Wrong(format!("--to: the file has to end with .{}", endings.join(", ."))));
        }
        if self.to.exists() {
            return Err(Stop::Failed(format!("{}: the file exists already", self.to.display())));
        }
        let dir = self.to.parent().filter(|d| *d != Path::new("")).unwrap_or(Path::new("."));
        if !dir.is_dir() {
            return Err(Stop::Failed(format!("{}: no such folder", dir.display())));
        }
        let mut found = Photos::at(&self.paths, false);
        io.problems(&found);
        if self.by_date {
            found.sort_by_date();
        }
        let photos: Vec<MediaFile> = found.files().into_iter().filter(|f| f.kind != MediaKind::Video).collect();
        if photos.is_empty() { Err(Stop::Failed("no photos to work with".into())) } else { Ok(photos) }
    }
}

fn layout(name: &str) -> Option<Layout> {
    Some(match name {
        "mosaic" => Layout::Mosaic,
        "frame" => Layout::FrameMosaic,
        "grid" => Layout::Grid,
        "contact" => Layout::ContactSheet,
        "exposure" => Layout::MultipleExposure,
        _ => return None,
    })
}

fn border(name: &str) -> Option<Border> {
    Some(match name {
        "none" => Border::None,
        "white" => Border::White,
        "instant" => Border::InstantCamera,
        _ => return None,
    })
}

fn aspect(text: &str) -> Option<f32> {
    let (w, h) = text.split_once(':')?;
    let ratio = w.parse::<f32>().ok()? / h.parse::<f32>().ok()?;
    (0.2..=5.0).contains(&ratio).then_some(ratio)
}

fn within(text: &str, range: std::ops::RangeInclusive<f32>) -> Option<f32> {
    text.parse().ok().filter(|n| range.contains(n))
}

fn make_collage(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let mut options = CollageOptions { width: 3000, ..CollageOptions::default() };
    let mut shuffle = None;
    let job = Job::read(args, io, |name, args| {
        match name {
            "--layout" => options.layout = args.read(layout)?,
            "--width" => options.width = args.read(|v| v.parse().ok().filter(|n| (64..=20_000).contains(n)))?,
            "--aspect" => options.aspect = args.read(aspect)?,
            "--border" => options.border = args.read(border)?,
            "--background" => {
                let color = |v: &str| {
                    v.bytes()
                        .all(|b| b.is_ascii_hexdigit())
                        .then_some(v)
                        .filter(|v| v.len() == 6)
                        .and_then(|v| u32::from_str_radix(v, 16).ok())
                };
                options.background = Background::Color(args.read(color)?);
            }
            "--spacing" => options.spacing = args.read(|v| within(v, 0.0..=10.0))? / 100.0,
            "--captions" => options.captions = true,
            "--no-shadows" => options.shadows = false,
            "--title" => options.title = args.text()?,
            "--shuffle" => shuffle = Some(args.read(|v| v.parse::<u64>().ok())?),
            _ => return Err(args.unknown()),
        }
        Ok(())
    })?;
    let photos = job.photos(&["jpg", "jpeg", "png", "webp"], io)?;
    let mut items = Vec::new();
    for file in &photos {
        match export::render_full(file) {
            // Plenty for a page, and hundreds of them fit in the memory.
            Ok(image) => {
                let caption = file.meta.caption.clone();
                items.push(Item { image: image.thumbnail(1600, 1600), name: file.name(), caption });
            }
            Err(e) => io.problem(&file.path, e),
        }
    }
    if items.is_empty() {
        return Err(Stop::Failed("no photos to work with".into()));
    }
    let mut order: Vec<&Item> = items.iter().collect();
    if let Some(seed) = shuffle {
        options.seed = seed;
        order = collage::shuffled(&order, seed);
    }
    let page = DynamicImage::ImageRgba8(collage::render(&order, &options)).to_rgb8();
    page.save(&job.to).map_err(|e| Stop::Failed(format!("{}: {e}", job.to.display())))?;
    if !io.quiet {
        io.path(&job.to, b'\n');
    }
    Ok(())
}

fn make_movie(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let mut options = MovieOptions::default();
    let job = Job::read(args, io, |name, args| {
        match name {
            "--size" => {
                let size = |v: &str| [("720", (1280, 720)), ("1080", (1920, 1080))].into_iter().find(|s| s.0 == v);
                (options.width, options.height) = args.read(size)?.1;
            }
            "--seconds" => options.seconds = args.read(|v| within(v, 0.1..=3600.0))?,
            "--fade" => options.fade = args.read(|v| within(v, 0.0..=60.0))?,
            "--audio" => options.audio = Some(args.value()?.into()),
            _ => return Err(args.unknown()),
        }
        Ok(())
    })?;
    if let Some(audio) = options.audio.as_ref().filter(|a| !a.is_file()) {
        return Err(Stop::Failed(format!("{}: no such file", audio.display())));
    }
    if video::ffmpeg().is_none() {
        return Err(Stop::Failed("ffmpeg is not installed".into()));
    }
    let photos = job.photos(&["mp4"], io)?;
    movie::make_movie(&photos, &job.to, &options, |_, _| ()).map_err(|e| {
        // ffmpeg may leave a piece of a film.
        let _ = std::fs::remove_file(&job.to);
        Stop::Failed(e.to_string())
    })?;
    if !io.quiet {
        io.path(&job.to, b'\n');
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::tests::run;
    use picco_core::image::{self, Rgb, RgbImage};

    #[test]
    fn makes_a_collage_and_a_movie() {
        let dir = std::env::temp_dir().join(format!("picco-cli-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        for (name, color) in [("a.png", [220, 40, 40]), ("b.png", [40, 40, 220])] {
            RgbImage::from_pixel(120, 80, Rgb(color)).save(dir.join("in").join(name)).unwrap();
        }
        let (photos, to) = (dir.join("in"), dir.join("page.png"));
        let (photos, to) = (photos.to_str().unwrap(), to.to_str().unwrap());
        let args = ["--to", to, "--width", "400", "--aspect", "2:1", "--layout=grid", photos];
        assert_eq!(run(&COLLAGE, &args), (0, format!("{to}\n"), String::new()));
        assert_eq!(image::image_dimensions(to).unwrap(), (400, 200));
        let (code, _, err) = run(&COLLAGE, &args);
        assert!(code == 1 && err.contains("exists already"), "{err}");

        if video::ffmpeg().is_some() {
            let film = dir.join("film.mp4");
            let args = ["--to", film.to_str().unwrap(), "--seconds", "0.4", "--fade", "0.2", "-q", photos];
            assert_eq!(run(&MOVIE, &args), (0, String::new(), String::new()));
            assert!(video::probe(&film).is_ok());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_what_is_wrong() {
        for (command, args, says) in [
            (&COLLAGE, &["x"][..], "--to FILE is missing"),
            (&COLLAGE, &["--to", "a.jpg"], "no folders or photos"),
            (&COLLAGE, &["--to", "a.gif", "x"], "has to end with .jpg"),
            (&COLLAGE, &["--aspect", "0:3"], "--aspect: \"0:3\""),
            (&COLLAGE, &["--background", "+12345"], "--background"),
            (&MOVIE, &["--size", "480"], "--size: \"480\""),
        ] {
            let (code, _, err) = run(command, args);
            assert!(code == 2 && err.contains(says), "{args:?}: {err}");
        }
    }
}
