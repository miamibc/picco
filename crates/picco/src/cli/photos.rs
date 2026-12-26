//! Commands about photos and the library: `list`, `info`, `tag`, `star`,
//! `caption`, `rotate`, `duplicates` and `folders`.

use super::args::{Args, Stop, Word};
use super::{Command, Out, by_date, record};
use picco_core::colors::Color;
use picco_core::config;
use picco_core::folders::FolderRules;
use picco_core::library;
use picco_core::meta::PhotoMeta;
use picco_core::photos::{self, AlbumNames, Photos, Search};
use serde_json::json;
use std::path::{Path, PathBuf};

pub const LIST: Command = Command {
    name: "list",
    help: "\
Usage: picco list [options] [FOLDERS/PHOTOS...]

Prints the paths of the photos that fit everything asked for, one per line.
Without folders it looks through the whole library.

  --search TEXT         in the names of the file and its folder, the caption
                        and the tags
  --tag TAG             with this tag; may be given several times
  --starred             only starred photos
  --album NAME          from this album
  --since DATE          taken on this day or later: 2011-11-05, 2011-11 or 2011
  --until DATE          taken on this day or earlier; 2011 is up to its end
  --place TEXT          taken in this place, such as Tallinn or Estonia
  --color COLOR         red, orange, yellow, green, blue, purple, pink, white,
                        gray or black; looks at every photo, so it takes longer
  --videos              only videos
  --photos              no videos
  --hidden              hidden photos, too
  --sort name|date      the order; by folder and name without it
  --json                what Picco knows of each photo, as a JSON list
  -0, --null            paths end with a zero byte, for xargs -0
  -h, --help            this text
",
    run: list,
};

pub const INFO: Command = Command {
    name: "info",
    help: "\
Usage: picco info [--all] [--json] PHOTOS...

Prints what is known of the photos: date, place, size, camera, stars, caption,
tags, albums and edits.

  --all                 every field of the metadata, too: EXIF, XMP, IPTC...
  --json                as a JSON list
  -h, --help            this text
",
    run: info,
};

pub const TAG: Command = Command {
    name: "tag",
    help: "\
Usage: picco tag [--add TAG]... [--remove TAG]... FOLDERS/PHOTOS...

Adds tags to photos and takes them away. They are written to .picasa.ini, as
Picasa did; the photos themselves are not touched. A folder stands for all the
photos in it, except hidden ones.

  -a, --add TAG         may be given several times
  -r, --remove TAG      may be given several times
  -q, --quiet           only errors
  -h, --help            this text
",
    run: tag,
};

pub const STAR: Command = Command {
    name: "star",
    help: "\
Usage: picco star [--off] FOLDERS/PHOTOS...

Stars photos. A folder stands for all the photos in it, except hidden ones.

  --off                 takes the stars away
  -q, --quiet           only errors
  -h, --help            this text
",
    run: star,
};

