//! New versions: asks GitHub for the number of the newest release, downloads
//! its archive for this system and puts the new Picco in the place of the
//! running one.
//!
//! The network part is `curl`, which Windows, macOS and nearly every Linux
//! have, so Picco itself links no network code. GitHub gets a plain request
//! with nothing about the user or the photos in it.

use crate::video::{hidden, locate};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const RELEASES: &str = "https://github.com/miamibc/picco/releases";
const SUMS: &str = "SHA256SUMS.txt";
/// What a replaced program on Windows is called until the next start: the
/// file of a running program can be renamed there, but not removed.
const OLD: &str = "picco.old.exe";

/// A release number, such as 0.9.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    /// Reads "0.9.0" or "v0.9.0", and nothing longer.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.').map(|p| {
            let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| p.parse().ok()).flatten()
        });
        let version = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(version))
    }

    /// The release this Picco was built from or after.
    pub fn running() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("Cargo versions have three numbers")
    }

    /// The page with the release's notes and downloads.
    pub fn page(self) -> String {
        format!("{RELEASES}/tag/v{self}")
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// The newest release on GitHub.
pub fn newest() -> io::Result<Version> {
    // The address "latest" leads to ends with the release's tag.
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let words = ["--head", "--max-time", "20", "--output", nowhere, "--write-out", "%{url_effective}"];
    let page = curl(words.map(OsStr::new), &format!("{RELEASES}/latest"))?;
    page.rsplit('/').next().and_then(Version::parse).ok_or_else(|| io::Error::other("GitHub names no release"))
}

/// Downloads `version` and puts it in the place of the running Picco, which
/// stays as it is if anything goes wrong. Returns the program to start next.
pub fn install(version: Version) -> io::Result<PathBuf> {
    let asset = asset().ok_or_else(|| io::Error::other("there is no ready-made Picco for this system"))?;
    let program = std::env::current_exe()?.canonicalize()?;
    let place = bundle(&program).unwrap_or(&program);
    // Beside the program, so that the last step is only a rename. This also
    // finds out whether Picco may write there at all.
    let temp = Temp::beside(place)?;
    let archive = temp.0.join(asset);
    download(version, asset, &archive)?;
    download(version, SUMS, &temp.0.join(SUMS))?;
    check_sum(&archive, &std::fs::read_to_string(temp.0.join(SUMS))?)?;
    let new = unpack(&archive, &temp.0, place)?;
    let inside = program.strip_prefix(place).ok().filter(|p| *p != Path::new(""));
    let starts = |place: &Path| inside.map_or(place.to_owned(), |inside| place.join(inside));
    try_out(&starts(&new))?;
    replace(place, &new, &temp.0)?;
    Ok(starts(place))
}

/// Removes what the last update on Windows had to leave.
pub fn clean_up() {
    if cfg!(windows)
        && let Ok(program) = std::env::current_exe()
    {
        let _ = std::fs::remove_file(program.with_file_name(OLD));
    }
}

/// The archive for this system, as release.yml names it.
fn asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("picco-linux-x86_64.tar.gz"),
        ("linux", "aarch64") => Some("picco-linux-arm64.tar.gz"),
        ("linux", "arm") => Some("picco-linux-armv7.tar.gz"),
        ("windows", "x86_64") => Some("picco-windows-x86_64.zip"),
        ("macos", _) => Some("picco-macos.zip"),
        _ => None,
    }
}

/// The macOS app a program is in: Picco.app/Contents/MacOS/picco.
fn bundle(program: &Path) -> Option<&Path> {
    program.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app"))
}

/// A folder of its own beside `place`, gone when the work is done.
struct Temp(PathBuf);

