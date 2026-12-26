//! What the system says of a process: Linux in `/proc`, macOS through its
//! own `ps` and `lsof`.

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
pub use macos::*;

/// A descriptor of a process: its number, whether it is a socket, and what
/// the system calls it.
#[derive(Debug)]
pub struct Descriptor {
    pub number: String,
    pub socket: bool,
    pub name: String,
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Descriptor;

    /// Whether `id` runs. One that ended and is not waited for yet does not.
    pub fn runs(id: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{id}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
    }

    /// The words `id` was started with.
    pub fn arguments(id: u32) -> Vec<String> {
        let line = std::fs::read(format!("/proc/{id}/cmdline")).unwrap_or_default();
        let line = String::from_utf8_lossy(&line).into_owned();
        line.split_terminator('\0').map(str::to_owned).collect()
    }

    pub fn all() -> Vec<u32> {
        let entries = std::fs::read_dir("/proc").unwrap();
        entries
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
            .collect()
    }

    pub fn descriptors(id: u32) -> Vec<Descriptor> {
        let entries = std::fs::read_dir(format!("/proc/{id}/fd")).unwrap();
        entries
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = std::fs::read_link(entry.path()).ok()?;
                let name = name.to_string_lossy().into_owned();
                Some(Descriptor {
                    number: entry.file_name().into_string().ok()?,
                    socket: name.starts_with("socket:"),
                    name,
                })
            })
            .collect()
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::process::Command;

    use super::Descriptor;

    fn said(program: &str, arguments: &[&str]) -> String {
        let output = Command::new(program).args(arguments).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Whether `id` runs. One that ended and is not waited for yet does not.
    pub fn runs(id: u32) -> bool {
        let state = said("ps", &["-o", "stat=", "-p", &id.to_string()]);
        let state = state.trim();
        !state.is_empty() && !state.starts_with('Z')
    }

    /// The words `id` was started with; none of the tests' has a space.
    pub fn arguments(id: u32) -> Vec<String> {
        let line = said("ps", &["-ww", "-o", "command=", "-p", &id.to_string()]);
        line.split_whitespace().map(str::to_owned).collect()
    }

    pub fn all() -> Vec<u32> {
        said("ps", &["-ax", "-o", "pid="])
            .split_whitespace()
            .filter_map(|id| id.parse().ok())
            .collect()
    }

    pub fn descriptors(id: u32) -> Vec<Descriptor> {
        let id = id.to_string();
        read(&said(
            "lsof",
            &["-n", "-P", "-w", "-a", "-p", &id, "-F", "ftn"],
        ))
    }

    /// `lsof -F ftn`: a line for each of a file's descriptor, type and
    /// name, by its first letter. The working folder and the program's own
    /// files are listed too, with a word for a number.
    fn read(said: &str) -> Vec<Descriptor> {
        let mut found: Vec<Descriptor> = Vec::new();
        for line in said.lines() {
            match (line.split_at_checked(1), found.last_mut()) {
                (Some(("f", number)), _) => found.push(Descriptor {
                    number: number.to_owned(),
                    socket: false,
                    name: String::new(),
                }),
                (Some(("t", kind)), Some(last)) => last.socket = kind == "unix",
                (Some(("n", name)), Some(last)) => name.clone_into(&mut last.name),
                _ => {}
            }
        }
        found.retain(|file| file.number.bytes().all(|byte| byte.is_ascii_digit()));
        found
    }
}
