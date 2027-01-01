use tabletist_db::files::{Attach, Source};
use tabletist_db::{ConnectSpec, Driver, RedisSpec, SshAuth, SshSpec, TlsMode};

use super::*;
use crate::connections::ConnectionId;
use crate::fixtures::{bookshop_cache, fixture_connection};

fn postgres() -> SavedConnection {
    let mut saved = fixture_connection();
    saved.spec = ConnectSpec {
        driver: Driver::Postgres,
        host: "db.example.com".into(),
        port: 5432,
        user: "reader".into(),
        database: "bookshop".into(),
        ..ConnectSpec::default()
    };
    saved
}

fn files(attach: &[&SavedConnection]) -> SavedConnection {
    let mut saved = fixture_connection();
    saved.spec = ConnectSpec {
        driver: Driver::Files,
        files: Some(Source::Folder("/data/shop".into())),
        attach: attach
            .iter()
            .map(|each| Attach {
                connection: each.id.0.clone(),
                name: each.name.clone(),
            })
            .collect(),
        ..ConnectSpec::default()
    };
    saved
}

/// A change made to a connection.
type Change = Box<dyn Fn(&mut SavedConnection)>;

#[test]
fn every_part_of_what_is_reached_changes_the_target() {
    let base = postgres();
    let before = target(&base, &[]).unwrap();
    let changes: Vec<(&str, Change)> = vec![
        (
            "host",
            Box::new(|saved| saved.spec.host = "other.example.com".into()),
        ),
        ("port", Box::new(|saved| saved.spec.port = 5433)),
        ("user", Box::new(|saved| saved.spec.user = "admin".into())),
        (
            "database",
            Box::new(|saved| saved.spec.database = "ledger".into()),
        ),
        (
            "driver",
            Box::new(|saved| saved.spec.driver = Driver::MySql),
        ),
        ("tls", Box::new(|saved| saved.spec.tls = TlsMode::Disable)),
        (
            "ca file",
            Box::new(|saved| saved.spec.ca_file = Some("/ca.pem".into())),
        ),
        (
            "sqlite path",
            Box::new(|saved| saved.spec.sqlite_path = Some("/x.db".into())),
        ),
        (
            "bigquery key",
            Box::new(|saved| saved.spec.bigquery_key = Some("/k.json".into())),
        ),
        (
            "ssh",
            Box::new(|saved| {
                saved.spec.ssh = Some(SshSpec {
                    host: "bastion".into(),
                    port: None,
                    user: "ops".into(),
                    auth: SshAuth::Agent,
                })
            }),
        ),
        (
            "password mode",
            Box::new(|saved| saved.password = PasswordMode::Keyring),
        ),
        (
            "password command",
            Box::new(|saved| {
                saved.password = PasswordMode::Command;
                saved.password_command = vec!["op".into(), "read".into(), "x".into()];
            }),
        ),
        (
            "ssh secret",
            Box::new(|saved| saved.ssh_secret = PasswordMode::Ask),
        ),
        ("id", Box::new(|saved| saved.id = ConnectionId::new())),
    ];
    for (what, change) in changes {
        let mut changed = base.clone();
        change(&mut changed);
        assert_ne!(target(&changed, &[]).unwrap(), before, "{what}");
    }
    // What does not change what is reached: its name, group, look.
    let mut renamed = base.clone();
    renamed.name = "Renamed".into();
    renamed.group = Some("Elsewhere".into());
    renamed.read_only = Some(false);
    assert_eq!(target(&renamed, &[]).unwrap(), before);
}

#[test]
fn a_password_command_is_kept_as_a_hash_of_its_arguments() {
    let mut saved = postgres();
    saved.password = PasswordMode::Command;
    saved.password_command = vec!["pass".into(), "show".into(), "hunter2 db".into()];
    let one = target(&saved, &[]).unwrap();
    let written = serde_json::to_string(&one).unwrap();
    assert!(!written.contains("hunter2"), "{written}");
    assert!(!written.contains("\"pass\""), "{written}");
    // Arguments are hashed as a list, so where one ends is part of it.
    saved.password_command = vec!["pass".into(), "show hunter2".into(), "db".into()];
    let other = target(&saved, &[]).unwrap();
    assert_ne!(one.password_command, other.password_command);
}

