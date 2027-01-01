//! ClickHouse in the window against a real server, through the app's own
//! backend: the dialog's Test and Save & Connect, the page's Check again, a
//! table's structure and definition, and Close connection.
//!
//! `docker compose up -d --build --wait clickhouse ssh` and set
//! TABLETIST_TEST_CLICKHOUSE_URL, and TABLETIST_TEST_CLICKHOUSE_HTTPS_URL
//! for TLS; each is skipped without its own.

use std::path::Path;
use std::time::Duration;

use tabletist_db::{Driver, TlsMode};

use crate::backend::{Backend, Waker};
use crate::model::{Action, ConnectionForm, Dialog, TestState};
use crate::secrets::Keyring;
use crate::testing::{Harness, labels};
use crate::theme::Look;

const WAIT: Duration = Duration::from_secs(30);

fn form(harness: &mut Harness) -> &mut ConnectionForm {
    match &mut harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        _ => panic!("the connection dialog is not open"),
    }
}

/// The app over `folder`, with the dialog filled from the URL in
/// `variable`: its TLS mode as the URL gives it, and the compose file's CA
/// where that checks the certificate.
fn filled(variable: &str, look: Look, mode: TlsMode, folder: &Path) -> Option<Harness> {
    let Ok(url) = std::env::var(variable) else {
        eprintln!("skipped: {variable} is not set");
        return None;
    };
    let backend = Backend::start_with(Waker::default(), Keyring::memory());
    let mut harness = Harness::over(egui::vec2(1280.0, 1400.0), folder, backend);
    harness.set_look(look);
    harness.app.apply(Action::NewConnection);
    let form = form(&mut harness);
    form.url_mode = true;
    form.url = url;
    harness.app.apply(Action::ApplyUrl);
    let filled = self::form(&mut harness);
    assert_eq!(filled.driver, Driver::ClickHouse);
    assert_eq!(filled.tls, mode, "the mode is the URL's");
    filled.name = "Bookshop events".into();
    if mode == TlsMode::VerifyFull {
        let ca = Path::new(env!("CARGO_MANIFEST_DIR")).join("compose/clickhouse/ca.pem");
        filled.ca_file = ca.display().to_string();
    }
    harness.settle();
    Some(harness)
}

/// How a Test ended. Any other end fails, without what it said: that may
/// quote the server.
#[derive(Debug, PartialEq)]
enum Ended {
    Passed,
    Refused,
}

fn tested(harness: &mut Harness) -> Ended {
    harness.app.apply(Action::TestConnection);
    assert!(
        matches!(form(harness).test, TestState::Running(_)),
        "the Test is sent"
    );
    let ended = harness.run_until(WAIT, |app| match &app.dialog {
        Some(Dialog::Connection(form)) => !matches!(form.test, TestState::Running(_)),
        _ => false,
    });
    assert!(ended, "the Test did not end");
    match &form(harness).test {
        TestState::Passed => Ended::Passed,
        TestState::Failed(why) => {
            assert!(!why.contains("PRIVATE"), "the refusal repeats the password");
            Ended::Refused
        }
        TestState::Idle | TestState::Running(_) => panic!("the Test has no answer"),
        TestState::Untrusted { .. } => panic!("no SSH host is asked"),
    }
}

fn opens_and_checks(variable: &str, look: Look, mode: TlsMode, security: &str) {
    let folder = tempfile::tempdir().unwrap();
    let Some(mut harness) = filled(variable, look, mode, folder.path()) else {
        return;
    };
    let password = std::mem::replace(&mut form(&mut harness).password, "PRIVATE".into());
    assert_eq!(tested(&mut harness), Ended::Refused);
    form(&mut harness).password = password;
    assert_eq!(tested(&mut harness), Ended::Passed);

    harness.app.apply(Action::SaveConnection { connect: true });
    let tab = harness.app.active_tab_id();
    let read = |app: &crate::app::App| {
        app.workspace(tab).is_some_and(|workspace| {
            workspace.server_version.value.is_some() && workspace.session_zone.value.is_some()
        })
    };
    assert!(harness.run_until(WAIT, read), "the server says who it is");
    let shown = labels(&harness.settle()).join("\n");
    for said in ["ClickHouse 2", security] {
        let found = shown.to_lowercase().contains(&said.to_lowercase());
        assert!(found, "{said} is on the page");
    }
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(workspace.tabs.is_empty());
    assert_eq!(workspace.spec.tls, mode);
    // What the app keeps is in the test's own folder, not the person's.
    let kept = harness.app.dirs.connections_file();
    assert!(kept.starts_with(folder.path()));
    assert!(harness.run_until(WAIT, |_| kept.is_file()));

    let session = harness.app.workspace(tab).unwrap().session;
    let checked = harness.app.workspace(tab).unwrap().server_checked;
    harness.click("Check again");
    let again = harness.run_until(WAIT, |app| {
        read(app) && app.workspace(tab).unwrap().server_checked > checked
    });
    assert!(again, "it is checked again");
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(workspace.session == session, "on the same session");

    // A table every server has, which its user may read.
    let listed = harness.run_until(WAIT, |app| {
        let tree = &app.workspace(tab).unwrap().tree;
        tree.schemas.value.is_some() && !tree.schemas.is_loading()
    });
    assert!(listed, "its databases are listed");
    harness.app.apply(Action::OpenObject {
        tab,
        object: tabletist_db::ObjectRef::new("system", "one"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    let front = |app: &crate::app::App| app.workspace(tab).unwrap().active_tab.unwrap();
    let id = front(&harness.app);
    let read = harness.run_until(WAIT, |app| {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        object.structure.value.is_some()
    });
    assert!(read, "its structure is read");
    let shown = labels(&harness.settle()).join("\n");
    assert!(shown.contains("SystemOne") && shown.contains("dummy"));
    harness.app.apply(Action::SetView {
        tab,
        object_tab: id,
        view: crate::model::ObjectView::Ddl,
    });
    let read = harness.run_until(WAIT, |app| {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        object.ddl.value.is_some()
    });
    assert!(read, "its definition is read");
    let object = harness.app.workspace(tab).unwrap().object_tab(id).unwrap();
    assert!(object.rows.value.is_none() && object.count.value.is_none());
    harness.app.apply(Action::CloseTab { tab, id });

    harness.click("Close connection");
    harness.settle();
    assert!(harness.app.workspace(tab).is_none());
}

#[test]
fn a_real_server_is_tested_opened_checked_and_closed() {
    opens_and_checks(
        "TABLETIST_TEST_CLICKHOUSE_URL",
        Look::macos(),
        TlsMode::Disable,
        "Security: Not encrypted",
    );
}

#[test]
fn a_real_server_is_verified_against_its_ca() {
    opens_and_checks(
        "TABLETIST_TEST_CLICKHOUSE_HTTPS_URL",
        Look::omarchy(),
        TlsMode::VerifyFull,
        "Security: TLS verified",
    );
}
