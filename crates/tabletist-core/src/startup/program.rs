//! The path an entry names: one that is there after the next update too,
//! where `service::launch` asks only for one to start now. Rules over text
//! and plain facts, so that each system's are tested on every system.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Linux,
    MacOs,
    Windows,
}

/// Why this copy cannot be started at login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unsuitable {
    /// Its path is not absolute on a disk of this computer, is not Unicode,
    /// has a control character, `.`, `..` or an empty part, is no `.exe` on Windows, or has a
    /// quote or a backslash on Linux, which systemd starts no program with,
    /// or on Windows a `%` or `$(`, which Task Scheduler reads as a
    /// variable, or a link or junction on the way.
    Path,
    /// There is no such file any more.
    Gone,
    /// Its folder is of one version, and goes with the next.
    Versioned,
    /// It is a build in a source tree.
    Build,
    /// It is on a mounted disk.
    Mounted,
    /// It is where files do not stay: a temporary folder, or an AppImage's
    /// mount.
    Temporary,
    /// Somebody else may write it.
    Writable,
    /// It is not the desktop's program, by its name: the standalone command
    /// line has no service.
    NotDesktop,
}

/// What a file is, its links followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct File {
    pub regular: bool,
    /// Whether anyone but the user and the system may write it.
    pub others_write: bool,
}

/// The path to write for the program at `exe`. `image`: the AppImage it runs
/// from, where it does. `same` says whether a path leads to `exe`, and
/// `file` what is at one.
pub fn program_for(
    system: System,
    exe: &Path,
    image: Option<&Path>,
    same: impl Fn(&Path) -> bool,
    file: impl Fn(&Path) -> Option<File>,
) -> Result<PathBuf, Unsuitable> {
    let text = image.unwrap_or(exe).to_str().ok_or(Unsuitable::Path)?;
    let read_as_more = match system {
        System::Linux => text.contains(['"', '\'', '\\']),
        System::MacOs => false,
        System::Windows => text.contains('%') || text.contains("$("),
    };
    if text.chars().any(char::is_control) || read_as_more || !absolute(system, text) {
        return Err(Unsuitable::Path);
    }
    let chosen = PathBuf::from(lasting(system, text, same)?);
    match file(&chosen) {
        Some(File {
            others_write: true, ..
        }) => Err(Unsuitable::Writable),
        Some(File { regular: true, .. }) => Ok(chosen),
        // Linux names a program replaced since `… (deleted)`, which is no
        // file either.
        Some(_) | None => Err(Unsuitable::Gone),
    }
}

