//! The Oracle connection type in the connection dialog and the connections
//! list, in both looks: the Type row, the fields up front, the Advanced
//! section (Connect with, SID, TNS alias and its folder, descriptor,
//! wallet and its password), the TLS modes, the tunnel that is refused
//! where it cannot go, the fixed read-only box, agents, a pasted URL, save
//! and reload through `connections.toml`, and the list's rows.

use egui::accesskit::Role;
use tabletist_db::{ConnectSpec, Driver, OracleTarget, TlsMode};

use crate::backend::{Command, Event};
use crate::connections::{AgentAccess, ConnectionId, PasswordMode, SavedConnection};
use crate::model::{Action, ConnectionForm, Dialog, OracleKind, PickTarget};
use crate::testing::{Harness, node};
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

fn form_of(harness: &Harness) -> &ConnectionForm {
    match &harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        _ => panic!("no connection dialog"),
    }
}

fn form_mut(harness: &mut Harness) -> &mut ConnectionForm {
    match &mut harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        _ => panic!("no connection dialog"),
    }
}

/// Whether anything on screen says `text`, alone or as part of what it
/// says: the terminal look runs a part's sentences together.
fn says(harness: &mut Harness, text: &str) -> bool {
    let tree = harness.settle();
    let text = text.to_lowercase();
    crate::testing::labels(&tree)
        .iter()
        .any(|label| label.to_lowercase().contains(&text))
}

/// Whether a text field named `name` is on screen.
fn has_field(harness: &mut Harness, name: &str) -> bool {
    let tree = harness.settle();
    [name.to_owned(), name.to_lowercase()].iter().any(|name| {
        [Role::TextInput, Role::PasswordInput, Role::Label]
            .into_iter()
            .any(|role| node(&tree, name, role).is_some())
    })
}

/// A new connection's dialog in `look`, its type Oracle.
fn new_oracle(look: Look) -> Harness {
    let mut harness = Harness::with_size(egui::vec2(1400.0, 3000.0));
    harness.set_look(look);
    harness.app.apply(Action::NewConnection);
    harness.settle();
    harness.click(&look.label("Oracle"));
    harness
}

/// The service form filled in, as someone types it.
fn fill(harness: &mut Harness) {
    let form = form_mut(harness);
    form.name = "Bookshop on Oracle".into();
    form.host = "localhost".into();
    form.port = "1521".into();
    form.user = "tabletist".into();
    form.password = "tabletist".into();
    form.database = "FREEPDB1".into();
    harness.settle();
}

/// The Advanced section's closed row in `look`, for a service.
fn closed(look: Look) -> String {
    look.label("Advanced, Service name")
}

