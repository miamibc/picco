//! Photos chosen by path or by what is known of them, for work without a
//! window: the command line and AI agents.

use crate::album_file;
use crate::colors::{Color, Colors};
use crate::config;
use crate::folders::FolderRules;
use crate::library::{self, Folder, MediaFile};
use crate::media::MediaKind;
use crate::meta::PhotoMeta;
use crate::thumbnail;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

/// The library's rules, `~/Pictures` when nothing is watched yet.
pub fn library_rules() -> FolderRules {
    let mut watched = config::load_watched_folders();
    if watched.is_empty() {
        watched.extend(config::default_pictures_dir());
    }
    FolderRules { watched, excluded: config::load_excluded_folders() }
}

/// Every folder of the library with its photos, each once.
pub fn library_folders(rules: &FolderRules) -> Vec<Folder> {
    let mut folders: Vec<Folder> =
        rules.watched.iter().flat_map(|root| library::scan_excluding(root, &rules.excluded)).collect();
    folders.sort_by(|a, b| a.path.cmp(&b.path));
    folders.dedup_by(|a, b| a.path == b.path);
    library::sort_folders(&mut folders);
    folders
}

/// Photos picked out of folders, in the order they were asked for.
#[derive(Default)]
pub struct Photos {
    pub folders: Vec<Folder>,
    /// `(folder index, file index)` of the photos meant.
    pub chosen: Vec<(usize, usize)>,
    /// What could not be found, and why.
    pub problems: Vec<(PathBuf, String)>,
    /// `chosen` again, to look a photo up at once.
    known: HashSet<(usize, usize)>,
}

impl Photos {
    /// Every photo of these folders.
    pub fn of(folders: Vec<Folder>) -> Self {
        let chosen = folders.iter().enumerate().flat_map(|(fi, f)| (0..f.files.len()).map(move |i| (fi, i))).collect();
        Self { folders, chosen, ..Self::default() }
    }

    /// The photos named, and those in the folders named with everything
    /// inside them. Hidden ones come only by their own name, or `hidden`.
    pub fn at(paths: &[PathBuf], hidden: bool) -> Self {
        let mut photos = Self::default();
        for path in paths {
            if let Err(why) = photos.add(path, hidden) {
                photos.problems.push((path.clone(), why));
            }
        }
        photos
    }

