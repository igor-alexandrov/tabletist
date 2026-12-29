//! The saved connections a Files connection's session attaches: what the
//! app sends with a Connect or a Test, and their secrets, which only the
//! backend reads, from the keyring or a password command, as the session
//! opens. No password
//! comes from the app, or goes into the spec, the log or History.

use tabletist_db::files::{Attach, Attaching};
use tabletist_db::{ConnectSpec, Error, Secrets};

use crate::connections::{ConnectionId, PasswordMode, SavedConnections};
use crate::env::Environment;
use crate::model::SecretKind;
use crate::secrets::{Keyring, password_account, ssh_account};

/// A saved connection to attach: the name SQL calls it by, and the
/// saved connection as it is now, `None` when it was deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct AttachTo {
    pub name: String,
    pub saved: Option<AttachSaved>,
}

/// What a saved connection to attach is: how it is reached, where its
/// secrets are kept, and its environment, whose badge the sidebar shows on
/// its schema.
#[derive(Debug, Clone, PartialEq)]
pub struct AttachSaved {
    pub id: ConnectionId,
    pub environment: Environment,
    pub spec: ConnectSpec,
    pub password: PasswordMode,
    pub ssh_secret: PasswordMode,
    /// The command that prints the password, for `PasswordMode::Command`.
    pub password_command: Vec<String>,
}

impl AttachTo {
    /// What `attach` names, among the saved `connections`.
    pub fn of(attach: &[Attach], connections: &SavedConnections) -> Vec<Self> {
        attach
            .iter()
            .map(|each| Self {
                name: each.name.clone(),
                saved: connections
                    .get(&ConnectionId(each.connection.clone()))
                    .map(|saved| AttachSaved {
                        id: saved.id.clone(),
                        environment: saved.environment,
                        spec: saved.spec.clone(),
                        password: saved.password,
                        ssh_secret: saved.ssh_secret,
                        password_command: saved.password_command.clone(),
                    }),
            })
            .collect()
    }
}

/// Each of `attach` with its secrets, read from `keyring` now: why one
/// cannot be attached, where one cannot.
pub(super) async fn attaching(
    attach: Vec<AttachTo>,
    keyring: &Keyring,
) -> Result<Vec<Attaching>, Error> {
    read(attach, keyring, false).await
}

/// [`attaching`] for an agent's session: the keyring is read quietly,
/// never with a prompt to unlock it, which an agent's call could fish for
/// the person's password with.
pub(super) async fn attaching_quietly(
    attach: Vec<AttachTo>,
    keyring: &Keyring,
) -> Result<Vec<Attaching>, Error> {
    read(attach, keyring, true).await
}

async fn read(
    attach: Vec<AttachTo>,
    keyring: &Keyring,
    quietly: bool,
) -> Result<Vec<Attaching>, Error> {
    let mut each = Vec::with_capacity(attach.len());
    for to in attach {
        let name = to.name;
        let cannot = |why: &str| Error::Connect(format!("Can't attach {name}: {why}"));
        let Some(saved) = to.saved else {
            return Err(cannot("its saved connection was deleted"));
        };
        let mut secrets = Secrets::default();
        // A file is opened here, whatever tunnel its spec still names.
        let ssh = match saved.spec.driver {
            tabletist_db::Driver::Postgres | tabletist_db::Driver::MySql => {
                SecretKind::for_ssh(&saved.spec)
            }
            tabletist_db::Driver::Sqlite
            | tabletist_db::Driver::BigQuery
            | tabletist_db::Driver::Files
            | tabletist_db::Driver::Redis
            | tabletist_db::Driver::ClickHouse => None,
        };
        let needed = [
            (
                Some(SecretKind::Database),
                saved.password,
                password_account(&saved.id),
            ),
            (
                ssh,
                match ssh {
                    Some(_) => saved.ssh_secret,
                    None => PasswordMode::None,
                },
                ssh_account(&saved.id),
            ),
        ];
        for (kind, mode, account) in needed {
            let Some(kind) = kind else {
                continue;
            };
            match mode {
                PasswordMode::None => {}
                PasswordMode::Ask => {
                    return Err(cannot("its password is asked for on every connect"));
                }
                PasswordMode::Keyring => match read_one(keyring, &account, quietly).await {
                    Ok(Some(secret)) => *kind.slot(&mut secrets) = Some(secret),
                    Ok(None) => return Err(cannot("the keyring has no password for it")),
                    Err(error) => return Err(cannot(&error.to_string())),
                },
                // Run again for each session it is attached to, as for
                // its own.
                PasswordMode::Command => {
                    match crate::password_command::run(&saved.password_command).await {
                        Ok(secret) => *kind.slot(&mut secrets) = Some(secret),
                        // An agent's open logs why: without the command's
                        // stderr, which may name the person's account.
                        Err(failure) if quietly => return Err(cannot(&failure.reason())),
                        Err(failure) => return Err(cannot(&failure.to_string())),
                    }
                }
            }
        }
        each.push(Attaching {
            name,
            spec: saved.spec,
            secrets,
        });
    }
    Ok(each)
}

