//! The scheduled task, as text: written, and read back by its meaning, since
//! Windows gives it back in a form of its own. Pure, so tested on every
//! system.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const NAMESPACE: &str = "http://schemas.microsoft.com/windows/2004/02/mit/task";

/// The longest task that can be ours.
const LONGEST: usize = 64 * 1024;

/// What of a task of ours is not the same in every one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Task {
    pub program: PathBuf,
    pub on: bool,
}

/// The task that starts `program` when `user`, a SID, logs on, turned off.
/// `None` for a path that the scheduler would not take as it is written.
pub(super) fn text(program: &Path, user: &str) -> Option<String> {
    let path = program.to_str()?;
    // It puts the values of variables in place of `%NAME%` and `$(NAME)`,
    // and has no way to write the signs themselves.
    let read_as_more = path.contains(['"', '%']) || path.contains("$(");
    if path.is_empty() || read_as_more || path.contains(char::is_control) {
        return None;
    }
    let path = path.replace('&', "&amp;");
    let path = path.replace('<', "&lt;").replace('>', "&gt;");
    Some(format!(
        r#"<Task version="1.2" xmlns="{NAMESPACE}">
  <RegistrationInfo>
    <Description>Starts Tabletist's background service when you log on. Turn it off in Tabletist.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <Enabled>false</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{path}"</Command>
      <Arguments>serve --at-login</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    ))
}

/// What each part of a task of ours says, and what the scheduler takes where
/// the part is left out, as it may be when Windows writes the task.
const SAYS: [(&str, &str, &str); 23] = [
    ("Triggers/LogonTrigger/Enabled", "true", "true"),
    ("Principals/Principal/@id", "Author", ""),
    (
        "Principals/Principal/LogonType",
        "InteractiveToken",
        "InteractiveToken",
    ),
    (
        "Principals/Principal/RunLevel",
        "LeastPrivilege",
        "LeastPrivilege",
    ),
    ("Actions/@Context", "Author", ""),
    ("Actions/Exec/Arguments", "serve --at-login", ""),
    ("Settings/MultipleInstancesPolicy", "IgnoreNew", "IgnoreNew"),
    ("Settings/DisallowStartIfOnBatteries", "false", "true"),
    ("Settings/StopIfGoingOnBatteries", "false", "true"),
    ("Settings/IdleSettings/StopOnIdleEnd", "false", "true"),
    ("Settings/IdleSettings/RestartOnIdle", "false", "false"),
    ("Settings/ExecutionTimeLimit", "PT0S", "PT72H"),
    ("Settings/Priority", "5", "7"),
    ("Settings/AllowHardTerminate", "true", "true"),
    ("Settings/AllowStartOnDemand", "true", "true"),
    ("Settings/StartWhenAvailable", "false", "false"),
    ("Settings/RunOnlyIfNetworkAvailable", "false", "false"),
    ("Settings/RunOnlyIfIdle", "false", "false"),
    ("Settings/WakeToRun", "false", "false"),
    ("Settings/Hidden", "false", "false"),
    ("Settings/DisallowStartOnRemoteAppSession", "false", "false"),
    ("Settings/Volatile", "false", "false"),
    ("@xmlns", NAMESPACE, ""),
];

/// What Windows or a person may add, and which changes nothing of what the
/// task does. The two of `IdleSettings` count only with `RunOnlyIfIdle`.
const LET_BY: [&str; 11] = [
    "@version",
    "RegistrationInfo/URI",
    "RegistrationInfo/Author",
    "RegistrationInfo/Date",
    "RegistrationInfo/Description",
    "RegistrationInfo/Source",
    "RegistrationInfo/Version",
    "RegistrationInfo/Documentation",
    "Settings/UseUnifiedSchedulingEngine",
    "Settings/IdleSettings/Duration",
    "Settings/IdleSettings/WaitTimeout",
];

/// The task in `xml`, where it does what one of ours for `user` does and
/// nothing more. A part that is not known here, or is there twice, makes it
/// somebody else's.
pub(super) fn read(xml: &str, user: &str) -> Option<Task> {
    if xml.len() > LONGEST {
        return None;
    }
    let document = roxmltree::Document::parse(xml).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "Task" {
        return None;
    }
    let mut parts = BTreeMap::new();
    collect(root, "", &mut parts)?;
    let mut take = |name: &str| parts.remove(name).flatten();
    for name in LET_BY {
        take(name);
    }
    for (name, ours, without) in SAYS {
        let said = take(name);
        if said.as_deref().map_or(without, str::trim) != ours {
            return None;
        }
    }
    for name in [
        "Triggers/LogonTrigger/UserId",
        "Principals/Principal/UserId",
    ] {
        if take(name)?.trim() != user {
            return None;
        }
    }
    let on = match take("Settings/Enabled").as_deref().map(str::trim) {
        None | Some("true") => true,
        Some("false") => false,
        Some(_) => return None,
    };
    let command = take("Actions/Exec/Command")?;
    let program = PathBuf::from(command.strip_prefix('"')?.strip_suffix('"')?);
    text(&program, user)?;
    // What is left holds other parts, and says nothing itself.
    parts
        .into_iter()
        .all(|(name, said)| said.is_none() && HOLDS.contains(&&*name))
        .then_some(Task { program, on })
}