    fn add(&mut self, path: &Path, hidden: bool) -> Result<(), String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        if path.is_dir() {
            let folders = library::scan(&path);
            if folders.is_empty() {
                return Err("no photos or videos here".into());
            }
            for folder in folders {
                let fi = self.folder(folder);
                for i in 0..self.folders[fi].files.len() {
                    if hidden || !self.folders[fi].files[i].meta.hidden {
                        self.choose((fi, i));
                    }
                }
            }
            return Ok(());
        }
        if !path.is_file() {
            return Err("no such file or folder".into());
        }
        MediaKind::of(&path).ok_or("not a photo or a video Picco knows")?;
        let dir = path.parent().ok_or("could not read its folder")?;
        let fi = match self.folders.iter().position(|f| f.path == dir) {
            Some(fi) => fi,
            None => self.folder(library::scan_one(dir).ok_or("could not read its folder")?),
        };
        let i = self.folders[fi].files.iter().position(|f| f.path == path).ok_or("could not read it")?;
        self.choose((fi, i));
        Ok(())
    }

    fn folder(&mut self, folder: Folder) -> usize {
        self.folders.iter().position(|f| f.path == folder.path).unwrap_or_else(|| {
            self.folders.push(folder);
            self.folders.len() - 1
        })
    }

    fn choose(&mut self, at: (usize, usize)) {
        if self.known.insert(at) {
            self.chosen.push(at);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Folder, &MediaFile)> {
        self.chosen.iter().map(|&(fi, i)| (&self.folders[fi], &self.folders[fi].files[i]))
    }

    /// Copies of the photos, for the export, a collage or a movie.
    pub fn files(&self) -> Vec<MediaFile> {
        self.iter().map(|(_, file)| file.clone()).collect()
    }

    pub fn sort_by_date(&mut self) {
        let folders = &self.folders;
        self.chosen.sort_by_cached_key(|&(fi, i)| folders[fi].files[i].sort_date());
    }

    /// Keeps the photos that `search` finds.
    pub fn retain(&mut self, search: &Search) {
        let folders = &self.folders;
        let albums = AlbumNames::of(folders);
        self.chosen.retain(|&(fi, i)| search.matches(&folders[fi], &folders[fi].files[i], &albums));
        // Colors are told by the pictures themselves, so they come last.
        if let Some(color) = search.color {
            let has = |&(fi, i): &(usize, usize)| {
                let file: &MediaFile = &folders[fi].files[i];
                thumbnail::cached(&file.path, file.kind, &file.meta, thumbnail::DEFAULT_SIZE)
                    .is_ok_and(|img| Colors::of(&img).contains(color))
            };
            self.chosen = self.chosen.par_iter().copied().filter(has).collect();
        }
    }

    /// Changes what is known of the photos, never the pictures, and writes
    /// it into their folders' `.picasa.ini`. Returns the photos that changed
    /// in the folders written, and what went wrong in the others.
    pub fn edit(&mut self, change: impl Fn(&mut PhotoMeta)) -> (Vec<PathBuf>, Vec<(PathBuf, io::Error)>) {
        let mut by_folder: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &(fi, i) in &self.chosen {
            by_folder.entry(fi).or_default().push(i);
        }
        let (mut changed, mut failed) = (Vec::new(), Vec::new());
        for (fi, mut indices) in by_folder {
            let folder = &mut self.folders[fi];
            indices.retain(|&i| {
                let meta = &mut folder.files[i].meta;
                let before = meta.clone();
                change(meta);
                *meta != before
            });
            if indices.is_empty() {
                continue;
            }
            match folder.save_metas(&indices) {
                Ok(()) => changed.extend(indices.iter().map(|&i| folder.files[i].path.clone())),
                Err(e) => failed.push((folder.ini_path.clone(), e)),
            }
        }
        (changed, failed)
    }

    /// Declares the album in the photos' folders, for [`Photos::edit`] to
    /// write along with the photos.
    pub fn declare_album(&mut self, token: &str, name: &str) {
        for (fi, folder) in self.folders.iter_mut().enumerate() {
            if self.chosen.iter().any(|at| at.0 == fi) {
                folder.declare_album(token, name);
            }
        }
    }
}

/// Text fit for one line of `.picasa.ini`: tags are separated by commas
/// there, and every value ends with its line.
pub fn plain_text(text: &str) -> Result<&str, String> {
    match text.trim() {
        text if text.chars().any(char::is_control) => Err("line breaks do not fit in here".into()),
        text => Ok(text),
    }
}

pub fn plain_tag(tag: &str) -> Result<&str, String> {
    match plain_text(tag)? {
        "" => Err("a tag needs a name".into()),
        tag if tag.contains(',') => Err(format!("{tag:?}: a tag has no commas")),
        tag => Ok(tag),
    }
}

/// What to look for. Everything given has to match.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Search {
    /// Part of the name of the file or its folder, the caption or a tag.
    pub text: Option<String>,
    /// Whole tags; letter case does not matter.
    pub tags: Vec<String>,
    pub starred: bool,
    /// Hidden photos, too.
    pub hidden: bool,
    /// An album's name; letter case does not matter.
    pub album: Option<String>,
    /// First and last day, month or year, from [`date`].
    pub since: Option<String>,
    pub until: Option<String>,
    /// Part of the name of the place.
    pub place: Option<String>,
    pub color: Option<Color>,
    /// Only videos, or only photos.
    pub videos: Option<bool>,
}