pub const CAPTION: Command = Command {
    name: "caption",
    help: "\
Usage: picco caption --text TEXT FOLDERS/PHOTOS...

Gives photos a caption. It is written to .picasa.ini; the photos themselves are
not touched. A folder stands for all the photos in it, except hidden ones.

  --text TEXT           the caption; an empty one (--text \"\") takes it away
  -q, --quiet           only errors
  -h, --help            this text
",
    run: caption,
};

pub const ROTATE: Command = Command {
    name: "rotate",
    help: "\
Usage: picco rotate --by 90|180|270 FOLDERS/PHOTOS...

Turns photos clockwise. The turn is written to .picasa.ini; the photos
themselves are not touched. A folder stands for all the photos in it, except
hidden ones.

  --by DEGREES          90, 180 or 270
  -q, --quiet           only errors
  -h, --help            this text
",
    run: rotate,
};

pub const DUPLICATES: Command = Command {
    name: "duplicates",
    help: "\
Usage: picco duplicates [--json] [FOLDERS...]

Finds files that are the same to the last byte and prints them in groups, with
an empty line between groups. Nothing is deleted. Without folders it looks
through the whole library.

  --json                as a JSON list of lists
  -h, --help            this text
",
    run: duplicates,
};

pub const FOLDERS: Command = Command {
    name: "folders",
    help: "\
Usage: picco folders [--excluded] [--json]
       picco folders --add FOLDER... | --remove FOLDER...

Prints the folders of the library, adds some or leaves some out. The folders
themselves are not touched. A Picco that is open shows the change at once.

  --add                 add the folders that follow, with everything in them
  --remove              leave the folders that follow out of the library
  --excluded            print the folders left out inside the library's folders
  --json                both lists, as JSON
  -h, --help            this text
",
    run: folders,
};

fn list(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let (mut search, mut paths) = (Search::default(), Vec::new());
    let (mut date_order, mut as_json, mut end) = (false, false, b'\n');
    let date = |text: &str| photos::date(text);
    while let Some(word) = args.next()? {
        let name = match word {
            Word::Path(path) => {
                paths.push(path);
                continue;
            }
            Word::Option(name) => name,
        };
        match name.as_str() {
            "--search" => search.text = Some(args.text()?),
            "--tag" => search.tags.push(args.text()?),
            "--starred" => search.starred = true,
            "--album" => search.album = Some(args.text()?),
            "--since" => search.since = Some(args.read(date)?),
            "--until" => search.until = Some(args.read(date)?),
            "--place" => search.place = Some(args.text()?),
            "--color" => search.color = Some(args.read(color)?),
            "--videos" => search.videos = Some(true),
            "--photos" => search.videos = Some(false),
            "--hidden" => search.hidden = true,
            "--sort" => date_order = args.read(by_date)?,
            "--json" => as_json = true,
            "-0" | "--null" => end = 0,
            _ => return Err(args.unknown()),
        }
    }
    let mut found = if paths.is_empty() {
        Photos::of(photos::library_folders(&photos::library_rules()))
    } else {
        Photos::at(&paths, true)
    };
    io.problems(&found);
    found.retain(&search);
    if date_order {
        found.sort_by_date();
    }
    if as_json {
        let albums = AlbumNames::of(&found.folders);
        io.json(&found.iter().map(|(folder, file)| record::brief(folder, file, &albums)).collect::<Vec<_>>().into());
    } else {
        found.iter().for_each(|(_, file)| io.path(&file.path, end));
    }
    Ok(())
}

pub fn color(name: &str) -> Option<Color> {
    Color::ALL.into_iter().find(|c| c.name() == name)
}

fn info(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let (mut all, mut as_json, mut paths) = (false, false, Vec::new());
    while let Some(word) = args.next()? {
        match word {
            Word::Path(path) => paths.push(path),
            Word::Option(name) => match name.as_str() {
                "--all" => all = true,
                "--json" => as_json = true,
                _ => return Err(args.unknown()),
            },
        }
    }
    let found = chosen(paths, io)?;
    let albums = AlbumNames::of(&found.folders);
    let records: Vec<_> = found.iter().map(|(folder, file)| record::full(folder, file, &albums, all)).collect();
    if as_json {
        io.json(&records.into());
        return Ok(());
    }
    for (i, record) in records.iter().enumerate() {
        if i > 0 {
            io.line("");
        }
        io.line(record::as_text(record).trim_end());
    }
    Ok(())
}

fn tag(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let own = |text: &str| photos::plain_tag(text).map(str::to_owned);
    let (mut add, mut remove) = (Vec::new(), Vec::new());
    let paths = edit_words(args, io, |name, args| {
        match name {
            "-a" | "--add" => add.push(args.check(own)?),
            "-r" | "--remove" => remove.push(args.check(own)?),
            _ => return Err(args.unknown()),
        }
        Ok(())
    })?;
    if add.is_empty() && remove.is_empty() {
        return Err(Stop::Wrong("--add TAG or --remove TAG is missing".into()));
    }
    edit(paths, io, |meta| retag(meta, &add, &remove))
}

/// Takes `remove` away, then adds what the photo does not have yet.
pub fn retag(meta: &mut PhotoMeta, add: &[String], remove: &[String]) {
    meta.keywords.retain(|k| !remove.contains(k));
    for tag in add {
        if !meta.keywords.contains(tag) {
            meta.keywords.push(tag.clone());
        }
    }
}

fn star(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let mut on = true;
    let paths = edit_words(args, io, |name, args| match name {
        "--off" => {
            on = false;
            Ok(())
        }
        _ => Err(args.unknown()),
    })?;
    edit(paths, io, |meta| meta.star = on)
}

fn caption(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let mut text = None;
    let paths = edit_words(args, io, |name, args| match name {
        "--text" => {
            text = Some(args.check(|text| photos::plain_text(text).map(str::to_owned))?);
            Ok(())
        }
        _ => Err(args.unknown()),
    })?;
    let text = text.ok_or_else(|| Stop::Wrong("--text TEXT is missing".into()))?;
    edit(paths, io, |meta| meta.caption = Some(text.clone()).filter(|t| !t.is_empty()))
}

fn rotate(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let mut turns = None;
    let paths = edit_words(args, io, |name, args| match name {
        "--by" => {
            turns = Some(args.read(|v| ["90", "180", "270"].iter().position(|d| *d == v))? as u8 + 1);
            Ok(())
        }
        _ => Err(args.unknown()),
    })?;
    let turns = turns.ok_or_else(|| Stop::Wrong("--by 90, 180 or 270 is missing".into()))?;
    edit(paths, io, |meta| meta.rotate = (meta.rotate + turns) % 4)
}

/// Reads the words of a command that changes photos, whose own options
/// `option` takes; returns the paths.
fn edit_words(
    args: &mut Args,
    io: &mut Out,
    mut option: impl FnMut(&str, &mut Args) -> Result<(), Stop>,
) -> Result<Vec<PathBuf>, Stop> {
    let mut paths = Vec::new();
    while let Some(word) = args.next()? {
        match word {
            Word::Path(path) => paths.push(path),
            Word::Option(name) if name == "-q" || name == "--quiet" => io.quiet = true,
            Word::Option(name) => option(&name, args)?,
        }
    }
    Ok(paths)
}

fn chosen(paths: Vec<PathBuf>, io: &mut Out) -> Result<Photos, Stop> {
    if paths.is_empty() {
        return Err(Stop::Wrong("no folders or photos given".into()));
    }
    let found = Photos::at(&paths, false);
    io.problems(&found);
    Ok(found)
}

fn edit(paths: Vec<PathBuf>, io: &mut Out, change: impl Fn(&mut PhotoMeta)) -> Result<(), Stop> {
    let mut found = chosen(paths, io)?;
    let (changed, failed) = found.edit(change);
    crate::single::tell_photos_changed(&changed);
    for (path, error) in failed {
        io.problem(&path, error);
    }
    if !io.quiet {
        io.note(format!("Changed {} of {}", changed.len(), found.chosen.len()));
    }
    Ok(())
}

fn duplicates(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let (mut as_json, mut paths) = (false, Vec::new());
    while let Some(word) = args.next()? {
        match word {
            Word::Path(path) => paths.push(path),
            Word::Option(name) if name == "--json" => as_json = true,
            Word::Option(_) => return Err(args.unknown()),
        }
    }
    let found = if paths.is_empty() {
        Photos::of(photos::library_folders(&photos::library_rules()))
    } else {
        Photos::at(&paths, true)
    };
    io.problems(&found);
    let files: Vec<(PathBuf, u64)> = found.iter().map(|(_, f)| (f.path.clone(), f.size)).collect();
    let groups = library::find_duplicates(&files);
    if as_json {
        io.json(&json!(
            groups.iter().map(|g| g.iter().map(|p| record::path(p)).collect::<Vec<_>>()).collect::<Vec<_>>()
        ));
        return Ok(());
    }
    for (i, group) in groups.iter().enumerate() {
        if i > 0 {
            io.line("");
        }
        group.iter().for_each(|path| io.path(path, b'\n'));
    }
    Ok(())
}

fn folders(args: &mut Args, io: &mut Out) -> Result<(), Stop> {
    let (mut into, mut excluded, mut as_json, mut paths) = (None, false, false, Vec::new());
    while let Some(word) = args.next()? {
        match word {
            Word::Path(path) => paths.push(path),
            Word::Option(name) => match name.as_str() {
                "--add" | "--remove" if into.is_some() => {
                    return Err(Stop::Wrong("only one of --add and --remove at a time".into()));
                }
                "--add" => into = Some(true),
                "--remove" => into = Some(false),
                "--excluded" => excluded = true,
                "--json" => as_json = true,
                _ => return Err(args.unknown()),
            },
        }
    }
    let rules = photos::library_rules();
    let Some(into) = into else {
        if !paths.is_empty() {
            return Err(Stop::Wrong("--add or --remove is missing".into()));
        }
        if as_json {
            let list = |paths: &[PathBuf]| paths.iter().map(|p| record::path(p)).collect::<Vec<_>>();
            io.json(&json!({"watched": list(&rules.watched), "excluded": list(&rules.excluded)}));
        } else {
            let list = if excluded { &rules.excluded } else { &rules.watched };
            list.iter().for_each(|path| io.path(path, b'\n'));
        }
        return Ok(());
    };
    if paths.is_empty() {
        return Err(Stop::Wrong("no folders given".into()));
    }
    let mut new = rules.clone();
    for path in &paths {
        if let Err(why) = put(&mut new, path, into) {
            io.problem(path, why);
        }
    }
    if new != rules {
        config::save_watched_folders(&new.watched)
            .and_then(|()| config::save_excluded_folders(&new.excluded))
            .map_err(|e| Stop::Failed(format!("could not save the list of folders: {e}")))?;
        crate::single::tell_folders_changed();
    }
    Ok(())
}

/// Puts a folder into the library or leaves it out.
fn put(rules: &mut FolderRules, path: &Path, into: bool) -> Result<(), &'static str> {
    // One that is gone can still be taken out.
    let full = std::path::absolute(path).map_err(|_| "no such folder")?.components().collect::<PathBuf>();
    if into && !full.is_dir() {
        return Err("no such folder");
    }
    if rules.state(&full).in_library() == into {
        return Err(if into { "it is in the library already" } else { "it is not in the library" });
    }
    rules.set_in_library(&full, into);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::tests::run;
    use picco_core::image::RgbImage;

    fn gallery(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("picco-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, side) in [("a.png", 20), ("b.png", 30), ("copy of a.png", 20)] {
            RgbImage::new(side, side).save(dir.join(file)).unwrap();
        }
        dir
    }

    #[test]
    fn edits_and_finds_photos() {
        let dir = gallery("edit");
        let (all, a, b) = (dir.to_str().unwrap(), dir.join("a.png"), dir.join("b.png"));
        let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
        let (code, _, err) = run(&TAG, &["--add", "sea", "-a", "sun", a, b]);
        assert_eq!((code, err.as_str()), (0, "Changed 2 of 2\n"));
        assert_eq!(run(&TAG, &["-r", "sun", "-q", b]), (0, String::new(), String::new()));
        assert_eq!(run(&LIST, &["--tag", "sun", all]).1, format!("{a}\n"));
        assert_eq!(run(&LIST, &["--tag=Sea", "-0", all]).1, format!("{a}\0{b}\0"));

        run(&STAR, &[all]);
        run(&STAR, &["--off", b]);
        run(&CAPTION, &["--text", "Under = the [sun]", a]);
        run(&ROTATE, &["--by", "270", a]);
        run(&ROTATE, &["--by", "180", a]);
        assert_eq!(run(&LIST, &["--starred", "--search", "THE [sun", all]).1, format!("{a}\n"));
        let info: serde_json::Value = serde_json::from_str(&run(&INFO, &["--json", a]).1).unwrap();
        let info = &info[0];
        assert_eq!((&info["caption"], &info["rotate"]), (&json!("Under = the [sun]"), &json!(90)));
        assert_eq!((&info["star"], &info["tags"]), (&json!(true), &json!(["sea", "sun"])));
        assert_eq!((&info["width"], &info["height"]), (&json!(20), &json!(20)));
        assert!(run(&INFO, &[a]).1.contains("tags: sea, sun\n"));
        run(&CAPTION, &["--text", "", a]);
        assert!(!std::fs::read_to_string(dir.join(".picasa.ini")).unwrap().contains("caption"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prints_duplicates() {
        let dir = gallery("duplicates");
        let path = |name: &str| dir.join(name).display().to_string();
        let (code, out, _) = run(&DUPLICATES, &[dir.to_str().unwrap()]);
        assert_eq!((code, out), (0, format!("{}\n{}\n", path("a.png"), path("copy of a.png"))));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_what_is_wrong() {
        for (command, args, says) in [
            (&TAG, &["x"][..], "--add TAG or --remove TAG is missing"),
            (&TAG, &["--add", "a,b", "x"], "--add: \"a,b\": a tag has no commas"),
            (&STAR, &[], "no folders or photos given"),
            (&CAPTION, &["x"], "--text TEXT is missing"),
            (&CAPTION, &["--text", "a\nb", "x"], "line breaks"),
            (&ROTATE, &["--by", "45", "x"], "--by: \"45\""),
            (&LIST, &["--since", "05.11.2011"], "--since: \"05.11.2011\""),
            (&LIST, &["--color", "beige"], "--color: \"beige\""),
            (&FOLDERS, &["--add", "--remove", "x"], "only one"),
            (&FOLDERS, &["x"], "--add or --remove is missing"),
            (&INFO, &["--sort", "x"], "unknown option --sort"),
        ] {
            let (code, out, err) = run(command, args);
            assert!(code == 2 && out.is_empty() && err.contains(says), "{args:?}: {err}");
        }
        let (code, _, err) = run(&STAR, &["/no/such.jpg"]);
        assert!(code == 1 && err.contains("/no/such.jpg: no such file"), "{err}");
    }

    #[test]
    fn folders_go_in_and_out_of_the_library() {
        let dir = gallery("folders");
        let mut rules = FolderRules::default();
        assert_eq!(put(&mut rules, &dir, true), Ok(()));
        assert!(put(&mut rules, &dir, true).is_err() && put(&mut rules, &dir.join("gone"), false).is_ok());
        assert_eq!((rules.watched.len(), rules.excluded.len()), (1, 1));
        assert_eq!(put(&mut rules, &dir.join("no"), true), Err("no such folder"));
        assert_eq!(put(&mut rules, &dir, false), Ok(()));
        assert_eq!(rules, FolderRules::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