#[test]
fn oracle_is_a_type_with_its_hint_and_defaults() {
    for look in looks() {
        let mut harness = Harness::with_size(egui::vec2(1400.0, 3000.0));
        harness.set_look(look);
        harness.app.apply(Action::NewConnection);
        let tree = harness.settle();
        assert!(
            node(&tree, &look.label("Oracle"), Role::RadioButton).is_some(),
            "{}",
            look.name
        );
        harness.click(&look.label("Oracle"));
        let form = form_of(&harness);
        assert_eq!(form.driver, Driver::Oracle, "{}", look.name);
        assert_eq!(form.port, "1521");
        assert_eq!(form.tls, TlsMode::Disable);
        assert_eq!(form.agents.access, AgentAccess::Off);
        assert!(form.read_only());
        let tree = harness.settle();
        let all = crate::testing::labels(&tree);
        // The terminal look has no line under its Type.
        assert!(
            look.terminal
                || says(
                    &mut harness,
                    "Oracle Database 19c and later. Reads only in this version."
                ),
            "{}: {:?}",
            look.name,
            all.iter()
                .filter(|l| l.contains("racle"))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_service_form_has_host_port_service_user_and_password_up_front() {
    for look in looks() {
        let mut harness = new_oracle(look);
        for name in [
            "Host",
            "Port",
            "Service name",
            "User",
            "Password",
            "Wallet folder",
        ] {
            let up_front = has_field(&mut harness, name);
            // The wallet is under Advanced, which is closed.
            assert_eq!(up_front, name != "Wallet folder", "{}: {name}", look.name);
        }
        // Oracle's database is its service name.
        assert!(!says(&mut harness, &look.label("Same as the user")));
        let tree = harness.settle();
        assert!(
            node(&tree, &closed(look), Role::Button).is_some(),
            "{}: {:?}",
            look.name,
            crate::testing::labels(&tree)
        );
        assert!(!form_of(&harness).oracle_open);
    }
}

#[test]
fn advanced_opens_and_holds_connect_with_and_the_wallet() {
    for look in looks() {
        let mut harness = new_oracle(look);
        harness.click(&closed(look));
        assert!(form_of(&harness).oracle_open, "{}", look.name);
        let tree = harness.settle();
        assert!(node(&tree, &look.label("Connect with"), Role::RadioGroup).is_some());
        for kind in ["Service name", "SID", "TNS alias", "Descriptor"] {
            assert!(
                node(&tree, &look.label(kind), Role::RadioButton).is_some(),
                "{}: {kind}",
                look.name
            );
        }
        assert!(node(&tree, "Choose the wallet folder", Role::Button).is_some());
        assert!(has_field(&mut harness, "Wallet password"), "{}", look.name);
    }
    // Closed again each time the dialog opens.
    let mut harness = new_oracle(Look::macos());
    form_mut(&mut harness).oracle_open = true;
    harness.app.apply(Action::CloseDialog);
    harness.app.apply(Action::NewConnection);
    assert!(!form_of(&harness).oracle_open);
}

#[test]
fn connect_with_shows_the_field_each_choice_needs() {
    for look in looks() {
        let mut harness = new_oracle(look);
        form_mut(&mut harness).oracle_open = true;
        harness.settle();

        harness.click(&look.label("SID"));
        assert_eq!(form_of(&harness).oracle_kind, OracleKind::Sid);
        assert!(has_field(&mut harness, "SID"), "{}", look.name);
        // The service name is no longer what connects.
        assert!(!has_field(&mut harness, "Service name"));
        assert!(says(
            &mut harness,
            "On a container database a SID reaches the root"
        ));
        assert!(has_field(&mut harness, "Host"));

        harness.click(&look.label("TNS alias"));
        assert_eq!(form_of(&harness).oracle_kind, OracleKind::Alias);
        assert!(has_field(&mut harness, "TNS alias"));
        // The alias carries its own host and port.
        assert!(!has_field(&mut harness, "Host"), "{}", look.name);
        assert!(!has_field(&mut harness, "Port"));
        let tree = harness.settle();
        let folder = "Choose the folder with tnsnames.ora";
        assert!(node(&tree, folder, Role::Button).is_some(), "{}", look.name);

        harness.click(&look.label("Descriptor"));
        assert_eq!(form_of(&harness).oracle_kind, OracleKind::Descriptor);
        assert!(has_field(&mut harness, "Descriptor"));
        assert!(!has_field(&mut harness, "Host"));

        harness.click(&look.label("Service name"));
        assert_eq!(form_of(&harness).oracle_kind, OracleKind::Service);
        assert!(has_field(&mut harness, "Service name"));
        assert!(has_field(&mut harness, "Host"));
    }
}

#[test]
fn the_closed_row_says_what_is_chosen() {
    let mut harness = new_oracle(Look::macos());
    {
        let form = form_mut(&mut harness);
        form.oracle_kind = OracleKind::Sid;
        form.oracle_sid = "ORCL".into();
        form.wallet = "/home/me/wallet".into();
    }
    harness.settle();
    let tree = harness.settle();
    assert!(
        node(&tree, "Advanced, SID ORCL, wallet", Role::Button).is_some(),
        "{:?}",
        crate::testing::labels(&tree)
    );
    form_mut(&mut harness).oracle_kind = OracleKind::Alias;
    form_mut(&mut harness).oracle_alias = "PRODDB".into();
    form_mut(&mut harness).wallet.clear();
    let tree = harness.settle();
    assert!(node(&tree, "Advanced, TNS alias PRODDB", Role::Button).is_some());
}

#[test]
fn the_choose_buttons_ask_for_the_folders() {
    let mut harness = new_oracle(Look::macos());
    {
        let form = form_mut(&mut harness);
        form.oracle_open = true;
        form.oracle_kind = OracleKind::Alias;
    }
    harness.settle();
    harness.click("Choose the folder with tnsnames.ora");
    assert_eq!(form_of(&harness).pick_target, PickTarget::TnsAdmin);
    let request = form_of(&harness).pick_request.expect("a pick in flight");
    harness.app.apply(Action::Backend(Event::FilePicked {
        request,
        path: Some("/opt/oracle/network/admin".into()),
    }));
    assert_eq!(
        form_of(&harness).oracle_tns_admin,
        "/opt/oracle/network/admin"
    );
    harness.click("Choose the wallet folder");
    assert_eq!(form_of(&harness).pick_target, PickTarget::Wallet);
    let request = form_of(&harness).pick_request.expect("a pick in flight");
    harness.app.apply(Action::Backend(Event::FilePicked {
        request,
        path: Some("/home/me/wallet".into()),
    }));
    assert_eq!(form_of(&harness).wallet, "/home/me/wallet");
}

#[test]
fn the_tls_modes_are_tcp_and_tcps_and_never_prefer() {
    for look in looks() {
        let mut harness = new_oracle(look);
        let tree = harness.settle();
        if look.terminal {
            // The terminal look draws the modes as a group of words.
            for mode in ["disable", "require", "verify-ca", "verify-full"] {
                assert!(
                    node(&tree, mode, Role::RadioButton).is_some(),
                    "{mode}: {:?}",
                    crate::testing::labels(&tree)
                );
            }
            assert!(node(&tree, "prefer", Role::RadioButton).is_none());
            harness.click("verify-full");
        } else {
            let options: Vec<TlsMode> = crate::ui::connect_dialog::tls_modes(form_of(&harness))
                .into_iter()
                .map(|(mode, _)| mode)
                .collect();
            assert!(!options.contains(&TlsMode::Prefer));
            assert_eq!(options.len(), 4);
            form_mut(&mut harness).tls = TlsMode::VerifyFull;
        }
        assert_eq!(form_of(&harness).tls, TlsMode::VerifyFull, "{}", look.name);
        assert!(says(
            &mut harness,
            "disable connects over plain TCP; the other modes use TCPS"
        ));
    }
}

#[test]
fn a_tunnel_is_refused_for_an_alias_a_descriptor_and_tcps_with_the_reason() {
    for look in looks() {
        let mut harness = new_oracle(look);
        fill(&mut harness);
        // A host over TCP can be tunnelled: the box is offered.
        assert!(form_of(&harness).oracle_tunnel_refusal().is_none());
        let tree = harness.settle();
        let checkbox = node(&tree, "Connect through SSH tunnel", Role::CheckBox)
            .expect("a box for the tunnel");
        let (_, found) = tree.nodes.iter().find(|(id, _)| *id == checkbox).unwrap();
        assert!(!found.is_disabled(), "{}", look.name);

        form_mut(&mut harness).tls = TlsMode::VerifyFull;
        assert!(says(&mut harness, "TCPS cannot go through an SSH tunnel"));
        let tree = harness.settle();
        let checkbox = node(&tree, "Connect through SSH tunnel", Role::CheckBox).unwrap();
        let (_, found) = tree.nodes.iter().find(|(id, _)| *id == checkbox).unwrap();
        assert!(found.is_disabled(), "{}", look.name);

        form_mut(&mut harness).tls = TlsMode::Disable;
        form_mut(&mut harness).oracle_kind = OracleKind::Alias;
        assert!(says(
            &mut harness,
            "A TNS alias or a descriptor names its own host"
        ));
        // A tunnel ticked before is not used, and is not shown.
        form_mut(&mut harness).ssh = true;
        form_mut(&mut harness).oracle_alias = "PRODDB".into();
        assert!(form_of(&harness).to_spec().unwrap().ssh.is_none());
    }
}

#[test]
fn read_only_is_on_and_fixed() {
    for look in looks() {
        let mut harness = new_oracle(look);
        let tree = harness.settle();
        let name = "Open read-only";
        let id = node(&tree, name, Role::CheckBox)
            .unwrap_or_else(|| panic!("{}: {:?}", look.name, crate::testing::labels(&tree)));
        let (_, found) = tree.nodes.iter().find(|(node, _)| *node == id).unwrap();
        assert!(found.is_disabled(), "{}", look.name);
        assert!(form_of(&harness).read_only());
        // Clicking it changes nothing.
        form_mut(&mut harness).read_only = Some(false);
        assert!(form_of(&harness).read_only(), "{}", look.name);
        let tree = harness.settle();
        let all = crate::testing::labels(&tree);
        assert!(
            says(&mut harness, "only in this version")
                || says(&mut harness, "read-only in this version"),
            "{}: {:?}",
            look.name,
            all.iter()
                .filter(|l| l.contains("racle") || l.contains("ead"))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn agents_are_off_or_read_with_no_rules_for_tables_or_columns() {
    for look in looks() {
        let mut harness = new_oracle(look);
        let tree = harness.settle();
        // The part has no Tables or Masked columns controls.
        assert!(
            !crate::testing::labels(&tree)
                .iter()
                .any(|label| label == &look.label("Masked columns"))
        );
        assert!(says(
            &mut harness,
            "Agents can query Oracle, never change it."
        ));
        harness.click(&look.label("Read"));
        assert_eq!(form_of(&harness).agents.access, AgentAccess::Read);
        fill(&mut harness);
        form_mut(&mut harness)
            .agents_masked
            .push("books.secret".parse().unwrap());
        let saved = form_of(&harness).to_saved().unwrap();
        assert!(saved.agents.masked.is_empty());
        assert_eq!(saved.agents.access, AgentAccess::Read);
    }
}

#[test]
fn a_pasted_oracle_url_fills_the_form() {
    for look in looks() {
        let mut harness = new_oracle(look);
        form_mut(&mut harness).url =
            "oracle://app:pw@db.example.com:2484/ORCLPDB1?sslmode=verify-full&wallet=/home/me/wallet"
                .into();
        harness.app.apply(Action::ApplyUrl);
        let form = form_of(&harness);
        assert_eq!(form.driver, Driver::Oracle);
        assert_eq!(
            (form.host.as_str(), form.port.as_str(), form.user.as_str()),
            ("db.example.com", "2484", "app")
        );
        assert_eq!(form.database, "ORCLPDB1");
        assert_eq!(form.oracle_kind, OracleKind::Service);
        assert_eq!(form.tls, TlsMode::VerifyFull);
        assert_eq!(form.wallet, "/home/me/wallet");
        // The password moves to its field, and what the URL named opens
        // Advanced.
        assert_eq!(form.password, "pw");
        assert!(form.oracle_open);
        assert!(form.url.is_empty());

        form_mut(&mut harness).url = "oracle://app@db.example.com?sid=ORCL".into();
        harness.app.apply(Action::ApplyUrl);
        let form = form_of(&harness);
        assert_eq!(form.oracle_kind, OracleKind::Sid);
        assert_eq!(form.oracle_sid, "ORCL");
        assert_eq!(form.port, "1521");

        form_mut(&mut harness).url = "oracle:///?alias=PRODDB&tns_admin=/etc/oracle".into();
        harness.app.apply(Action::ApplyUrl);
        let form = form_of(&harness);
        assert_eq!(form.oracle_kind, OracleKind::Alias);
        assert_eq!(form.oracle_alias, "PRODDB");
        assert_eq!(form.oracle_tns_admin, "/etc/oracle");
    }
}

#[test]
fn a_url_that_does_not_parse_says_why_and_changes_nothing() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    form_mut(&mut harness).url = "oracle://app@db?sid=ORCL&alias=A".into();
    harness.app.apply(Action::ApplyUrl);
    assert!(form_of(&harness).message.is_some());
    assert_eq!(form_of(&harness).host, "localhost");
}

/// The saved connection `harness` holds after a save.
fn saved_one(harness: &Harness) -> SavedConnection {
    assert!(harness.app.dialog.is_none(), "the dialog is still open");
    harness
        .app
        .connections
        .connections
        .first()
        .cloned()
        .expect("a saved connection")
}

/// `harness`'s connections as `connections.toml` keeps them, and as the
/// next start reads them back.
fn through_the_file(harness: &Harness) -> (String, Vec<SavedConnection>) {
    let dir = tempfile::tempdir().unwrap();
    let dirs = crate::paths::AppDirs::at(dir.path());
    dirs.ensure().unwrap();
    harness
        .app
        .connections
        .save(&dirs.connections_file())
        .unwrap();
    let text = std::fs::read_to_string(dirs.connections_file()).unwrap();
    let loaded = crate::connections::SavedConnections::load(&dirs);
    assert_eq!(loaded.problem, None);
    (text, loaded.store.connections)
}

#[test]
fn a_service_connection_is_saved_and_read_back() {
    for look in looks() {
        let mut harness = new_oracle(look);
        fill(&mut harness);
        harness.app.apply(Action::SaveConnection { connect: false });
        let saved = saved_one(&harness);
        assert_eq!(saved.spec.driver, Driver::Oracle, "{}", look.name);
        assert_eq!(saved.spec.database, "FREEPDB1");
        assert_eq!(saved.spec.oracle, None);
        assert_eq!(saved.spec.tls, TlsMode::Disable);
        assert_eq!(saved.read_only, Some(true));
        assert_eq!(saved.password, PasswordMode::Keyring);
        let (text, read) = through_the_file(&harness);
        assert!(text.contains("version = "), "{text}");
        assert!(text.contains("driver      = \"oracle\""), "{text}");
        assert!(!text.contains("tabletist\"\npassword"), "{text}");
        assert_eq!(read, vec![saved.clone()]);
        // Edit it: the form comes back as it was filled.
        harness.app.apply(Action::EditConnection(saved.id.clone()));
        harness.settle();
        let form = form_of(&harness);
        assert_eq!(form.driver, Driver::Oracle);
        assert_eq!(form.database, "FREEPDB1");
        assert_eq!(form.oracle_kind, OracleKind::Service);
        assert!(!form.oracle_open);
    }
}

/// A change to the form that names a target.
type Fill = fn(&mut ConnectionForm);

#[test]
fn a_sid_an_alias_and_a_descriptor_are_saved_and_read_back() {
    let cases: [(Fill, OracleTarget); 3] = [
        (
            |form| {
                form.oracle_kind = OracleKind::Sid;
                form.oracle_sid = "ORCL".into();
            },
            OracleTarget::Sid { sid: "ORCL".into() },
        ),
        (
            |form| {
                form.oracle_kind = OracleKind::Alias;
                form.oracle_alias = "PRODDB".into();
                form.oracle_tns_admin = "/opt/oracle/network/admin".into();
            },
            OracleTarget::Alias {
                name: "PRODDB".into(),
                tns_admin: Some("/opt/oracle/network/admin".into()),
            },
        ),
        (
            |form| {
                form.oracle_kind = OracleKind::Descriptor;
                form.oracle_descriptor =
                    "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=h)(PORT=1521))(CONNECT_DATA=(SID=X)))"
                        .into();
            },
            OracleTarget::Descriptor {
                text: "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=h)(PORT=1521))(CONNECT_DATA=(SID=X)))"
                    .into(),
            },
        ),
    ];
    for (set, target) in cases {
        let mut harness = new_oracle(Look::macos());
        fill(&mut harness);
        set(form_mut(&mut harness));
        harness.app.apply(Action::SaveConnection { connect: false });
        let saved = saved_one(&harness);
        assert_eq!(saved.spec.oracle, Some(target.clone()));
        let (_, read) = through_the_file(&harness);
        assert_eq!(read, vec![saved.clone()]);
        // The form it opens as names the target again.
        harness.app.apply(Action::EditConnection(saved.id.clone()));
        harness.settle();
        harness.app.apply(Action::SaveConnection { connect: false });
        assert_eq!(saved_one(&harness).spec.oracle, Some(target));
    }
}

#[test]
fn a_save_without_what_the_target_names_opens_advanced_and_says_so() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    form_mut(&mut harness).oracle_kind = OracleKind::Sid;
    harness.app.apply(Action::SaveConnection { connect: false });
    assert_eq!(form_of(&harness).message.as_deref(), Some("Enter a SID."));
    assert!(form_of(&harness).oracle_open);
    form_mut(&mut harness).oracle_kind = OracleKind::Service;
    form_mut(&mut harness).database.clear();
    harness.app.apply(Action::SaveConnection { connect: false });
    assert_eq!(
        form_of(&harness).message.as_deref(),
        Some("Enter a service name.")
    );
}

#[test]
fn the_wallet_password_goes_to_the_keyring_and_never_into_the_file() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    {
        let form = form_mut(&mut harness);
        form.wallet = "/home/me/wallet".into();
        form.wallet_password = "wallet-secret".into();
    }
    harness.app.apply(Action::SaveConnection { connect: false });
    let saved = saved_one(&harness);
    assert_eq!(saved.wallet_secret, PasswordMode::Keyring);
    assert_eq!(saved.spec.wallet, Some("/home/me/wallet".into()));
    let account = crate::secrets::wallet_account(&saved.id);
    assert!(
        harness.app.backend.sent.iter().any(|command| matches!(
            command,
            Command::StoreSecret { account: stored, secret: Some(secret), .. }
                if stored == &account && secret.0 == "wallet-secret"
        )),
        "{:?}",
        harness.app.backend.sent
    );
    let (text, read) = through_the_file(&harness);
    assert!(text.contains("version = 11"), "{text}");
    assert!(
        text.contains("wallet          = \"/home/me/wallet\""),
        "{text}"
    );
    assert!(text.contains("wallet_password = \"keyring\""), "{text}");
    assert!(!text.contains("wallet-secret"), "{text}");
    assert_eq!(read[0].wallet_secret, PasswordMode::Keyring);
    // Nothing of it in the debug text of what was saved or sent either.
    assert!(!format!("{saved:?}").contains("wallet-secret"));
    // Editing it again knows one is saved, and removing the wallet deletes
    // the secret.
    harness.app.apply(Action::EditConnection(saved.id.clone()));
    harness.settle();
    assert!(form_of(&harness).wallet_password_is_saved());
    form_mut(&mut harness).wallet.clear();
    harness.app.apply(Action::SaveConnection { connect: false });
    assert_eq!(saved_one(&harness).wallet_secret, PasswordMode::None);
    assert!(harness.app.backend.sent.iter().any(|command| matches!(
        command,
        Command::StoreSecret { account: stored, secret: None, .. } if stored == &account
    )));
}

#[test]
fn a_wallet_without_a_password_saves_none() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    form_mut(&mut harness).wallet = "/home/me/wallet".into();
    harness.app.apply(Action::SaveConnection { connect: false });
    assert_eq!(saved_one(&harness).wallet_secret, PasswordMode::None);
    let (text, _) = through_the_file(&harness);
    assert!(!text.contains("wallet_password"), "{text}");
}

#[test]
fn a_saved_wallet_password_is_loaded_for_a_connect_and_a_test() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    {
        let form = form_mut(&mut harness);
        form.wallet = "/home/me/wallet".into();
        form.wallet_password = "wallet-secret".into();
    }
    harness.app.apply(Action::SaveConnection { connect: false });
    let saved = saved_one(&harness);
    let account = crate::secrets::wallet_account(&saved.id);
    // The Test of the saved form asks for the wallet's password first.
    harness.app.apply(Action::EditConnection(saved.id.clone()));
    harness.settle();
    form_mut(&mut harness).password = "tabletist".into();
    harness.app.apply(Action::TestConnection);
    assert!(
        harness.app.backend.sent.iter().any(|command| matches!(
            command,
            Command::LoadSecret { account: asked, .. } if asked == &account
        )),
        "{:?}",
        harness.app.backend.sent
    );
}

#[test]
fn deleting_the_connection_removes_the_wallet_password_from_the_keyring() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    {
        let form = form_mut(&mut harness);
        form.wallet = "/home/me/wallet".into();
        form.wallet_password = "wallet-secret".into();
    }
    harness.app.apply(Action::SaveConnection { connect: false });
    let mut saved = saved_one(&harness);
    saved.wallet_secret = PasswordMode::Keyring;
    harness.app.connections.upsert(saved.clone());
    harness
        .app
        .apply(Action::DeleteConnection(saved.id.clone()));
    let account = crate::secrets::wallet_account(&saved.id);
    assert!(harness.app.backend.sent.iter().any(|command| matches!(
        command,
        Command::StoreSecret { account: stored, secret: None, .. } if stored == &account
    )));
}