/// Another account or another reference is another target, through a
/// Files connection that attaches it too, and what is kept shows neither.
#[test]
fn a_1password_source_is_kept_as_a_digest_of_both_parts() {
    use crate::connections::onepassword::{Account, OnePassword, Reference, fixture};

    let mut shop = postgres();
    shop.password = PasswordMode::OnePassword;
    shop.onepassword = Some(fixture());
    let lake = files(&[&shop]);
    let of = |source: Option<OnePassword>| {
        let mut shop = shop.clone();
        shop.onepassword = source;
        let direct = target(&shop, &[])?;
        target(&lake, &[shop, lake.clone()]).map(|attached| (direct, attached))
    };
    let (direct, attached) = of(Some(fixture())).unwrap();
    assert_eq!(
        of(Some(fixture())),
        Ok((direct.clone(), attached.clone())),
        "the same source is the same target"
    );
    for written in [&direct, &attached] {
        let text = serde_json::to_string(written).unwrap();
        assert!(!text.contains("BOOKSHOPBOOKSHOP"), "{text}");
        assert!(!text.contains("op://"), "{text}");
        assert_eq!(&serde_json::from_str::<Target>(&text).unwrap(), written);
    }
    for changed in [
        OnePassword {
            account: Account::try_from("BOOKSHOPBOOKSHOPBOOKSHOP33".to_owned()).unwrap(),
            ..fixture()
        },
        OnePassword {
            reference: Reference::try_from("op://Bookshop/Database/reader".to_owned()).unwrap(),
            ..fixture()
        },
    ] {
        let (other, through) = of(Some(changed)).unwrap();
        assert_ne!(other, direct);
        assert_ne!(through, attached);
    }
    // The mode alone names no password.
    assert_eq!(of(None), Err(TargetError::Unwritable));
    // A source left behind by another mode is no part of the target.
    shop.password = PasswordMode::Keyring;
    let left = target(&shop, &[]).unwrap();
    shop.onepassword = None;
    assert_eq!(target(&shop, &[]).unwrap(), left);
}

#[test]
fn an_attachment_is_followed_to_its_own_target() {
    let shop = postgres();
    let lake = files(&[&shop]);
    let all = [shop.clone(), lake.clone()];
    let before = target(&lake, &all).unwrap();
    assert_eq!(
        before.attach[0].target.as_deref(),
        Some(&target(&shop, &all).unwrap())
    );
    // The attached connection retargeted: the Files connection's target is
    // another.
    let mut moved = shop.clone();
    moved.spec.host = "elsewhere.example.com".into();
    let after = target(&lake, &[moved, lake.clone()]).unwrap();
    assert_ne!(after, before);
    // Gone, then back: neither is the target it was.
    let gone = target(&lake, std::slice::from_ref(&lake)).unwrap();
    assert_eq!(gone.attach[0].target, None);
    assert_ne!(gone, before);
}

#[test]
fn a_loop_of_attachments_and_redis_have_no_target() {
    let mut first = files(&[]);
    let mut second = files(&[]);
    first.spec.attach = vec![Attach {
        connection: second.id.0.clone(),
        name: "second".into(),
    }];
    second.spec.attach = vec![Attach {
        connection: first.id.0.clone(),
        name: "first".into(),
    }];
    let all = [first.clone(), second.clone()];
    assert_eq!(target(&first, &all), Err(TargetError::Loop));
    // A chain deeper than any join is refused too.
    let mut chain: Vec<SavedConnection> = vec![postgres()];
    for _ in 0..MAX_DEPTH {
        let next = files(&[chain.last().unwrap()]);
        chain.push(next);
    }
    assert_eq!(
        target(chain.last().unwrap(), &chain),
        Err(TargetError::Loop)
    );
    assert_eq!(target(&bookshop_cache(), &[]), Err(TargetError::Redis));
}

