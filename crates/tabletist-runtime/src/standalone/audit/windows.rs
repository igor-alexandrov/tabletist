//! The audit log's folder and files on Windows. The workload's own folder
//! is an administrator's: its access control list lets the workload list it
//! and make files, which get full rights for the workload from an entry for
//! what is made there, and nobody else in. The workload cannot remove or
//! rename the folder, so it cannot put a link in its place. SQLite makes
//! and removes files there, in several processes at once: a check of one
//! shares everything, deletion too, and never stands in its way.

use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

use winapi_util::file::information;

use super::{FILES, Unavailable, folder, root, unavailable};
use crate::standalone::acl::Problem;
use crate::standalone::acl::windows::{Role, problem, right};
use crate::standalone::trust::windows::{described, id, open_itself, share};
use crate::standalone::trust::{Pins, Trust};
use crate::standalone::user::User;

const IS_FOLDER: u64 = 0x10;
const IS_REPARSE_POINT: u64 = 0x400;

const SHARED: u32 = share::READ | share::WRITE | share::DELETE;

/// What a check of a file asks for: nothing SQLite could be refused by.
const LOOKING: u32 = right::READ_ATTRIBUTES | right::READ_CONTROL | right::SYNCHRONIZE;

/// The link itself, never what it names.
const NOT_FOLLOWED: u32 = 0x0020_0000;

/// The user's folder, held open with every folder above it.
pub(super) struct Folder {
    real: PathBuf,
    trust: Trust,
    _above: Pins,
    _own: File,
}

/// The user's folder, through the administrators' folders above it.
pub(super) fn user_folder(
    trust: &Trust,
    profile: &str,
    user: User,
) -> Result<(Folder, PathBuf), Unavailable> {
    let above = PathBuf::from(root()).join(profile);
    let logical = folder(profile, user);
    let pins = trust.folder_at(&above).map_err(|why| {
        Unavailable(format!(
            "The audit log's folder cannot be used: {why}. Your administrator lays it out."
        ))
    })?;
    let real = trust.real(&logical);
    let refused = |problem: &str| unavailable(&logical, problem);
    let own = open_itself(
        &real,
        right::READ_DATA | LOOKING,
        share::READ | share::WRITE,
    )
    .map_err(|error| match error.kind() {
        ErrorKind::NotFound => refused("it is not there"),
        kind => refused(&format!("it cannot be opened ({kind})")),
    })?;
    let is = information(&own)
        .map_err(|error| refused(&format!("it cannot be read ({})", error.kind())))?;
    if is.file_attributes() & IS_REPARSE_POINT != 0 || is.file_attributes() & IS_FOLDER == 0 {
        return Err(refused("it is a link or not a folder"));
    }
    trust
        .placed(&is, &logical)
        .map_err(|why| refused(&why.to_string()))?;
    let of = described(&own).map_err(|why| refused(&why))?;
    match problem(&of, Role::AuditFolder(user.sid), trust.trusted()) {
        None => Ok((
            Folder {
                real,
                trust: trust.clone(),
                _above: pins,
                _own: own,
            },
            logical,
        )),
        Some(Problem::Owner) => Err(refused("it is not owned by an administrator")),
        Some(Problem::Writable) => Err(refused(
            "someone may do more there than this user may: list it and make files",
        )),
        Some(Problem::Readable) => Err(refused("others may read it")),
        Some(Problem::Inherits) => Err(refused(
            "it inherits from the folder above it, and must have a list of its own",
        )),
        Some(Problem::Unknown) => Err(refused("its access control list is not understood")),
    }
}

/// `name` in `folder`, opened to be looked at and never followed; `None`
/// where it is not there. One that is being removed is refused for a
/// moment, until the last program that has it open lets it go.
fn looked(folder: &Folder, name: &str) -> std::io::Result<Option<File>> {
    let mut tries = 0;
    loop {
        match open_itself(&folder.real.join(name), LOOKING, SHARED) {
            Ok(file) => return Ok(Some(file)),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error)
                if error.kind() == ErrorKind::PermissionDenied
                    && name != FILES[0]
                    && tries < 10 =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error),
        }
    }
}

fn unread(error: &std::io::Error) -> String {
    format!("it cannot be read ({})", error.kind())
}

/// The volume and index of `name` in `folder`, never through a link.
pub(super) fn identity(folder: &Folder, name: &str) -> Result<(u64, u64), String> {
    let file = looked(folder, name)
        .map_err(|error| unread(&error))?
        .ok_or("it is not there")?;
    information(&file)
        .map(|is| id(&is))
        .map_err(|error| unread(&error))
}

/// What is wrong with `name` in `folder`, where it is there; `None` where
/// it is not, or is as it must be.
pub(super) fn existing(folder: &Folder, name: &str, user: User) -> Option<String> {
    match looked(folder, name) {
        Ok(None) => None,
        Err(error) => Some(unread(&error)),
        Ok(Some(file)) => as_it_must_be(folder, &file, name, user).err(),
    }
}

/// Makes `name` in `folder`, never over a link, with the rights the folder
/// gives what is made in it, or checks the one that is there. The one made
/// is checked too: a folder that gives none leaves a file others may read.
pub(super) fn made_or_checked(folder: &Folder, name: &str, user: User) -> Result<(), String> {
    // Three times at most: another process may make it between the tries,
    // and SQLite may take it away again before it is looked at.
    for _ in 0..3 {
        let made = OpenOptions::new()
            .write(true)
            .create_new(true)
            .access_mode(right::WRITE_DATA | LOOKING)
            .share_mode(SHARED)
            .custom_flags(NOT_FOLLOWED)
            .open(folder.real.join(name));
        let file = match made {
            Ok(made) => Some(made),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                looked(folder, name).map_err(|error| unread(&error))?
            }
            // A name that is being removed cannot be made yet; `looked`
            // waits for it, and says what stays wrong.
            Err(error) if error.kind() == ErrorKind::PermissionDenied && name != FILES[0] => {
                match looked(folder, name).map_err(|error| unread(&error))? {
                    Some(file) => Some(file),
                    None => continue,
                }
            }
            Err(error) => return Err(format!("it could not be made ({})", error.kind())),
        };
        // `None`: SQLite took it away as the last process closed it.
        if let Some(file) = file
            && as_it_must_be(folder, &file, name, user)?
        {
            return Ok(());
        }
    }
    Err("it came and went while it was made".into())
}

/// Whether the file `name` is as a log's file must be, and still has its
/// name: a sidecar SQLite is removing may be seen with none, and only a
/// sidecar may.
fn as_it_must_be(folder: &Folder, file: &File, name: &str, user: User) -> Result<bool, String> {
    let is = information(file).map_err(|error| unread(&error))?;
    if is.file_attributes() & IS_REPARSE_POINT != 0 {
        return Err("it is a link".into());
    }
    if is.file_attributes() & IS_FOLDER != 0 {
        return Err("it is not a regular file".into());
    }
    match is.number_of_links() {
        1 => {}
        0 if name != FILES[0] => return Ok(false),
        0 => return Err("it was removed while it was checked".into()),
        _ => return Err("it has another name (a hard link)".into()),
    }
    match problem(
        &described(file)?,
        Role::AuditFile(user.sid),
        folder.trust.trusted(),
    ) {
        None => Ok(true),
        Some(Problem::Owner) => Err("it is not this user's".into()),
        Some(Problem::Writable | Problem::Readable) => Err("others may read or change it".into()),
        Some(Problem::Inherits | Problem::Unknown) => {
            Err("its access control list is not understood".into())
        }
    }
}