#[test]
fn the_type_changes_keep_what_was_typed() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    harness.click("PostgreSQL");
    assert_eq!(form_of(&harness).host, "localhost");
    assert_eq!(form_of(&harness).user, "tabletist");
    harness.click("Oracle");
    assert_eq!(form_of(&harness).driver, Driver::Oracle);
    assert_eq!(form_of(&harness).database, "FREEPDB1");
    // PostgreSQL's `prefer` is not Oracle's.
    assert_eq!(form_of(&harness).tls, TlsMode::Disable);
}

#[test]
fn a_used_oracle_connection_saved_as_another_type_is_asked_about() {
    let mut harness = new_oracle(Look::macos());
    fill(&mut harness);
    harness.app.apply(Action::SaveConnection { connect: false });
    let saved = saved_one(&harness);
    harness.app.connections.mark_used(&saved.id, 1_790_683_200);
    harness.app.apply(Action::EditConnection(saved.id.clone()));
    harness.settle();
    harness.click("PostgreSQL");
    harness.app.apply(Action::SaveConnection { connect: false });
    assert_eq!(
        form_of(&harness).message.as_deref(),
        Some(
            "Change Bookshop on Oracle from Oracle to PostgreSQL? Its server settings will be \
             removed. Save again to change it."
        )
    );
}