#[test]
fn a_target_reads_back_as_it_was_written() {
    let shop = postgres();
    let lake = files(&[&shop]);
    let written = target(&lake, &[shop, lake.clone()]).unwrap();
    let text = serde_json::to_string(&written).unwrap();
    assert_eq!(serde_json::from_str::<Target>(&text).unwrap(), written);
}

#[test]
fn a_wide_tree_of_shared_attachments_is_bounded() {
    // Each level attaches the one below twice: 2^8 paths at depth 8,
    // within the depth bound.
    let mut levels: Vec<SavedConnection> = vec![postgres()];
    for _ in 0..7 {
        let below = levels.last().unwrap().clone();
        let mut next = files(&[&below, &below]);
        next.spec.attach[1].name = "again".into();
        levels.push(next);
    }
    assert_eq!(
        target(levels.last().unwrap(), &levels),
        Err(TargetError::TooLarge)
    );
    // A narrow one of the same depth is fine.
    assert!(target(&levels[2], &levels).is_ok());
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_is_refused_not_rewritten() {
    use std::os::unix::ffi::OsStrExt;
    let odd = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b"/data/shop\xff.db"));
    let mut saved = fixture_connection();
    saved.spec = ConnectSpec::sqlite(odd.clone());
    assert_eq!(target(&saved, &[]), Err(TargetError::NotUtf8));
    let mut ca = postgres();
    ca.spec.ca_file = Some(odd.clone());
    assert_eq!(target(&ca, &[]), Err(TargetError::NotUtf8));
    let mut lake = files(&[]);
    lake.spec.files = Some(Source::Folder(odd));
    assert_eq!(target(&lake, &[]), Err(TargetError::Unwritable));
}

#[test]
fn a_sqlite_file_named_by_a_relative_path_has_no_target() {
    for relative in ["shop.db", "./shop.db", "../data/shop.db"] {
        let mut saved = fixture_connection();
        saved.spec = ConnectSpec::sqlite(relative);
        assert_eq!(
            target(&saved, &[]),
            Err(TargetError::Relative),
            "{relative}"
        );
    }
    // As a `sqlite:` URL writes it, too.
    let mut saved = fixture_connection();
    saved.spec = ConnectSpec::from_url("sqlite:relative.db").unwrap().0;
    assert_eq!(target(&saved, &[]), Err(TargetError::Relative));
    // Attached to a Files connection, the whole target is refused.
    let mut shop = fixture_connection();
    shop.spec = ConnectSpec::sqlite("shop.db");
    let lake = files(&[&shop]);
    assert_eq!(
        target(&lake, &[shop.clone(), lake.clone()]),
        Err(TargetError::Relative)
    );
    // A full path is a target.
    shop.spec = ConnectSpec::sqlite("/data/shop.db");
    assert!(target(&shop, &[]).is_ok());
}

#[test]
fn a_rooted_path_is_a_target_bound_to_the_file_programs_open() {
    let mut saved = fixture_connection();
    saved.spec = ConnectSpec::sqlite("/data/shop.db");
    let named = target(&saved, &[]).unwrap().sqlite_path.unwrap();
    let opened = bound(&saved.spec).sqlite_path.unwrap();
    // What the target names is what programs open, and it is absolute.
    assert_eq!(std::path::PathBuf::from(&named), opened);
    assert!(opened.is_absolute(), "{}", opened.display());
    #[cfg(windows)]
    {
        // `\data\shop.db` names the drive Tabletist runs on.
        let drive = std::path::absolute("\\").unwrap();
        assert!(named.starts_with(&*drive.to_string_lossy()), "{named}");
        // `C:shop.db` has no root: refused.
        saved.spec = ConnectSpec::sqlite("C:shop.db");
        assert_eq!(target(&saved, &[]), Err(TargetError::Relative));
    }
    #[cfg(unix)]
    assert_eq!(named, "/data/shop.db");
}