async fn read_one(
    keyring: &Keyring,
    account: &str,
    quietly: bool,
) -> Result<Option<String>, crate::secrets::SecretError> {
    match quietly {
        true => keyring.read_quietly(account).wait().await,
        false => keyring.read(account).wait().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(name: &str, spec: ConnectSpec, password: PasswordMode) -> AttachTo {
        AttachTo {
            name: name.into(),
            saved: Some(AttachSaved {
                id: ConnectionId(format!("id-{name}")),
                environment: Environment::Dev,
                spec,
                password,
                ssh_secret: PasswordMode::None,
                password_command: Vec::new(),
            }),
        }
    }

    fn postgres() -> ConnectSpec {
        ConnectSpec {
            user: "reader".into(),
            database: "bookshop".into(),
            ..ConnectSpec::default()
        }
    }

    #[tokio::test]
    async fn a_password_is_read_from_the_keyring_as_it_is_attached() {
        let keyring = Keyring::memory();
        keyring
            .write(
                &password_account(&ConnectionId("id-shop".into())),
                crate::secrets::SecretString("s3cret".into()),
            )
            .wait()
            .await
            .unwrap();
        let each = attaching(
            vec![
                to("shop", postgres(), PasswordMode::Keyring),
                to(
                    "lite",
                    ConnectSpec::sqlite("/data/bookshop.db"),
                    PasswordMode::None,
                ),
            ],
            &keyring,
        )
        .await
        .unwrap();
        assert_eq!(each[0].name, "shop");
        assert_eq!(each[0].secrets.password.as_deref(), Some("s3cret"));
        assert_eq!(each[1].secrets, Secrets::default());
    }

    /// An agent's session reads the same password, without a prompt.
    #[tokio::test]
    async fn an_agent_s_read_is_quiet_and_reads_the_same() {
        let keyring = Keyring::memory();
        keyring
            .write(
                &password_account(&ConnectionId("id-shop".into())),
                crate::secrets::SecretString("s3cret".into()),
            )
            .wait()
            .await
            .unwrap();
        let each = attaching_quietly(
            vec![to("shop", postgres(), PasswordMode::Keyring)],
            &keyring,
        )
        .await
        .unwrap();
        assert_eq!(each[0].secrets.password.as_deref(), Some("s3cret"));
    }

    /// A file needs no SSH secret, whatever tunnel its spec still names.
    #[tokio::test]
    async fn a_file_reads_no_ssh_secret() {
        let mut spec = ConnectSpec::sqlite("/data/bookshop.db");
        spec.ssh = Some(tabletist_db::SshSpec {
            host: "bastion".into(),
            port: None,
            user: "reader".into(),
            auth: tabletist_db::SshAuth::Password,
        });
        let mut file = to("lite", spec, PasswordMode::None);
        if let Some(saved) = &mut file.saved {
            saved.ssh_secret = PasswordMode::Keyring;
        }
        let each = attaching(vec![file], &Keyring::memory()).await.unwrap();
        assert_eq!(each[0].secrets, Secrets::default());
    }

    /// A password a command prints is fetched as the connection is
    /// attached, each time, and a command that fails says why.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_password_command_is_run_as_it_is_attached() {
        let keyring = Keyring::memory();
        let with = |script: &str| {
            let mut attach = to("shop", postgres(), PasswordMode::Command);
            if let Some(saved) = &mut attach.saved {
                saved.password_command = vec!["sh".into(), "-c".into(), script.into()];
            }
            attach
        };
        let each = attaching(vec![with("echo t0ken")], &keyring).await.unwrap();
        assert_eq!(each[0].secrets.password.as_deref(), Some("t0ken"));
        let Err(error) = attaching(vec![with("exit 2")], &keyring).await else {
            panic!("it was attached");
        };
        assert_eq!(
            error.to_string(),
            "could not connect: Can't attach shop: the password command ended with exit status 2"
        );
    }

    /// An agent's attach says why its command failed without the
    /// command's stderr, which goes to the app's log from there.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_agents_attach_leaves_the_commands_stderr_out() {
        let mut attach = to("shop", postgres(), PasswordMode::Command);
        if let Some(saved) = &mut attach.saved {
            saved.password_command = vec![
                "sh".into(),
                "-c".into(),
                "echo 'ada@example.com' >&2; exit 2".into(),
            ];
        }
        let Err(error) = attaching_quietly(vec![attach], &Keyring::memory()).await else {
            panic!("it was attached");
        };
        assert_eq!(
            error.to_string(),
            "could not connect: Can't attach shop: the password command ended with exit status 2"
        );
    }

    #[tokio::test]
    async fn one_that_cannot_be_attached_says_why() {
        let keyring = Keyring::memory();
        let why = |attach: AttachTo| {
            let keyring = keyring.clone();
            async move {
                match attaching(vec![attach], &keyring).await {
                    Err(error) => error.to_string(),
                    Ok(_) => panic!("it was attached"),
                }
            }
        };
        assert!(
            why(to("shop", postgres(), PasswordMode::Keyring))
                .await
                .contains("Can't attach shop: the keyring has no password for it")
        );
        assert!(
            why(to("shop", postgres(), PasswordMode::Ask))
                .await
                .contains("Can't attach shop: its password is asked for on every connect")
        );
        assert!(
            why(AttachTo {
                name: "shop".into(),
                saved: None,
            })
            .await
            .contains("Can't attach shop: its saved connection was deleted")
        );
    }
}