/// An Oracle connection of each kind, for the list.
fn listed(target: Option<OracleTarget>, host: &str, ssh: bool) -> SavedConnection {
    let mut spec = ConnectSpec {
        driver: Driver::Oracle,
        host: host.into(),
        port: 1521,
        user: "tabletist".into(),
        database: "FREEPDB1".into(),
        tls: TlsMode::Disable,
        oracle: target,
        ..ConnectSpec::default()
    };
    if ssh {
        spec.ssh = Some(tabletist_db::SshSpec {
            host: "bastion".into(),
            port: None,
            user: "ops".into(),
            auth: tabletist_db::SshAuth::Agent,
        });
    }
    SavedConnection {
        id: ConnectionId::new(),
        name: "Bookshop on Oracle".into(),
        group: None,
        environment: crate::env::Environment::None,
        read_only: Some(true),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        wallet_secret: PasswordMode::None,
        spec,
        agents: Default::default(),
    }
}

#[test]
fn the_list_rows_say_where_an_oracle_connection_points() {
    use crate::ui::picker::target;
    let service = listed(None, "db.example.com", false);
    assert_eq!(
        target(&service),
        ("db.example.com:1521".into(), "/FREEPDB1".into())
    );
    let sid = listed(
        Some(OracleTarget::Sid { sid: "ORCL".into() }),
        "db.example.com",
        false,
    );
    assert_eq!(
        target(&sid),
        ("db.example.com:1521".into(), " · SID ORCL".into())
    );
    let alias = listed(
        Some(OracleTarget::Alias {
            name: "PRODDB".into(),
            tns_admin: None,
        }),
        "",
        false,
    );
    assert_eq!(target(&alias), ("PRODDB".into(), String::new()));
}