impl Temp {
    fn beside(place: &Path) -> io::Result<Self> {
        let dir = place.with_file_name(format!(".picco-update-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A program of the system. On Windows the system's own: `tar` from Git,
/// which may come first on `PATH`, cannot read zip.
fn system(tool: &str) -> io::Result<PathBuf> {
    let own = std::env::var_os("SystemRoot").map(|root| Path::new(&root).join("System32").join(format!("{tool}.exe")));
    own.filter(|p| cfg!(windows) && p.is_file())
        .or_else(|| locate(tool))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{tool} is not installed")))
}

fn run<'a>(tool: &str, args: impl IntoIterator<Item = &'a OsStr>) -> io::Result<String> {
    let out = hidden(system(tool)?).args(args).stdin(Stdio::null()).output()?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    }
    let errors = String::from_utf8_lossy(&out.stderr);
    let why = errors.lines().rev().find(|l| !l.trim().is_empty()).map(str::trim);
    Err(io::Error::other(why.map_or_else(|| format!("{tool}: {}", out.status), str::to_owned)))
}

fn curl<'a>(more: impl IntoIterator<Item = &'a OsStr>, url: &'a str) -> io::Result<String> {
    let usual = ["--proto", "=https", "--fail", "--silent", "--show-error", "--location", "--connect-timeout", "10"];
    run("curl", usual.map(OsStr::new).into_iter().chain(more).chain([OsStr::new(url)]))
}

fn download(version: Version, name: &str, to: &Path) -> io::Result<()> {
    let words = ["--max-time", "900", "--output"].map(OsStr::new);
    curl(words.into_iter().chain([to.as_os_str()]), &format!("{RELEASES}/download/v{version}/{name}")).map(|_| ())
}

/// Compares the archive with its line in the release's list of checksums.
fn check_sum(archive: &Path, sums: &str) -> io::Result<()> {
    let name = archive.file_name().unwrap_or_default().to_string_lossy();
    let expected = sums.lines().filter_map(|l| l.split_once(char::is_whitespace));
    let expected = expected.filter(|(_, file)| file.trim_start().trim_start_matches('*') == name).map(|(sum, _)| sum);
    let sum: String = Sha256::digest(std::fs::read(archive)?).iter().map(|b| format!("{b:02x}")).collect();
    match expected.into_iter().next() {
        Some(expected) if expected.eq_ignore_ascii_case(&sum) => Ok(()),
        Some(_) => Err(io::Error::other("the download is damaged: its checksum is wrong")),
        None => Err(io::Error::other(format!("the release has no checksum for {name}"))),
    }
}

/// Unpacks the archive and returns what takes the place of `place`: the
/// program, or the whole app on macOS.
fn unpack(archive: &Path, dir: &Path, place: &Path) -> io::Result<PathBuf> {
    if cfg!(target_os = "macos") {
        run("ditto", [OsStr::new("-x"), OsStr::new("-k"), archive.as_os_str(), dir.as_os_str()])?;
    } else {
        run("tar", [OsStr::new("-xf"), archive.as_os_str(), OsStr::new("-C"), dir.as_os_str()])?;
    }
    // Everything in the archive is in a folder called as the archive is.
    let name = archive.file_name().unwrap_or_default().to_string_lossy();
    let folder = dir.join(name.trim_end_matches(".zip").trim_end_matches(".tar.gz"));
    let app = folder.join("Picco.app");
    let new = match (cfg!(target_os = "macos"), place.extension().is_some_and(|e| e == "app")) {
        (true, true) => app,
        (true, false) => app.join("Contents/MacOS/picco"),
        _ => folder.join(format!("picco{}", std::env::consts::EXE_SUFFIX)),
    };
    if new.exists() { Ok(new) } else { Err(io::Error::other("the archive has no Picco in it")) }
}

/// Whether the new program starts here at all: `picco --version` opens no
/// window.
fn try_out(program: &Path) -> io::Result<()> {
    let mut child =
        hidden(program).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if let Some(status) = child.try_wait()? {
            let failed = || io::Error::other(format!("the new version does not start here ({status})"));
            return if status.success() { Ok(()) } else { Err(failed()) };
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(io::Error::other("the new version does not start here"))
}

/// Puts `new` where `place` is. A file changes at one stroke; where that is
/// not possible, the old one steps aside and comes back if the new one
/// cannot take its place.
fn replace(place: &Path, new: &Path, temp: &Path) -> io::Result<()> {
    if place.is_file() && !cfg!(windows) {
        return std::fs::rename(new, place);
    }
    let old = if cfg!(windows) { place.with_file_name(OLD) } else { temp.join("old") };
    if old.is_file() {
        std::fs::remove_file(&old)?;
    }
    std::fs::rename(place, &old)?;
    std::fs::rename(new, place).inspect_err(|_| {
        let _ = std::fs::rename(&old, place);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("v0.10.0") > v("0.9.12") && v("1.0.0") > v("0.10.0"));
        assert_eq!(v("v0.9.0").to_string(), "0.9.0");
        assert!(v("0.9.0").page().ends_with("/releases/tag/v0.9.0"));
        for text in ["latest", "1.0", "1.0.0.1", "1.0.x", "1..0", "+1.0.0", ""] {
            assert!(Version::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn finds_the_app_a_program_is_in() {
        let app = Path::new("/Applications/Picco.app");
        assert_eq!(bundle(&app.join("Contents/MacOS/picco")), Some(app));
        assert_eq!(bundle(Path::new("/home/me/.cargo/bin/picco")), None);
    }

    /// The archive of a release, unpacked over an older program.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_good_archive_replaces_the_program() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("picco-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let made = dir.join("picco-test");
        std::fs::create_dir_all(&made).unwrap();
        let script = |code: i32| format!("#!/bin/sh\n[ \"$1\" = --version ] && exit {code}\n");
        std::fs::write(made.join("picco"), script(0)).unwrap();
        std::fs::set_permissions(made.join("picco"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let archive = dir.join("picco-test.tar.gz");
        let words = ["-czf".as_ref(), archive.as_os_str(), "-C".as_ref(), dir.as_os_str(), "picco-test".as_ref()];
        run("tar", words).unwrap();
        let program = dir.join("bin");
        std::fs::write(&program, "old").unwrap();

        let sum: String = Sha256::digest(std::fs::read(&archive).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        check_sum(&archive, &format!("00  other.zip\n{sum}  picco-test.tar.gz\n")).unwrap();
        let wrong = check_sum(&archive, &format!("{}  picco-test.tar.gz\n", "0".repeat(64))).unwrap_err();
        assert!(wrong.to_string().contains("damaged"), "{wrong}");
        assert!(check_sum(&archive, "").is_err());

        let temp = Temp::beside(&program).unwrap();
        let new = unpack(&archive, &temp.0, &program).unwrap();
        try_out(&new).unwrap();
        replace(&program, &new, &temp.0).unwrap();
        let hidden = temp.0.clone();
        drop(temp);
        assert_eq!(std::fs::read_to_string(&program).unwrap(), script(0));
        assert!(!hidden.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Asks GitHub: `cargo test -p picco-core newest -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn the_newest_release_downloads() {
        let version = newest().unwrap();
        assert!(version >= Version::parse("0.8.0").unwrap());
        let dir = std::env::temp_dir().join(format!("picco-release-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let asset = asset().unwrap();
        download(version, asset, &dir.join(asset)).unwrap();
        download(version, SUMS, &dir.join(SUMS)).unwrap();
        check_sum(&dir.join(asset), &std::fs::read_to_string(dir.join(SUMS)).unwrap()).unwrap();
        assert!(unpack(&dir.join(asset), &dir, Path::new("picco")).unwrap().is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