fn absolute(system: System, text: &str) -> bool {
    match system {
        System::Linux | System::MacOs => text.starts_with('/'),
        // A share may not be there at login. Windows reads `/` as `\` too.
        System::Windows => {
            !text.contains('/')
                && matches!(
                    text.as_bytes(),
                    [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()
                )
        }
    }
}

/// Where files do not stay, by the folders' names from the root, or from
/// the drive.
const TEMPORARY: [&[&str]; 6] = [
    &["tmp"],
    &["var", "tmp"],
    &["var", "folders"],
    &["dev", "shm"],
    &["run"],
    &["temp"],
];

/// `text`, or the path beside it that outlives an update.
fn lasting(system: System, text: &str, same: impl Fn(&Path) -> bool) -> Result<String, Unsuitable> {
    let separator = match system {
        System::Linux | System::MacOs => '/',
        System::Windows => '\\',
    };
    // From the root, or from the drive. As the system would name it, so that
    // the folders are the ones they look like.
    let from = text.strip_prefix('/').unwrap_or(text);
    let parts: Vec<&str> = from.split(separator).collect();
    if parts.iter().any(|part| matches!(*part, "" | "." | "..")) {
        return Err(Unsuitable::Path);
    }
    // Case does not tell folders apart on macOS and Windows.
    let starts = |parts: &[&str], with: &[&str]| {
        parts.len() > with.len()
            && parts
                .iter()
                .zip(with)
                .all(|(part, name)| part.eq_ignore_ascii_case(name))
    };
    let anywhere = |names: &[&str]| (0..parts.len()).any(|at| starts(&parts[at..], names));
    let from_root = match (system, parts.as_slice()) {
        // `/tmp` and `/var` are links into it.
        (System::MacOs, ["private", rest @ ..]) | (System::Windows, [_, rest @ ..]) => rest,
        (_, all) => all,
    };
    let temporary = TEMPORARY.iter().any(|folder| starts(from_root, folder))
        || match system {
            // An AppImage that is not known by its own path.
            System::Linux => parts.iter().any(|part| part.starts_with(".mount_")),
            System::MacOs => anywhere(&["AppTranslocation"]),
            System::Windows => {
                starts(from_root, &["Windows", "Temp"])
                    || starts(from_root, &["Windows", "SystemTemp"])
                    || anywhere(&["AppData", "Local", "Temp"])
            }
        };
    if temporary {
        return Err(Unsuitable::Temporary);
    }
    let is = |at: usize, name: &str| parts.get(at).is_some_and(|part| *part == name);
    let built = |at: usize| is(at, "debug") || is(at, "release");
    // `target/release`, or `target/<triple>/release`.
    if (0..parts.len()).any(|at| is(at, "target") && (built(at + 1) || built(at + 2))) {
        return Err(Unsuitable::Build);
    }
    if system == System::Windows {
        let (name, ending) = text.rsplit_once('.').ok_or(Unsuitable::Path)?;
        let program = match ending.to_ascii_lowercase().as_str() {
            "exe" => text.to_owned(),
            // The console program: the service is the one with no console.
            "com" => format!("{name}.exe"),
            _ => return Err(Unsuitable::Path),
        };
        return match name.rsplit('\\').next() {
            Some(name) if name.eq_ignore_ascii_case("tabletist") => Ok(program),
            _ => Err(Unsuitable::NotDesktop),
        };
    }
    if system == System::MacOs && starts(&parts, &["Volumes"]) {
        return Err(Unsuitable::Mounted);
    }
    if starts(&parts, &["nix", "store"]) {
        return Err(Unsuitable::Versioned);
    }
    // Homebrew's `<prefix>/Cellar/<formula>/<version>/…`, which it links as
    // `<prefix>/opt/<formula>/…` in every version.
    let Some(cellar) = parts
        .iter()
        .position(|part| part.eq_ignore_ascii_case("Cellar"))
    else {
        return Ok(text.to_owned());
    };
    let (Some(formula), Some(rest)) = (parts.get(cellar + 1), parts.get(cellar + 3..)) else {
        return Err(Unsuitable::Versioned);
    };
    let linked = [&[""], &parts[..cellar], &["opt", formula], rest]
        .concat()
        .join("/");
    match same(Path::new(&linked)) {
        true => Ok(linked),
        false => Err(Unsuitable::Versioned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINE: Option<File> = Some(File {
        regular: true,
        others_write: false,
    });

    fn chosen(system: System, exe: &str) -> Result<String, Unsuitable> {
        program_for(system, Path::new(exe), None, |_| true, |_| FINE)
            .map(|path| path.to_str().unwrap().to_owned())
    }

    #[test]
    fn a_program_in_its_place_is_named_as_it_is() {
        for (system, exe) in [
            (System::Linux, "/usr/bin/tabletist"),
            (System::Linux, "/home/ann/My $apps/100%/tabletist"),
            // Only a folder's name: no build.
            (System::Linux, "/home/ann/target/tabletist"),
            (
                System::MacOs,
                "/Applications/Tabletist.app/Contents/MacOS/tabletist",
            ),
            (System::Windows, r"C:\Users\Ann\Programs\tabletist.exe"),
        ] {
            assert_eq!(chosen(system, exe).as_deref(), Ok(exe));
        }
    }

    #[test]
    fn windows_starts_the_program_with_no_console() {
        for console in [r"C:\Apps\tabletist.com", r"C:\Apps\tabletist.COM"] {
            let program = chosen(System::Windows, console);
            assert_eq!(program.as_deref(), Ok(r"C:\Apps\tabletist.exe"));
        }
        for other in [
            r"C:\",
            r"C:\é.x",
            r"C:\Apps\tabletist",
            r"C:\Apps\tabletist.bat",
            r"C:\Apps\tabletist.exe.lnk",
            r"C:\Apps.exe\tabletist",
        ] {
            assert_eq!(
                chosen(System::Windows, other),
                Err(Unsuitable::Path),
                "{other}"
            );
        }
    }

    #[test]
    fn on_windows_only_the_desktops_program_is_named_and_as_it_is_written() {
        for (path, why) in [
            (r"C:\Apps\tabletist-cli.exe", Unsuitable::NotDesktop),
            (r"C:\Apps\tabletist-console.exe", Unsuitable::NotDesktop),
            (r"C:\Apps\other.com", Unsuitable::NotDesktop),
            (r"C:\%TEMP%\tabletist.exe", Unsuitable::Path),
            (r"C:\$(Arg0)\tabletist.exe", Unsuitable::Path),
        ] {
            assert_eq!(chosen(System::Windows, path), Err(why), "{path}");
        }
    }

    #[test]
    fn a_formula_is_named_by_the_link_that_every_version_has() {
        let exe = Path::new("/opt/homebrew/Cellar/tabletist/2026.12.1/bin/tabletist");
        let link = Path::new("/opt/homebrew/opt/tabletist/bin/tabletist");
        let named = |leads: bool| {
            let same = |path: &Path| path == link && leads;
            program_for(System::MacOs, exe, None, same, |_| FINE)
        };
        assert_eq!(named(true).as_deref(), Ok(link));
        // It leads to another version, or is not there.
        assert_eq!(named(false), Err(Unsuitable::Versioned));
        let cut = chosen(System::Linux, "/home/linuxbrew/Cellar/tabletist");
        assert_eq!(cut, Err(Unsuitable::Versioned));
    }

    #[test]
    fn an_appimage_is_named_and_not_the_program_in_its_mount() {
        let image = Path::new("/home/ann/Apps/tabletist.AppImage");
        let exe = Path::new("/tmp/.mount_tabletXYZ/usr/bin/tabletist");
        let named = program_for(System::Linux, exe, Some(image), |_| false, |_| FINE);
        assert_eq!(named.as_deref(), Ok(image));
    }

    #[test]
    fn a_copy_that_does_not_last_is_refused() {
        use System::{Linux, MacOs, Windows};
        for (system, exe, why) in [
            (
                Linux,
                "/nix/store/abc-tabletist/bin/tabletist",
                Unsuitable::Versioned,
            ),
            (
                Linux,
                "/src/tabletist/target/debug/tabletist",
                Unsuitable::Build,
            ),
            (
                Windows,
                r"C:\src\target\aarch64-pc-windows-msvc\release\tabletist.exe",
                Unsuitable::Build,
            ),
            (
                MacOs,
                "/Volumes/Tabletist/Tabletist.app/Contents/MacOS/tabletist",
                Unsuitable::Mounted,
            ),
            (
                MacOs,
                "/private/var/folders/x/T/AppTranslocation/1/d/Tabletist.app/Contents/MacOS/tabletist",
                Unsuitable::Temporary,
            ),
            (Linux, "tabletist", Unsuitable::Path),
            (Linux, "/home/ann/a\nb/tabletist", Unsuitable::Path),
            (Windows, r"\\server\apps\tabletist.exe", Unsuitable::Path),
            (Windows, r"C:tabletist.exe", Unsuitable::Path),
            (Windows, r"C:\Apps/tabletist.exe", Unsuitable::Path),
            (Linux, "/usr/../tmp/tabletist", Unsuitable::Path),
            (Linux, "//usr/bin/tabletist", Unsuitable::Path),
            (Linux, "/usr/bin//tabletist", Unsuitable::Path),
            (Linux, "/usr/bin/tabletist/", Unsuitable::Path),
            (Linux, "/home/ann/it's/tabletist", Unsuitable::Path),
            (Linux, r#"/home/ann/a"b/tabletist"#, Unsuitable::Path),
            (Linux, r"/home/ann/a\b/tabletist", Unsuitable::Path),
        ] {
            assert_eq!(chosen(system, exe), Err(why), "{exe}");
        }
    }

    #[test]
    fn a_copy_in_a_temporary_place_is_refused() {
        use System::{Linux, MacOs, Windows};
        for (system, exe) in [
            (Linux, "/tmp/tabletist"),
            (Linux, "/var/tmp/x/tabletist"),
            (Linux, "/dev/shm/tabletist"),
            (Linux, "/run/user/1000/tabletist"),
            // An AppImage's mount, wherever `TMPDIR` puts it.
            (Linux, "/home/ann/t/.mount_tabletXYZ/usr/bin/tabletist"),
            (MacOs, "/tmp/tabletist"),
            (MacOs, "/private/tmp/tabletist"),
            (MacOs, "/private/var/tmp/tabletist"),
            (MacOs, "/var/folders/x/T/tabletist"),
            (Windows, r"C:\Temp\tabletist.exe"),
            (Windows, r"C:\Windows\Temp\tabletist.exe"),
            (Windows, r"c:\windows\systemtemp\tabletist.exe"),
            (Windows, r"C:\Users\Ann\AppData\Local\TEMP\x\tabletist.com"),
        ] {
            assert_eq!(chosen(system, exe), Err(Unsuitable::Temporary), "{exe}");
        }
        // An AppImage that itself is in one.
        let named = |image: &str, there| {
            let exe = Path::new("/tmp/.mount_tabletXYZ/usr/bin/tabletist");
            let image = Some(Path::new(image));
            program_for(System::Linux, exe, image, |_| false, |_| there)
        };
        let temporary = named("/tmp/tabletist.AppImage", FINE);
        assert_eq!(temporary, Err(Unsuitable::Temporary));
        // `$APPIMAGE` names one that is not there: not its mount instead.
        let gone = named("/home/ann/tabletist.AppImage", None);
        assert_eq!(gone, Err(Unsuitable::Gone));
        // Such a name further down is a folder like any other.
        for fine in ["/home/ann/tmp/tabletist", "/opt/run/tabletist"] {
            assert_eq!(chosen(Linux, fine).as_deref(), Ok(fine));
        }
        let fine = r"C:\Users\Ann\AppData\Local\Programs\Tabletist\tabletist.exe";
        assert_eq!(chosen(Windows, fine).as_deref(), Ok(fine));
    }

    #[test]
    fn the_file_is_there_and_nobody_elses_to_write() {
        let exe = Path::new("/usr/bin/tabletist");
        let of = |file| program_for(System::Linux, exe, None, |_| true, |_| file);
        let file = |regular, others_write| {
            Some(File {
                regular,
                others_write,
            })
        };
        assert_eq!(of(None), Err(Unsuitable::Gone));
        assert_eq!(of(file(false, false)), Err(Unsuitable::Gone));
        assert_eq!(of(file(true, true)), Err(Unsuitable::Writable));
        assert_eq!(of(file(true, false)).as_deref(), Ok(exe));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_unicode_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let exe = Path::new(std::ffi::OsStr::from_bytes(b"/opt/\xff/tabletist"));
        let named = program_for(System::Linux, exe, None, |_| true, |_| FINE);
        assert_eq!(named, Err(Unsuitable::Path));
    }
}