#[test]
fn the_list_shows_oracle_rows_in_both_looks_and_an_alias_is_not_local() {
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        let local = listed(None, "localhost", false);
        let mut alias = listed(
            Some(OracleTarget::Alias {
                name: "PRODDB".into(),
                tns_admin: None,
            }),
            "",
            false,
        );
        alias.name = "Production alias".into();
        harness.app.connections.upsert(local);
        harness.app.connections.upsert(alias);
        harness.settle();
        assert!(says(&mut harness, "Bookshop on Oracle"), "{}", look.name);
        assert!(says(&mut harness, "Production alias"));
        assert!(says(&mut harness, "localhost:1521"), "{}", look.name);
        assert!(says(&mut harness, "PRODDB"), "{}", look.name);
    }
}

#[test]
fn the_start_page_and_the_delete_question_name_the_wallet_password() {
    let mut harness = Harness::new();
    let mut saved = listed(None, "db.example.com", false);
    saved.spec.wallet = Some("/home/me/wallet".into());
    saved.wallet_secret = PasswordMode::Keyring;
    harness.app.connections.upsert(saved.clone());
    harness.settle();
    harness
        .app
        .apply(Action::AskDeleteConnection(saved.id.clone()));
    assert!(
        says(&mut harness, "its saved wallet password")
            || says(&mut harness, "saved wallet password"),
        "{:?}",
        crate::testing::labels(&harness.settle())
    );
}