/// The parts that hold others.
const HOLDS: [&str; 10] = [
    "",
    "RegistrationInfo",
    "Triggers",
    "Triggers/LogonTrigger",
    "Principals",
    "Principals/Principal",
    "Settings",
    "Settings/IdleSettings",
    "Actions",
    "Actions/Exec",
];

/// Every element and attribute below `node`, by its path, with its text
/// where it holds no element. `None` where a path is there twice, or an
/// element is of another namespace or holds text beside elements.
fn collect(
    node: roxmltree::Node<'_, '_>,
    at: &str,
    parts: &mut BTreeMap<String, Option<String>>,
) -> Option<()> {
    let under = |name: &str| match at {
        "" => name.to_owned(),
        at => format!("{at}/{name}"),
    };
    if at.is_empty() {
        let namespace = node.tag_name().namespace()?.to_owned();
        parts.insert("@xmlns".to_owned(), Some(namespace));
    }
    if node.tag_name().namespace() != Some(NAMESPACE) {
        return None;
    }
    for attribute in node.attributes() {
        if attribute.namespace().is_some() {
            return None;
        }
        let name = under(&format!("@{}", attribute.name()));
        parts.insert(name, Some(attribute.value().to_owned()));
    }
    let holds = node.children().any(|child| child.is_element());
    let mut said = String::new();
    for child in node.children() {
        if child.is_text() {
            said.push_str(child.text().unwrap_or_default());
        } else if child.is_element() {
            let name = under(child.tag_name().name());
            collect(child, &name, parts)?;
        }
    }
    if holds && !said.trim().is_empty() {
        return None;
    }
    let empty = said.trim().is_empty();
    let said = (!empty).then_some(said);
    parts.insert(at.to_owned(), said).is_none().then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANN: &str = "S-1-5-21-1-2-3-1001";
    const PROGRAM: &str = r"C:\Users\Ann\R&D <é>\it's (1)\tabletist.exe";

    fn ours() -> String {
        text(Path::new(PROGRAM), ANN).unwrap()
    }

    fn off() -> Option<Task> {
        Some(Task {
            program: PathBuf::from(PROGRAM),
            on: false,
        })
    }

    #[test]
    fn a_task_of_ours_names_its_program_again_and_is_off() {
        assert_eq!(read(&ours(), ANN), off());
        assert!(ours().contains(r#"<Command>"C:\Users\Ann\R&amp;D &lt;"#));
        let on = ours().replace("<Enabled>false", "<Enabled>true");
        assert!(read(&on, ANN).unwrap().on);
        assert_eq!(read(&ours(), "S-1-5-21-1-2-3-1002"), None);
    }

    #[test]
    fn a_path_that_the_scheduler_would_read_as_more_is_not_written() {
        for path in [
            r"C:\%TEMP%\tabletist.exe",
            r"C:\100%\tabletist.exe",
            r"C:\$(Arg0)\tabletist.exe",
            "C:\\a\"b\\tabletist.exe",
            "C:\\a\nb\\tabletist.exe",
            "",
        ] {
            assert_eq!(text(Path::new(path), ANN), None, "{path:?}");
        }
    }

    /// As Windows writes a task: a declaration, a place for it, its own
    /// order and spaces, and parts left out that say what they would anyway.
    #[test]
    fn a_task_is_known_by_what_it_means() {
        let theirs = format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<t:Task xmlns:t="{NAMESPACE}" version="1.3">
  <t:Actions Context="Author"><t:Exec><t:Command>"C:\Users\Ann\R&#38;D &lt;é>\it's (1)\tabletist.exe"</t:Command>
    <t:Arguments>serve --at-login</t:Arguments></t:Exec></t:Actions>
  <!-- a remark -->
  <t:Settings>
    <t:Priority> 5 </t:Priority><t:ExecutionTimeLimit>PT0S</t:ExecutionTimeLimit>
    <t:Enabled>false</t:Enabled>
    <t:IdleSettings><t:Duration>PT10M</t:Duration><t:WaitTimeout>PT1H</t:WaitTimeout><t:StopOnIdleEnd>false</t:StopOnIdleEnd></t:IdleSettings>
    <t:UseUnifiedSchedulingEngine>true</t:UseUnifiedSchedulingEngine>
    <t:StopIfGoingOnBatteries>false</t:StopIfGoingOnBatteries>
    <t:DisallowStartIfOnBatteries>false</t:DisallowStartIfOnBatteries>
  </t:Settings>
  <t:Principals><t:Principal id="Author"><t:UserId>{ANN}</t:UserId><t:LogonType>InteractiveToken</t:LogonType></t:Principal></t:Principals>
  <t:Triggers><t:LogonTrigger><t:UserId>{ANN}</t:UserId></t:LogonTrigger></t:Triggers>
  <t:RegistrationInfo><t:URI>\x</t:URI></t:RegistrationInfo>
</t:Task>"#
        );
        assert_eq!(read(&theirs, ANN), off());
    }

    #[test]
    fn a_task_that_does_anything_else_is_not_ours() {
        let exec = "<Exec><Command>calc.exe</Command></Exec>";
        let changes = [
            // More of what is there once, before and after it.
            (
                "<Actions Context=\"Author\">",
                format!("<Actions Context=\"Author\">{exec}"),
            ),
            ("</Actions>", format!("{exec}</Actions>")),
            ("</Actions>", "<Exec/></Actions>".to_owned()),
            (
                "</Actions>",
                "<ComHandler><ClassId>x</ClassId></ComHandler></Actions>".to_owned(),
            ),
            (
                "</Actions>",
                format!("</Actions><Actions Context=\"Author\">{exec}</Actions>"),
            ),
            ("</Triggers>", "<LogonTrigger/></Triggers>".to_owned()),
            ("</Triggers>", "<BootTrigger/></Triggers>".to_owned()),
            (
                "</Triggers>",
                "<RegistrationTrigger/></Triggers>".to_owned(),
            ),
            (
                "</LogonTrigger>",
                "<EndBoundary>2027-01-01T00:00:00</EndBoundary></LogonTrigger>".to_owned(),
            ),
            (
                "</LogonTrigger>",
                "<Repetition><Interval>PT1M</Interval></Repetition></LogonTrigger>".to_owned(),
            ),
            (
                "</LogonTrigger>",
                "<ExecutionTimeLimit>PT1M</ExecutionTimeLimit></LogonTrigger>".to_owned(),
            ),
            (
                "</Exec>",
                "<WorkingDirectory>C:\\x</WorkingDirectory></Exec>".to_owned(),
            ),
            (
                "</Settings>",
                "<RestartOnFailure><Count>3</Count></RestartOnFailure></Settings>".to_owned(),
            ),
            (
                "</Settings>",
                "<DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter></Settings>".to_owned(),
            ),
            (
                "</Settings>",
                "<WakeToRun>true</WakeToRun></Settings>".to_owned(),
            ),
            (
                "</Settings>",
                "<SomethingNew>1</SomethingNew></Settings>".to_owned(),
            ),
            (
                "</RegistrationInfo>",
                "<SecurityDescriptor>D:</SecurityDescriptor></RegistrationInfo>".to_owned(),
            ),
            (
                "</Principal>",
                "<ProcessTokenSidType>None</ProcessTokenSidType></Principal>".to_owned(),
            ),
            // Something else in its place.
            ("LeastPrivilege", "HighestAvailable".to_owned()),
            ("InteractiveToken", "Password".to_owned()),
            ("serve --at-login", "serve".to_owned()),
            ("IgnoreNew", "StopExisting".to_owned()),
            ("PT0S", "PT72H".to_owned()),
            ("<Enabled>false", "<Enabled>perhaps".to_owned()),
            (
                "tabletist.exe\"</Command>",
                "tabletist.exe\" --more</Command>".to_owned(),
            ),
            ("<Command>\"", "<Command>".to_owned()),
            (r#""C:\Users"#, r#""%TEMP%"#.to_owned()),
            (r#" id="Author""#, r#" id="Other""#.to_owned()),
            (r#" id="Author""#, r#" id="Author" more="1""#.to_owned()),
            (NAMESPACE, "urn:other".to_owned()),
            (
                "<Task ",
                "<!DOCTYPE Task [<!ENTITY a \"b\">]><Task ".to_owned(),
            ),
            // Left out, it says something else.
            (
                "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
                String::new(),
            ),
            (
                "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
                String::new(),
            ),
            ("<StopOnIdleEnd>false</StopOnIdleEnd>", String::new()),
        ];
        for (from, to) in changes {
            let edited = ours().replacen(from, &to, 1);
            assert_ne!(edited, ours(), "{from}");
            assert_eq!(read(&edited, ANN), None, "{to}");
        }
        // Without its user, a logon of anyone's starts it.
        let user = format!("      <UserId>{ANN}</UserId>\n");
        assert_eq!(read(&ours().replacen(&user, "", 1), ANN), None);
        for text in ["", "<Task/>", "<Task", &" ".repeat(LONGEST + 1)] {
            assert_eq!(read(text, ANN), None);
        }
    }
}
