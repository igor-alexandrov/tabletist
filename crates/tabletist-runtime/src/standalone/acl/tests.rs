//! The rules and the reading of a descriptor's bytes, over values made
//! here. No system is asked anything.

use super::{Problem, macos, windows};
use crate::standalone::sid::{ADMINISTRATORS, SYSTEM, Sid};

mod on_macos {
    use super::macos::{ADMIN, ALLOW, DENY, Entry, ONLY_INHERIT, Object, Role, problem, right};
    use super::*;

    const WRITING: [u32; 8] = [
        right::WRITE,
        right::APPEND,
        right::DELETE,
        right::DELETE_CHILD,
        right::WRITE_ATTRIBUTES,
        right::WRITE_EXTENDED,
        right::WRITE_SECURITY,
        right::CHANGE_OWNER,
    ];

    fn judged(uid: u32, gid: u32, mode: u32, acl: &[Entry], role: Role) -> Option<Problem> {
        let object = Object {
            uid,
            gid,
            mode,
            acl,
        };
        problem(&object, role, 0)
    }

    fn allow(rights: u32) -> Entry {
        Entry {
            allow: true,
            only_inherit: false,
            rights,
        }
    }

    #[test]
    fn the_owner_and_the_mode_bits_are_as_on_linux() {
        for role in [Role::Held, Role::Secret, Role::SystemFolder] {
            assert_eq!(judged(501, 0, 0o600, &[], role), Some(Problem::Owner));
            assert_eq!(judged(0, 0, 0o620, &[], role), Some(Problem::Writable));
            assert_eq!(judged(0, 0, 0o602, &[], role), Some(Problem::Writable));
            assert_eq!(judged(0, 0, 0o600, &[], role), None);
        }
        assert_eq!(judged(0, 0, 0o644, &[], Role::Held), None);
        assert_eq!(
            judged(0, 0, 0o644, &[], Role::Secret),
            Some(Problem::Readable)
        );
        assert_eq!(judged(0, 20, 0o640, &[], Role::Secret), None);
    }

    #[test]
    fn administrators_may_write_a_folder_of_the_systems_and_no_other() {
        assert_eq!(judged(0, ADMIN, 0o775, &[], Role::SystemFolder), None);
        assert_eq!(
            judged(0, ADMIN, 0o777, &[], Role::SystemFolder),
            Some(Problem::Writable)
        );
        assert_eq!(
            judged(0, 20, 0o775, &[], Role::SystemFolder),
            Some(Problem::Writable)
        );
        assert_eq!(
            judged(0, ADMIN, 0o775, &[], Role::Held),
            Some(Problem::Writable)
        );
    }

    #[test]
    fn each_writing_right_of_an_acl_is_refused_alone() {
        for role in [Role::Held, Role::SystemFolder] {
            for rights in WRITING {
                let acl = [allow(right::READ), allow(rights)];
                assert_eq!(
                    judged(0, 0, 0o755, &acl, role),
                    Some(Problem::Writable),
                    "{rights:#x}"
                );
            }
            // One nobody has named yet.
            assert!(judged(0, 0, 0o755, &[allow(1 << 27)], role).is_some());
            assert_eq!(judged(0, 0, 0o755, &[allow(right::READ)], role), None);
        }
    }

    #[test]
    fn what_only_denies_or_is_only_inherited_grants_nothing() {
        let all = WRITING.iter().fold(0, |all, one| all | one);
        let deny = Entry {
            allow: false,
            ..allow(all)
        };
        let later = Entry {
            only_inherit: true,
            ..allow(all)
        };
        assert_eq!(judged(0, 0, 0o755, &[deny, later], Role::Held), None);
        // A denial is never counted against a grant.
        assert!(judged(0, 0, 0o755, &[deny, allow(right::WRITE)], Role::Held).is_some());
        // Where nobody else may even read, what will be made counts too.
        assert!(judged(0, 0, 0o600, &[later], Role::Secret).is_some());
    }

