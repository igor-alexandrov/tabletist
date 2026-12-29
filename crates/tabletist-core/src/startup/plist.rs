//! The LaunchAgent, as text: written, and read back only where it is wholly
//! one that Tabletist writes. Pure, so tested on every system.

use std::path::{Path, PathBuf};

const BEFORE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>dev.tabletist.Tabletist.service</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>dev.tabletist.Tabletist</string>
	<key>ProgramArguments</key>
	<array>
		<string>"#;
/// `AbandonProcessGroup`: a window the service opened is in its group, and
/// would else be ended with it.
const AFTER: &str = r#"</string>
		<string>serve</string>
		<string>--at-login</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
	<key>AbandonProcessGroup</key>
	<true/>
	<key>ExitTimeOut</key>
	<integer>20</integer>
</dict>
</plist>
"#;

/// The agent that starts `program`. launchd runs it with no shell, and
/// expands nothing in it. `None` for a path that XML cannot hold.
pub(super) fn text(program: &Path) -> Option<String> {
    let path = program.to_str()?;
    let not_xml = |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}');
    if !path.starts_with('/') || path.contains(not_xml) {
        return None;
    }
    let path = path.replace('&', "&amp;");
    let path = path.replace('<', "&lt;").replace('>', "&gt;");
    Some(format!("{BEFORE}{path}{AFTER}"))
}

/// The program `agent` starts, where it is one of ours to the last byte. A
/// later form is added here, and this one stays.
pub(super) fn program(agent: &str) -> Option<PathBuf> {
    let path = agent.strip_prefix(BEFORE)?.strip_suffix(AFTER)?;
    let path = path.replace("&lt;", "<").replace("&gt;", ">");
    let path = PathBuf::from(path.replace("&amp;", "&"));
    (text(&path)? == agent).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_of_ours_names_its_program_again() {
        for path in [
            "/Applications/Tabletist.app/Contents/MacOS/tabletist",
            "/Users/ann/My apps/it's \"é 你\"/tabletist",
            "/opt/$HOME/%h/*/a\\b/tabletist",
            "/opt/R&D <1>/&amp;/&lt;/&#38;/tabletist",
        ] {
            let path = Path::new(path);
            let written = text(path).unwrap();
            assert_eq!(program(&written).as_deref(), Some(path));
        }
        let odd = text(Path::new("/a&b<c>/&amp;")).unwrap();
        assert!(odd.contains("\t\t<string>/a&amp;b&lt;c&gt;/&amp;amp;</string>\n"));
        for none in ["tabletist", "", "/a\nb", "/a\u{ffff}b"] {
            assert_eq!(text(Path::new(none)), None, "{none:?}");
        }
    }

    #[test]
    fn an_edited_agent_is_not_ours() {
        let ours = text(Path::new("/usr/local/bin/tabletist")).unwrap();
        let keep = "<key>KeepAlive</key>\n\t<true/>\n</dict>";
        for edited in [
            String::new(),
            format!("{ours}\n"),
            ours.replace("</dict>", keep),
            ours.replace("Aqua", "Background"),
            ours.replace("<string>--at-login</string>", ""),
            ours.replace("/usr", "usr"),
            ours.replace("/usr", "&#47;usr"),
            ours.replace("/usr/local", "/a&b"),
            // More than a path between ours.
            ours.replace("/tabletist<", "/sh</string>\n\t\t<string>-c<"),
        ] {
            assert_ne!(edited, ours);
            assert_eq!(program(&edited), None, "{edited}");
        }
    }
}