impl Search {
    /// Whether the photo fits everything but the color.
    fn matches(&self, folder: &Folder, file: &MediaFile, albums: &AlbumNames) -> bool {
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let taken = file.sort_date();
        let day = |limit: &String| taken.get(..limit.len()).unwrap_or(&taken).to_owned();
        (self.hidden || !file.meta.hidden)
            && (!self.starred || file.meta.star)
            && self.videos.is_none_or(|videos| videos == (file.kind == MediaKind::Video))
            && self.tags.iter().all(|tag| file.meta.keywords.iter().any(|k| same(k, tag)))
            && self.since.as_ref().is_none_or(|limit| day(limit) >= *limit)
            && self.until.as_ref().is_none_or(|limit| day(limit) <= *limit)
            && self.text.as_ref().is_none_or(|text| matches_text(folder, file, &text.to_lowercase()))
            && self.album.as_ref().is_none_or(|name| albums.of_photo(file).any(|a| same(a, name)))
            && self.place.as_ref().is_none_or(|part| {
                let place = file.gps.map(|(lat, lon)| library::place_key(lat, lon));
                place.is_some_and(|place| place.to_lowercase().contains(&part.to_lowercase()))
            })
    }
}

/// Whether `text`, in small letters, is in the name of the file or its
/// folder, in the caption or in a tag.
pub fn matches_text(folder: &Folder, file: &MediaFile, text: &str) -> bool {
    file.name().to_lowercase().contains(text)
        || folder.name.to_lowercase().contains(text)
        || file.meta.caption.as_ref().is_some_and(|c| c.to_lowercase().contains(text))
        || file.meta.keywords.iter().any(|k| k.to_lowercase().contains(text))
}

/// Album names by token. A folder with an album's photo need not declare the
/// album: the others do, or the album's own file knows its name.
pub struct AlbumNames(HashMap<String, String>);

impl AlbumNames {
    pub fn of(folders: &[Folder]) -> Self {
        let files = album_file::list().into_iter().filter(|a| !a.name.is_empty()).map(|a| (a.token, a.name));
        let mut names: HashMap<String, String> = files.collect();
        names.extend(library::albums(folders).into_iter().filter(|a| a.name != a.token).map(|a| (a.token, a.name)));
        Self(names)
    }

    /// The albums a photo is in; one without a name goes by its token.
    pub fn of_photo<'a>(&'a self, file: &'a MediaFile) -> impl Iterator<Item = &'a str> {
        file.meta.albums.iter().map(|token| self.0.get(token).unwrap_or(token).as_str())
    }

    /// The token of the album called `name`; letter case does not matter.
    pub fn token(&self, name: &str) -> Option<&str> {
        let same = |known: &str| known.to_lowercase() == name.to_lowercase();
        // Of several albums with one name always the same one.
        self.0.iter().filter(|(_, known)| same(known)).map(|(token, _)| token.as_str()).min()
    }
}