#[test]
fn an_sql_target_is_written_as_before() {
    let mut saved = postgres();
    saved.id = ConnectionId("shop".into());
    let written = serde_json::to_string(&target(&saved, &[]).unwrap()).unwrap();
    // The bytes of the version before Redis had a target.
    assert_eq!(
        written,
        concat!(
            r#"{"connection":"shop","driver":"postgres","host":"db.example.com","port":5432,"#,
            r#""user":"reader","database":"bookshop","sqlite_path":null,"bigquery_key":null,"#,
            r#""tls":"prefer","ca_file":null,"ssh":null,"files":null,"#,
            r#""csv":{"delimiter":"detect","header":"detect","overrides":[],"types":"sample"},"#,
            r#""password":"none","password_command":null,"ssh_secret":"none","attach":[]}"#
        )
    );
}

#[test]
fn a_redis_target_changes_with_what_it_reaches() {
    // Absolute on the system the test runs on.
    const PEM: &str = if cfg!(windows) { "C:/a.pem" } else { "/a.pem" };
    fn redis(change: fn(&mut RedisSpec)) -> Change {
        Box::new(move |saved| change(saved.spec.redis.get_or_insert_default()))
    }
    let base = bookshop_cache();
    let before = keys_target(&base).unwrap();
    let changes: Vec<(&str, Change)> = vec![
        ("database", redis(|redis| redis.database = 1)),
        ("tls", redis(|redis| redis.tls.enabled = true)),
        ("ca", redis(|redis| redis.tls.ca = Some(PEM.into()))),
        ("cert", redis(|redis| redis.tls.cert = Some(PEM.into()))),
        ("key", redis(|redis| redis.tls.key = Some(PEM.into()))),
        ("verify", redis(|redis| redis.tls.verify_host = false)),
        ("host", Box::new(|saved| saved.spec.host = "other".into())),
        ("port", Box::new(|saved| saved.spec.port = 6380)),
        ("user", Box::new(|saved| saved.spec.user = "admin".into())),
        (
            "ssh",
            Box::new(|saved| {
                saved.spec.ssh = Some(SshSpec {
                    host: "bastion".into(),
                    port: None,
                    user: "ops".into(),
                    auth: SshAuth::Agent,
                });
            }),
        ),
        (
            "password",
            Box::new(|saved| saved.password = PasswordMode::Ask),
        ),
        ("id", Box::new(|saved| saved.id = ConnectionId::new())),
    ];
    for (what, change) in changes {
        let mut changed = base.clone();
        change(&mut changed);
        assert_ne!(keys_target(&changed).unwrap(), before, "{what}");
    }
    let mut same = base.clone();
    same.name = "Renamed".into();
    same.group = Some("Elsewhere".into());
    same.spec.redis.get_or_insert_default().browsing.page = 5000;
    assert_eq!(keys_target(&same).unwrap(), before);
    let text = serde_json::to_string(&before).unwrap();
    assert_eq!(serde_json::from_str::<Target>(&text).unwrap(), before);
    // A certificate that depends on the folder Tabletist runs in.
    let mut relative = base;
    relative.spec.redis.get_or_insert_default().tls.ca = Some("ca.pem".into());
    assert_eq!(keys_target(&relative), Err(TargetError::Relative));
}

#[test]
fn only_a_redis_connection_has_a_target_for_its_keys() {
    let cache = bookshop_cache();
    assert_eq!(target(&cache, &[]), Err(TargetError::Redis));
    // Nor through a Files connection that attaches it.
    let lake = files(&[&cache]);
    assert_eq!(
        target(&lake, &[cache, lake.clone()]),
        Err(TargetError::Redis)
    );
    for driver in [
        Driver::Postgres,
        Driver::MySql,
        Driver::Sqlite,
        Driver::BigQuery,
        Driver::Files,
        Driver::ClickHouse,
    ] {
        let mut saved = postgres();
        saved.spec.driver = driver;
        assert_eq!(
            keys_target(&saved),
            Err(TargetError::NotRedis),
            "{driver:?}"
        );
    }
}

/// Nothing of it can be approved, so no approval can serve it.
#[test]
fn a_clickhouse_connection_has_no_target() {
    let mut saved = postgres();
    saved.spec.driver = Driver::ClickHouse;
    assert_eq!(target(&saved, &[]), Err(TargetError::ClickHouse));
    let lake = files(&[&saved]);
    assert_eq!(
        target(&lake, &[saved, lake.clone()]),
        Err(TargetError::ClickHouse)
    );
}