    /// An entry is read from the system's numbers alone, whoever it is for.
    #[test]
    fn an_entry_is_read_from_its_numbers() {
        // Inherited (0x10), and for files and folders made there (0x60).
        for flags in [0, 0x10, 0x60] {
            assert_eq!(
                Entry::read(ALLOW, flags, right::WRITE),
                Some(allow(right::WRITE))
            );
        }
        assert_eq!(
            Entry::read(DENY, ONLY_INHERIT, right::DELETE),
            Some(Entry {
                allow: false,
                only_inherit: true,
                rights: right::DELETE,
            })
        );
        // An audit entry, an alarm, and kinds nobody has named.
        for kind in [0, 3, 4, 15] {
            assert_eq!(Entry::read(kind, 0, right::READ), None, "{kind}");
        }
        // A right nobody has named is kept, and so refused: among them the
        // generic ones (1 << 21 to 1 << 24), which stand for others.
        for bit in 21..32 {
            let entry = Entry::read(ALLOW, 0, right::READ | 1 << bit).unwrap();
            assert_eq!(
                judged(0, 0, 0o755, &[entry], Role::Held),
                Some(Problem::Writable),
                "{bit}"
            );
        }
    }

    #[test]
    fn a_password_file_and_the_log_have_no_acl_that_allows() {
        let read = [allow(right::READ)];
        for (role, uid, mode) in [
            (Role::Secret, 0, 0o640),
            (Role::AuditFolder(501), 501, 0o700),
            (Role::AuditFile(501), 501, 0o600),
        ] {
            assert_eq!(judged(uid, 20, mode, &[], role), None);
            assert_eq!(judged(uid, 20, mode, &read, role), Some(Problem::Readable));
            assert_eq!(judged(502, 20, mode, &[], role), Some(Problem::Owner));
        }
        assert!(judged(501, 20, 0o750, &[], Role::AuditFolder(501)).is_some());
        assert!(judged(501, 20, 0o644, &[], Role::AuditFile(501)).is_some());
    }
}

mod on_windows {
    use super::windows::{Descriptor, Entry, Role, TRUSTED, descriptor, plain, problem, right};
    use super::*;

    fn sid(text: &str) -> Sid {
        Sid::parse(text).unwrap()
    }

    fn user() -> Sid {
        sid("S-1-5-21-1-2-3-1007")
    }

    fn other() -> Sid {
        sid("S-1-5-21-1-2-3-1008")
    }

    fn users() -> Sid {
        sid("S-1-5-32-545")
    }

    fn allow(sid: Sid, rights: u32) -> Entry {
        Entry {
            allow: true,
            inherit_only: false,
            rights,
            sid,
        }
    }

    fn judged(owner: Sid, entries: &[Entry], role: Role<'_>) -> Option<Problem> {
        let object = Descriptor {
            owner: Some(owner),
            dacl: Some(entries.to_vec()),
            protected: true,
        };
        problem(&object, role, &TRUSTED)
    }

    const FULL: u32 = 0x1f_01ff;
    const READ_AND_EXECUTE: u32 = 0x12_00a9;
    /// In every role but the workload's own log's.
    const NEVER: [u32; 6] = [
        right::DELETE,
        right::DELETE_CHILD,
        right::WRITE_DAC,
        right::WRITE_OWNER,
        right::GENERIC_WRITE,
        right::GENERIC_ALL,
    ];
    const ADDING: [u32; 4] = [
        right::WRITE_DATA,
        right::APPEND_DATA,
        right::WRITE_EA,
        right::WRITE_ATTRIBUTES,
    ];

    #[test]
    fn only_those_who_administer_the_computer_own_what_is_trusted() {
        let readers = [user()];
        for role in [
            Role::Ancestor,
            Role::Held,
            Role::Secret(&readers),
            Role::AuditFolder(user()),
        ] {
            for owner in TRUSTED {
                assert_eq!(judged(owner, &[], role), None, "{role:?}");
            }
            assert_eq!(judged(user(), &[], role), Some(Problem::Owner), "{role:?}");
            let nobody = Descriptor {
                owner: None,
                dacl: Some(Vec::new()),
                protected: true,
            };
            assert_eq!(problem(&nobody, role, &TRUSTED), Some(Problem::Owner));
        }
        assert_eq!(judged(user(), &[], Role::AuditFile(user())), None);
        assert_eq!(
            judged(other(), &[], Role::AuditFile(user())),
            Some(Problem::Owner)
        );
    }

    #[test]
    fn no_dacl_lets_everyone_in_and_an_empty_one_nobody() {
        let open = Descriptor {
            owner: Some(SYSTEM),
            dacl: None,
            protected: true,
        };
        assert_eq!(
            problem(&open, Role::Ancestor, &TRUSTED),
            Some(Problem::Writable)
        );
        assert_eq!(judged(SYSTEM, &[], Role::Held), None);
    }