/// `2011`, `2011-11` or `2011-11-05` as the photos' dates are written.
pub fn date(text: &str) -> Option<String> {
    let parts: Vec<&str> = text.split('-').collect();
    let number = |i: usize, digits: usize, most: u32| {
        parts.get(i).is_none_or(|p| {
            let fits = p.len() == digits && p.bytes().all(|b| b.is_ascii_digit());
            fits && p.parse::<u32>().is_ok_and(|n| (1..=most).contains(&n))
        })
    };
    let fits = parts.len() <= 3 && number(0, 4, 9999) && number(1, 2, 12) && number(2, 2, 31);
    fits.then(|| parts.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gallery(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("picco-photos-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Trip")).unwrap();
        for (file, color) in
            [("a_20111105_101010.png", [220, 30, 30]), ("b.png", [30, 60, 220]), ("Trip/c.png", [9; 3])]
        {
            image::RgbImage::from_pixel(60, 40, image::Rgb(color)).save(dir.join(file)).unwrap();
        }
        let ini = "[a_20111105_101010.png]\r\nstar=yes\r\nkeywords=Sea,sun\r\nalbums=aa11\r\ncustom=1\r\n\
[b.png]\r\nhidden=yes\r\n[.album:aa11]\r\nname=Best\r\ntoken=aa11\r\n";
        std::fs::write(dir.join(".picasa.ini"), ini).unwrap();
        dir
    }

    fn names(photos: &Photos) -> Vec<String> {
        photos.iter().map(|(_, f)| f.name()).collect()
    }

    #[test]
    fn chooses_by_path() {
        let dir = gallery("paths");
        let a = "a_20111105_101010.png";
        let mut all = names(&Photos::at(std::slice::from_ref(&dir), false));
        all.sort();
        assert_eq!(all, [a, "c.png"], "the hidden one stays hidden");
        // By name, hidden or not, in the order asked for, each once.
        let photos = Photos::at(&[dir.join("b.png"), dir.join(a), dir.join("b.png"), dir.join("no.png")], false);
        assert_eq!(names(&photos), ["b.png", a]);
        assert_eq!(photos.problems, [(dir.join("no.png"), "no such file or folder".to_owned())]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn searches_by_what_is_known() {
        let dir = gallery("search");
        let find = |search: Search| {
            let mut photos = Photos::of(library::scan(&dir));
            photos.retain(&search);
            photos.sort_by_date();
            names(&photos)
        };
        let (none, text) = (Search::default(), |t: &str| Some(t.to_owned()));
        let a = "a_20111105_101010.png";
        assert_eq!(find(none.clone()), [a, "c.png"]);
        assert_eq!(find(Search { hidden: true, ..none.clone() }).len(), 3);
        assert_eq!(find(Search { starred: true, ..none.clone() }), [a]);
        assert_eq!(find(Search { text: text("TRIP"), ..none.clone() }), ["c.png"]);
        assert_eq!(find(Search { tags: vec!["sea".into(), "Sun".into()], ..none.clone() }), [a]);
        assert!(find(Search { tags: vec!["se".into()], ..none.clone() }).is_empty(), "a whole tag");
        std::fs::write(dir.join("Trip/.picasa.ini"), "[c.png]\r\nalbums=aa11\r\n").unwrap();
        assert_eq!(find(Search { album: text("best"), ..none.clone() }), [a, "c.png"], "declared elsewhere");
        assert_eq!(find(Search { since: date("2011-11"), until: date("2011-11-05"), ..none.clone() }), [a]);
        assert_eq!(find(Search { since: date("2012"), ..none.clone() }), ["c.png"]);
        assert!(find(Search { videos: Some(true), ..none }).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edits_only_what_is_chosen() {
        let dir = gallery("edit");
        let mut photos = Photos::at(&[dir.join("a_20111105_101010.png"), dir.join("Trip")], false);
        photos.declare_album("bb22", "New");
        let (changed, failed) = photos.edit(|meta| {
            meta.star = true;
            meta.albums.retain(|t| t != "bb22");
            meta.albums.push("bb22".into());
        });
        assert_eq!((changed.len(), failed.len()), (2, 0));
        let ini = std::fs::read_to_string(dir.join(".picasa.ini")).unwrap();
        assert!(ini.contains("custom=1") && ini.contains("albums=aa11,bb22") && ini.contains("name=New"), "{ini}");
        assert!(ini.contains("[b.png]\r\nhidden=yes\r\n\r\n") || ini.contains("[b.png]\r\nhidden=yes\r\n["), "{ini}");
        assert!(std::fs::read_to_string(dir.join("Trip/.picasa.ini")).unwrap().contains("star=yes"));
        assert!(photos.edit(|_| ()).0.is_empty(), "nothing to write");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dates_and_words_are_checked() {
        assert_eq!(date("2011-11-05").as_deref(), Some("2011:11:05"));
        for wrong in ["11", "2011-13", "2011-1", "2011-11-05-01", "2011/11", ""] {
            assert_eq!(date(wrong), None, "{wrong}");
        }
        assert_eq!(plain_tag(" sea "), Ok("sea"));
        assert!(plain_tag("a,b").is_err() && plain_tag(" ").is_err() && plain_text("a\n[b.jpg]").is_err());
    }
}
