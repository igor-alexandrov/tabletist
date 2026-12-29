//! The systemd user unit, as text: written, and read back only where it is
//! wholly one that Tabletist writes. Pure, so tested on every system.

use std::path::{Path, PathBuf};

const BEFORE: &str = "[Unit]
Description=Tabletist background service
[Service]
Type=exec
ExecStart=:\"";
/// `process`: a window the service opened is in its control group, and
/// would else be ended with it.
const AFTER: &str = "\" serve --at-login
Restart=no
KillMode=process
TimeoutStopSec=20
[Install]
WantedBy=default.target
";

/// The unit that starts `program`. `:` has systemd take a `$` as it is; a
/// `%` it reads as its own all the same. A path with a quote or a backslash
/// is none that systemd starts, however it is written: `program_for`
/// refuses those, and so is none written here.
pub(super) fn text(program: &Path) -> Option<String> {
    let path = program.to_str()?;
    let taken = |c: char| c.is_control() || matches!(c, '"' | '\'' | '\\');
    if !path.starts_with('/') || path.contains(taken) {
        return None;
    }
    let path = path.replace('%', "%%");
    Some(format!("{BEFORE}{path}{AFTER}"))
}

/// The program `unit` starts, where it is one of ours to the last byte. A
/// later form is added here, and this one stays.
pub(super) fn program(unit: &str) -> Option<PathBuf> {
    let path = unit.strip_prefix(BEFORE)?.strip_suffix(AFTER)?;
    let path = PathBuf::from(path.replace("%%", "%"));
    (text(&path)? == unit).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_is_written_as_systemd_reads_it() {
        assert_eq!(
            text(Path::new("/opt/100% $HOME/é 你/tabletist")).unwrap(),
            "[Unit]\nDescription=Tabletist background service\n[Service]\nType=exec\n\
             ExecStart=:\"/opt/100%% $HOME/é 你/tabletist\" serve --at-login\n\
             Restart=no\nKillMode=process\nTimeoutStopSec=20\n\
             [Install]\nWantedBy=default.target\n"
        );
    }

    #[test]
    fn a_unit_of_ours_names_its_program_again() {
        for path in [
            "/usr/bin/tabletist",
            "/home/ann/My apps/tabletist",
            "/opt/100%/%h/%%/tabletist",
            "/opt/$HOME/${X}/é 你/tabletist",
        ] {
            let path = Path::new(path);
            assert_eq!(program(&text(path).unwrap()).as_deref(), Some(path));
        }
    }

    #[test]
    fn an_edited_unit_is_not_ours() {
        let ours = text(Path::new("/usr/bin/tabletist")).unwrap();
        for edited in [
            String::new(),
            format!("{ours}\n"),
            format!("# mine\n{ours}"),
            ours.replace("Restart=no", "Restart=always"),
            ours.replace("ExecStart=:", "ExecStart="),
            ours.replace("serve --at-login", "serve"),
            // One `%`, which systemd would expand.
            ours.replace("/usr", "/%h"),
            // More than a path between ours.
            ours.replace("/usr/bin/tabletist", "/bin/sh\" -c \"x"),
            ours.replace("/usr/bin/tabletist", "tabletist"),
            ours.replace("/usr/bin/tabletist", "/bin/a\"\nExecStartPre=:\"/bin/b"),
        ] {
            assert_eq!(program(&edited), None, "{edited}");
        }
    }
}