    #[test]
    fn each_right_is_judged_alone_in_each_role() {
        let everything = [allow(SYSTEM, FULL), allow(ADMINISTRATORS, FULL)];
        let with = |rights| [everything[0], everything[1], allow(users(), rights)];
        let readers = [user()];
        for role in [Role::Ancestor, Role::Held, Role::Secret(&readers)] {
            assert_eq!(judged(SYSTEM, &everything, role), None);
            for rights in NEVER {
                assert_eq!(
                    judged(SYSTEM, &with(rights), role),
                    Some(Problem::Writable),
                    "{role:?} {rights:#x}"
                );
            }
        }
        for rights in ADDING {
            assert_eq!(judged(SYSTEM, &with(rights), Role::Ancestor), None);
            assert_eq!(
                judged(SYSTEM, &with(rights), Role::Held),
                Some(Problem::Writable),
                "{rights:#x}"
            );
        }
        for role in [Role::Ancestor, Role::Held] {
            assert_eq!(judged(SYSTEM, &with(READ_AND_EXECUTE), role), None);
            // MAXIMUM_ALLOWED, ACCESS_SYSTEM_SECURITY and what is not
            // defined for a file.
            for rights in [0x0200_0000, 0x0100_0000, 0x200] {
                assert_eq!(
                    judged(SYSTEM, &with(rights), role),
                    Some(Problem::Unknown),
                    "{rights:#x}"
                );
            }
        }
    }

    #[test]
    fn a_password_file_is_read_by_the_users_the_profile_names_alone() {
        let readers = [user()];
        let role = Role::Secret(&readers);
        for rights in [
            right::READ_DATA,
            right::GENERIC_READ,
            right::EXECUTE,
            READ_AND_EXECUTE,
        ] {
            assert_eq!(judged(SYSTEM, &[allow(user(), rights)], role), None);
            for someone in [users(), other()] {
                assert_eq!(
                    judged(SYSTEM, &[allow(someone, rights)], role),
                    Some(Problem::Readable),
                    "{rights:#x}"
                );
            }
        }
        for rights in ADDING {
            assert_eq!(
                judged(SYSTEM, &[allow(user(), rights)], role),
                Some(Problem::Writable)
            );
        }
        assert_eq!(
            judged(SYSTEM, &[allow(users(), right::READ_ATTRIBUTES)], role),
            None
        );
    }

    #[test]
    fn the_workload_writes_in_its_audit_folder_and_cannot_remove_it() {
        let folder = Role::AuditFolder(user());
        let logging =
            READ_AND_EXECUTE | right::WRITE_DATA | right::WRITE_EA | right::WRITE_ATTRIBUTES;
        assert_eq!(
            judged(ADMINISTRATORS, &[allow(user(), logging)], folder),
            None
        );
        for rights in NEVER {
            assert_eq!(
                judged(ADMINISTRATORS, &[allow(user(), rights)], folder),
                Some(Problem::Writable),
                "{rights:#x}"
            );
        }
        let file = Role::AuditFile(user());
        assert_eq!(judged(user(), &[allow(user(), FULL)], file), None);
        for role in [folder, file] {
            assert_eq!(
                judged(SYSTEM, &[allow(other(), right::READ_ATTRIBUTES)], role),
                Some(Problem::Readable)
            );
        }
    }

    /// Two descriptors, one bit apart: the workload's folder must have a
    /// list of its own. Nothing else is held to it.
    #[test]
    fn the_audit_folder_takes_nothing_from_the_folder_above() {
        let bytes = Bytes::new(ADMINISTRATORS)
            .entry(0, 0x03, FULL, SYSTEM)
            .entry(0, 0x03, FULL, ADMINISTRATORS)
            .entry(0, 0, READ_AND_EXECUTE | right::WRITE_DATA, user());
        let inherits = descriptor(&bytes.done()).unwrap();
        let mut protected = bytes.done();
        protected[3] |= 0x10;
        let own = descriptor(&protected).unwrap();
        assert!(own.protected && !inherits.protected);
        assert_eq!((&own.owner, &own.dacl), (&inherits.owner, &inherits.dacl));

        let folder = Role::AuditFolder(user());
        assert_eq!(problem(&own, folder, &TRUSTED), None);
        assert_eq!(
            problem(&inherits, folder, &TRUSTED),
            Some(Problem::Inherits)
        );
        for role in [Role::Ancestor, Role::AuditFile(user())] {
            assert_eq!(problem(&inherits, role, &TRUSTED), None, "{role:?}");
        }
        // What someone holds is said before where it may come from.
        let open = Bytes::new(ADMINISTRATORS).entry(0, 0x10, FULL, users());
        assert_eq!(
            problem(&descriptor(&open.done()).unwrap(), folder, &TRUSTED),
            Some(Problem::Writable)
        );
    }

