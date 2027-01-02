//! Whether a new connection's form holds anything of the person's.

use super::ConnectionForm;
use crate::connections::PasswordMode;

impl ConnectionForm {
    /// Why a form that holds something is not started anew from an item.
    pub const HOLDS_EDITS: crate::i18n::Msgid = crate::i18n::msgid(
        "This form has details you entered, which were kept. Save or cancel it, then start a new \
         connection from 1Password.",
    );

    /// Whether the person entered or chose anything here that would be lost
    /// with the form. The Type alone is nothing: whatever starts the form
    /// anew says its own. A saved connection's form always holds something.
    pub fn is_edited(&self) -> bool {
        let fresh = Self::default();
        // Every field named: one added to the form does not compile here
        // until it is decided whether it is the person's.
        let Self {
            editing,
            driver,
            port,
            password_mode,
            // Theirs.
            name,
            group,
            group_typed,
            environment,
            read_only,
            agents_tables,
            agents_masked,
            agents_column_typed,
            agents_table_typed,
            proposals,
            programs_keys,
            agents_rows,
            agents_timeout,
            sqlite_path,
            bigquery_key,
            host,
            user,
            password,
            database,
            tls,
            ca_file,
            saved_command: _,
            saved_onepassword: _,
            password_command,
            onepassword_account,
            onepassword_reference,
            url,
            ssh,
            ssh_host,
            ssh_port,
            ssh_user,
            ssh_auth,
            ssh_key_file,
            ssh_secret,
            ssh_secret_mode,
            redis_database,
            redis_tls,
            redis_cert,
            redis_key,
            redis_verify_host,
            redis_separator,
            redis_page,
            redis_pattern,
            redis_key_limit,
            files_folder,
            files_list,
            files_add,
            files_csv,
            files_attach,
            agents_chosen,
            // What the form shows, asks for or was told.
            focus_group: _,
            group_choices: _,
            joinable: _,
            agents_left_out: _,
            production_read_only: _,
            agents: _,
            agents_opened: _,
            agents_tables_opened: _,
            agents_masked_opened: _,
            agents_column_error: _,
            agents_column_focus: _,
            agents_column_pick: _,
            agents_table_error: _,
            agents_table_focus: _,
            agents_loaded: _,
            agents_table_pick: _,
            show_agents: _,
            focus_name: _,
            access: _,
            picker: _,
            focus_browse: _,
            onepassword_manual: _,
            onepassword_selection: _,
            focus_from: _,
            access_with: _,
            has_saved_password: _,
            saved_spec: _,
            url_mode: _,
            message: _,
            test: _,
            test_started: _,
            test_took: _,
            pick_request: _,
            pick_target: _,
            has_saved_ssh_secret: _,
            saved_ssh_auth: _,
            ssh_hosts: _,
            ssh_hosts_request: _,
            redis_browsing_open: _,
            redis_probe: _,
            files_kind: _,
            files_cursor: _,
            files_names: _,
            files_listing: _,
            files_names_closed: _,
            files_to_folder: _,
            files_to_add: _,
            files_found: _,
            files_tested: _,
            files_check: _,
            csv_open: _,
            join_open: _,
            files_downloading: _,
            agents_open: _,
            retype_asked: _,
            test_spec: _,
            test_secrets: _,
            test_password_from: _,
            test_waiting: _,
            tested_with: _,
        } = self;
        // Both follow the Type until they are chosen.
        let port = port.trim();
        let port_typed = !port.is_empty() && port != driver.default_port().to_string();
        let source_chosen = match password_mode {
            PasswordMode::None | PasswordMode::Keyring => false,
            PasswordMode::Ask | PasswordMode::Command | PasswordMode::OnePassword => true,
        };
        editing.is_some()
            || port_typed
            || source_chosen
            || *name != fresh.name
            || *group != fresh.group
            || *group_typed != fresh.group_typed
            || *environment != fresh.environment
            || *read_only != fresh.read_only
            || *agents_tables != fresh.agents_tables
            || *agents_masked != fresh.agents_masked
            || *agents_column_typed != fresh.agents_column_typed
            || *agents_table_typed != fresh.agents_table_typed
            || *proposals != fresh.proposals
            || *programs_keys != fresh.programs_keys
            || *agents_rows != fresh.agents_rows
            || *agents_timeout != fresh.agents_timeout
            || *sqlite_path != fresh.sqlite_path
            || *bigquery_key != fresh.bigquery_key
            || *host != fresh.host
            || *user != fresh.user
            || *password != fresh.password
            || *database != fresh.database
            || *tls != fresh.tls
            || *ca_file != fresh.ca_file
            || *password_command != fresh.password_command
            || *onepassword_account != fresh.onepassword_account
            || *onepassword_reference != fresh.onepassword_reference
            || *url != fresh.url
            || *ssh != fresh.ssh
            || *ssh_host != fresh.ssh_host
            || *ssh_port != fresh.ssh_port
            || *ssh_user != fresh.ssh_user
            || *ssh_auth != fresh.ssh_auth
            || *ssh_key_file != fresh.ssh_key_file
            || *ssh_secret != fresh.ssh_secret
            || *ssh_secret_mode != fresh.ssh_secret_mode
            || *redis_database != fresh.redis_database
            || *redis_tls != fresh.redis_tls
            || *redis_cert != fresh.redis_cert
            || *redis_key != fresh.redis_key
            || *redis_verify_host != fresh.redis_verify_host
            || *redis_separator != fresh.redis_separator
            || *redis_page != fresh.redis_page
            || *redis_pattern != fresh.redis_pattern
            || *redis_key_limit != fresh.redis_key_limit
            || *files_folder != fresh.files_folder
            || *files_list != fresh.files_list
            || *files_add != fresh.files_add
            || *files_csv != fresh.files_csv
            || *files_attach != fresh.files_attach
            || *agents_chosen != fresh.agents_chosen
    }
}

#[cfg(test)]
mod tests {
    use tabletist_db::Driver;

    use super::*;

    #[test]
    fn a_new_form_of_any_type_holds_nothing() {
        for driver in [
            Driver::Sqlite,
            Driver::Postgres,
            Driver::MySql,
            Driver::BigQuery,
            Driver::Redis,
            Driver::Files,
        ] {
            let mut form = ConnectionForm::default();
            form.retype(driver);
            form.port = driver.default_port().to_string();
            form.password_mode = PasswordMode::Keyring;
            form.message = Some("said".into());
            form.url_mode = true;
            form.follow_agents_default();
            assert!(!form.is_edited(), "{driver:?}");
        }
    }

    #[test]
    fn whatever_the_person_entered_is_theirs() {
        let edits: [fn(&mut ConnectionForm); 14] = [
            |form| form.name = "Bookshop".into(),
            |form| form.host = "db.example.com".into(),
            |form| form.port = "6543".into(),
            |form| form.user = "reader".into(),
            |form| form.database = "bookshop".into(),
            |form| form.password = "typed".into(),
            |form| form.password_mode = PasswordMode::Ask,
            |form| form.url = "postgres://db.example.com".into(),
            |form| form.ssh = true,
            |form| form.sqlite_path = "/tmp/shop.db".into(),
            |form| form.read_only = Some(true),
            |form| form.agents_chosen = true,
            |form| form.files_list.push("orders.csv".into()),
            |form| form.group = Some("Work".into()),
        ];
        for (at, edit) in edits.into_iter().enumerate() {
            let mut form = ConnectionForm::default();
            edit(&mut form);
            assert!(form.is_edited(), "{at}");
        }
    }
}