    #[test]
    fn an_inherited_entry_counts_and_one_to_be_inherited_does_not() {
        let later = Entry {
            inherit_only: true,
            ..allow(users(), FULL)
        };
        let deny = Entry {
            allow: false,
            ..allow(users(), FULL)
        };
        assert_eq!(judged(SYSTEM, &[later, deny], Role::Held), None);
        assert!(judged(SYSTEM, &[deny, allow(users(), FULL)], Role::Held).is_some());
        // INHERITED_ACE (0x10) on the entry: it is effective all the same.
        let bytes = Bytes::new(SYSTEM).entry(0, 0x10, right::WRITE_DATA, users());
        let read = descriptor(&bytes.done()).unwrap();
        assert_eq!(
            problem(&read, Role::Held, &TRUSTED),
            Some(Problem::Writable)
        );
    }

    /// A self-relative descriptor, as Windows lays one out.
    struct Bytes {
        owner: Vec<u8>,
        entries: Vec<Vec<u8>>,
    }

    fn sid_bytes(sid: Sid) -> Vec<u8> {
        let text = sid.to_string();
        let parts: Vec<u32> = text[4..]
            .split('-')
            .map(|part| part.parse().unwrap())
            .collect();
        let mut bytes = vec![1, u8::try_from(parts.len() - 1).unwrap(), 0, 0];
        bytes.extend(parts[0].to_be_bytes());
        for part in &parts[1..] {
            bytes.extend(part.to_le_bytes());
        }
        bytes
    }

    impl Bytes {
        fn new(owner: Sid) -> Self {
            Self {
                owner: sid_bytes(owner),
                entries: Vec::new(),
            }
        }

        fn entry(mut self, kind: u8, flags: u8, rights: u32, sid: Sid) -> Self {
            let sid = sid_bytes(sid);
            let mut entry = vec![kind, flags];
            entry.extend(u16::try_from(8 + sid.len()).unwrap().to_le_bytes());
            entry.extend(rights.to_le_bytes());
            entry.extend(sid);
            self.entries.push(entry);
            self
        }

        fn done(&self) -> Vec<u8> {
            let dacl = 20 + self.owner.len();
            let mut bytes = vec![1, 0, 0x04, 0x80];
            for offset in [20, 0, 0, dacl] {
                bytes.extend(u32::try_from(offset).unwrap().to_le_bytes());
            }
            bytes.extend(&self.owner);
            let size = 8 + self.entries.iter().map(Vec::len).sum::<usize>();
            bytes.extend([2, 0]);
            bytes.extend(u16::try_from(size).unwrap().to_le_bytes());
            bytes.extend(u16::try_from(self.entries.len()).unwrap().to_le_bytes());
            bytes.extend([0, 0]);
            bytes.extend(self.entries.iter().flatten());
            bytes
        }
    }

    fn two() -> Vec<u8> {
        Bytes::new(ADMINISTRATORS)
            .entry(0, 0, FULL, SYSTEM)
            .entry(1, 0x0b, READ_AND_EXECUTE, users())
            .done()
    }

    #[test]
    fn a_descriptor_is_read_whole() {
        let read = descriptor(&two()).unwrap();
        assert_eq!(read.owner, Some(ADMINISTRATORS));
        assert_eq!(
            read.dacl.unwrap(),
            [
                allow(SYSTEM, FULL),
                Entry {
                    allow: false,
                    inherit_only: true,
                    rights: READ_AND_EXECUTE,
                    sid: users(),
                },
            ]
        );
    }

    #[test]
    fn a_descriptor_cut_short_anywhere_is_unknown() {
        let whole = two();
        for short in 0..whole.len() {
            assert_eq!(
                descriptor(&whole[..short]),
                Err(Problem::Unknown),
                "{short} bytes"
            );
        }
    }

    #[test]
    fn no_byte_set_to_any_value_panics_or_adds_an_entry() {
        let whole = two();
        for at in 0..whole.len() {
            for value in 0..=u8::MAX {
                let mut bytes = whole.clone();
                bytes[at] = value;
                if let Ok(Descriptor {
                    dacl: Some(entries),
                    ..
                }) = descriptor(&bytes)
                {
                    assert!(entries.len() <= 2, "byte {at} as {value}");
                }
            }
        }
    }

    #[test]
    fn offsets_and_sizes_that_lie_are_unknown() {
        let dacl = 20 + 16;
        let first = dacl + 8;
        let changed = |at: usize, value: &[u8]| {
            let mut bytes = two();
            bytes[at..at + value.len()].copy_from_slice(value);
            descriptor(&bytes)
        };
        for (what, at, value) in [
            ("the revision", 0, &[2][..]),
            ("not self-relative", 2, &[4, 0]),
            ("the owner past the end", 4, &[0xff, 0xff, 0, 0]),
            ("the owner at the last offset", 4, &[0xff; 4]),
            ("the owner in the header", 4, &[2, 0, 0, 0]),
            ("the DACL past the end", 16, &[0xff, 0xff, 0, 0]),
            ("the DACL over the owner", 16, &[20, 0, 0, 0]),
            ("the DACL's revision", dacl, &[3]),
            ("a DACL smaller than its header", dacl + 2, &[7, 0]),
            ("a DACL past the end", dacl + 2, &[0xff, 0xff]),
            ("more entries than there are", dacl + 4, &[3, 0]),
            ("an entry of no size", first + 2, &[0, 0]),
            ("an entry too small for its SID", first + 2, &[12, 0]),
            ("an entry past the end", first + 2, &[0xff, 0]),
        ] {
            assert_eq!(changed(at, value), Err(Problem::Unknown), "{what}");
        }
    }

    #[test]
    fn a_missing_dacl_and_a_null_one_are_told_from_an_empty_one() {
        let empty = Bytes::new(SYSTEM).done();
        assert_eq!(descriptor(&empty).unwrap().dacl, Some(Vec::new()));
        let mut missing = empty.clone();
        missing[2] = 0;
        assert_eq!(descriptor(&missing).unwrap().dacl, None);
        let mut null = empty.clone();
        null[16..20].fill(0);
        assert_eq!(descriptor(&null).unwrap().dacl, None);
        let mut unowned = empty;
        unowned[4..8].fill(0);
        assert_eq!(descriptor(&unowned).unwrap().owner, None);
    }

    #[test]
    fn an_entry_of_any_other_kind_makes_it_all_unknown() {
        for kind in 2..=u8::MAX {
            // Even one that is only to be inherited.
            for flags in [0, 0x08] {
                let bytes = Bytes::new(SYSTEM)
                    .entry(0, 0, FULL, SYSTEM)
                    .entry(kind, flags, 0, SYSTEM)
                    .done();
                assert_eq!(descriptor(&bytes), Err(Problem::Unknown), "{kind}");
            }
        }
    }

    #[test]
    fn a_plain_path_has_one_meaning() {
        let long = |units: usize| format!(r"C:\{}", "a".repeat(units - 3));
        for path in [
            r"C:\ProgramData\Tabletist\Standalone\profiles\ci.toml",
            r"D:\data with spaces\books.sqlite3",
            r"C:\Книги\.hidden",
            r"C:\COM\com10\console\nul_",
            &long(259),
        ] {
            assert!(plain(path), "{path}");
        }
        for path in [
            "",
            "C:",
            r"C:\",
            r"c:\a",
            r"C:a",
            "C:/a",
            r"C:\a/b",
            r"\a",
            r"\\server\share\a",
            r"\\?\C:\a",
            r"\\.\C:\a",
            r"C:\a\",
            r"C:\a\\b",
            r"C:\.\a",
            r"C:\a\..\b",
            r"C:\a.",
            r"C:\a \b",
            r"C:\a:stream",
            r"C:\a::$DATA",
            r"C:\a*",
            "C:\\a\nb",
            r"C:\NUL",
            r"C:\nul.txt",
            r"C:\con .txt",
            r"C:\Com1",
            r"C:\LPT¹.log",
            r"C:\CONIN$",
            "é:\\a",
            &long(260),
        ] {
            assert!(!plain(path), "{path}");
        }
    }
}
