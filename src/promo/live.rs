//! The app's backend, answered by real sessions: each Connect opens one of
//! its own, from the spec and the attachments the app sends, a SQLite file
//! or the Bookshop's exports with what they attach. Every SQLite session
//! is `query_only`, a Files session is read-only and attaches read-only:
//! nothing is written, saved or stored. A Files connection's Test is
//! answered as the backend answers it. The query history is kept in
//! memory.
//!
//! A save is answered only where the scenario says what someone else
//! changed meanwhile, by [`Server`]: with the rows the change touched,
//! changed on the server. Elsewhere it stops the run. The file itself is
//! never written.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::Path;

use tabletist_db::files::Attaching;
use tabletist_db::{Access, ConnectSpec, Connection, Driver, HostKeys, Secrets, StopFlag};

use super::server::Server;

use crate::backend::attach::AttachTo;
use crate::backend::{Command, Event, HistoryCommand, HistoryEvent, RequestId, SessionId};
use crate::connections::ConnectionId;
use crate::history::Entry;
use crate::model::Action;
use crate::testing::Harness;

/// The session the last Connect opened, with the id the app gave it, how
/// many of the app's commands it answered, the statements the history
/// was given, oldest first, and the server a save is answered from.
pub struct Live {
    runtime: tokio::runtime::Runtime,
    /// None until a Connect opens one: the video may start at the
    /// Connections list, nothing connected. A command for any other
    /// session is one the runner closed, and stops the run.
    connection: Option<(SessionId, Connection)>,
    /// Why the last Connect did not open, for the runner's errors.
    refused: Option<String>,
    /// The login of each saved connection a session may attach, which
    /// only the session is given: the app's saved connection keeps none.
    logins: HashMap<ConnectionId, Secrets>,
    answered: usize,
    history: Vec<Entry>,
    /// The copy of the file with what changed meanwhile: None where the
    /// scenario says nothing changed, and no save is answered.
    server: Option<Server>,
}

impl Live {
    /// Nothing connected yet: each Connect opens its own session, with
    /// `logins` for the saved connections it attaches.
    pub fn new(logins: HashMap<ConnectionId, Secrets>) -> Self {
        Self {
            runtime: runtime(),
            connection: None,
            refused: None,
            logins,
            answered: 0,
            history: Vec::new(),
            server: None,
        }
    }

    /// Answers each save from a copy of the file at `path`, written to
    /// `copy`, with `sql` run on it: see [`Server::stage`].
    pub fn meanwhile(&mut self, path: &Path, copy: &Path, sql: &str) -> Result<(), String> {
        self.server = Some(Server::stage(&self.runtime, path, copy, sql)?);
        Ok(())
    }

    /// The session's access, None where nothing is connected.
    pub fn access(&self) -> Option<Access> {
        self.connection
            .as_ref()
            .map(|(_, connection)| connection.access())
    }

    /// Why the last Connect did not open, None where it did.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// Answers every command the app sent since the last call, and those
    /// the answers make it send, each with its events in order. A save
    /// that the server would not answer with a conflict stops it, as does
    /// a save where the scenario says nothing changed meanwhile, a command
    /// a session answers sent before one is open or to one the runner
    /// closed, or a saved connection to attach that is gone: what it
    /// would answer, the runner cannot.
    pub fn pump(&mut self, harness: &mut Harness) -> Result<(), String> {
        while let Some(command) = harness.app.backend.sent.get(self.answered) {
            self.answered += 1;
            for event in self.answer(command)? {
                harness.app.apply(Action::Backend(event));
            }
        }
        Ok(())
    }

    /// The events that answer `command`, in the order the backend sends
    /// them.
    fn answer(&mut self, command: &Command) -> Result<Vec<Event>, String> {
        Ok(match command {
            Command::Connect {
                session,
                request,
                spec,
                secrets,
                access,
                attach,
                ..
            } => {
                // A Files session opens read-only whatever is asked, so
                // the app's ask is checked here: the dialog saves a new
                // Files connection read-only, and a Connect that asks to
                // write is a regression to stop at, not to film.
                let files = match spec.driver {
                    Driver::Files => true,
                    Driver::Sqlite
                    | Driver::Postgres
                    | Driver::MySql
                    | Driver::BigQuery
                    | Driver::Redis
                    | Driver::ClickHouse => false,
                };
                if files && *access != Access::ReadOnly {
                    return Err(format!(
                        "the app asked for a {access:?} Files session: a new Files connection is read-only"
                    ));
                }
                let attaching = attaching_of(attach, &self.logins)?;
                // One session at a time: the one before is closed first,
                // so that its files are let go.
                if let Some((_, earlier)) = self.connection.take() {
                    let _ = self.runtime.block_on(earlier.close());
                }
                match self.runtime.block_on(open(spec, secrets, &attaching)) {
                    Ok(connection) => {
                        let driver = connection.driver();
                        self.connection = Some((*session, connection));
                        self.refused = None;
                        vec![Event::Connected {
                            session: *session,
                            request: *request,
                            driver,
                            encrypted: false,
                            access: *access,
                        }]
                    }
                    Err(error) => {
                        self.refused = Some(error.to_string());
                        vec![Event::ConnectFailed {
                            session: *session,
                            request: *request,
                            error,
                        }]
                    }
                }
            }
            // A Files connection's Test as the backend answers it; any
            // other is said to connect.
            Command::Test {
                request,
                spec,
                attach,
                ..
            } => match spec.driver {
                Driver::Files => test_files(
                    &self.runtime,
                    *request,
                    spec,
                    &attaching_of(attach, &self.logins)?,
                ),
                Driver::Sqlite
                | Driver::Postgres
                | Driver::MySql
                | Driver::BigQuery
                | Driver::Redis
                | Driver::ClickHouse => {
                    vec![Event::Tested {
                        request: *request,
                        result: Ok(None),
                    }]
                }
            },
            Command::ListSchemas { session, request } => vec![Event::Schemas {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.list_schemas()),
            }],
            Command::ListObjects {
                session,
                request,
                schema,
            } => vec![Event::Objects {
                session: *session,
                request: *request,
                schema: schema.clone(),
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.list_objects(schema)),
            }],
            // Answered as the backend answers it: the schemas, then the
            // objects.
            Command::ListTree {
                session,
                schemas,
                objects,
                schema,
            } => {
                let (listed, tables) = self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.list_tree(schema));
                vec![
                    Event::Schemas {
                        session: *session,
                        request: *schemas,
                        result: listed,
                    },
                    Event::Objects {
                        session: *session,
                        request: *objects,
                        schema: schema.clone(),
                        result: tables,
                    },
                ]
            }
            Command::Describe {
                session,
                request,
                object,
            } => vec![Event::Structure {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.describe(object)),
            }],
            Command::FetchRows {
                session,
                request,
                query,
            } => vec![Event::Rows {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.fetch_rows(query)),
            }],
            // Answered as the backend answers it: rows, then the
            // structure.
            Command::Open {
                session,
                structure,
                rows,
                object,
                query,
            } => {
                let (described, page) =
                    self.runtime
                        .block_on(opened(&self.connection, *session, command)?.open(
                            object,
                            query,
                            &StopFlag::new(),
                        ));
                vec![
                    Event::Rows {
                        session: *session,
                        request: *rows,
                        result: page,
                    },
                    Event::Structure {
                        session: *session,
                        request: *structure,
                        result: described,
                    },
                ]
            }
            Command::CountRows {
                session,
                request,
                query,
            } => vec![Event::Count {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.count_rows(query)),
            }],
            Command::CountUpTo {
                session,
                request,
                query,
                most,
                ..
            } => vec![Event::CountedUpTo {
                session: *session,
                request: *request,
                result: self.runtime.block_on(
                    opened(&self.connection, *session, command)?.count_up_to(query, *most),
                ),
            }],
            Command::Lookup {
                session,
                request,
                lookup,
            } => vec![Event::Lookup {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.lookup(lookup)),
            }],
            Command::ReadDdl {
                session,
                request,
                object,
            } => vec![Event::Ddl {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.ddl(object)),
            }],
            // The zone database is read here, as the backend does.
            Command::SessionZone { session, request } => vec![Event::SessionZone {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.session_zone())
                    .map(|named| named.as_deref().and_then(crate::zones::session)),
            }],
            Command::ListDatabases { session, request } => vec![Event::Databases {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.list_databases()),
            }],
            Command::ServerVersion { session, request } => vec![Event::ServerVersion {
                session: *session,
                request: *request,
                result: self
                    .runtime
                    .block_on(opened(&self.connection, *session, command)?.server_version()),
            }],
            Command::RunSql {
                session,
                request,
                statements,
                limit,
                mode,
                ..
            } => vec![Event::SqlRan {
                session: *session,
                request: *request,
                result: self.runtime.block_on(
                    opened(&self.connection, *session, command)?.run_script(
                        statements,
                        *limit,
                        *mode,
                        &StopFlag::new(),
                    ),
                ),
                cancel: None,
            }],
            Command::Write {
                session,
                request,
                changes,
            } => {
                opened(&self.connection, *session, command)?;
                match &self.server {
                    None => {
                        return Err("the app saved, and a promo answers a save only where the \
                             scenario says what changed meanwhile"
                            .into());
                    }
                    Some(server) => vec![Event::Written {
                        session: *session,
                        request: *request,
                        result: Ok(server.answer(&self.runtime, changes)?),
                    }],
                }
            }
            // No names, as for a folder that cannot be read: a folder on
            // this machine is never read into a video. The answer lets the
            // float ask again for the line as it is then.
            Command::ListFolder { asked, typed, .. } => vec![Event::FolderListed {
                asked: *asked,
                typed: typed.clone(),
                names: Vec::new(),
            }],
            Command::History(HistoryCommand::Append { entry, .. }) => {
                self.history.push(entry.as_ref().clone());
                Vec::new()
            }
            Command::History(HistoryCommand::Load {
                connection,
                keep,
                asked,
                ..
            }) => vec![Event::History(HistoryEvent::Loaded {
                asked: *asked,
                result: Ok(super::history::newest(&self.history, connection, *keep)),
            })],
            // A Test's checks ran to their end as it was answered: none is
            // left to stop. Nothing is written, saved, stored, watched,
            // exported, revealed, notified or closed here. The promo's
            // scenes are of a SQL database: no Redis.
            Command::StopCheck { .. }
            | Command::TestAccess { .. }
            | Command::Browse { .. }
            | Command::DescribeResultTable { .. }
            | Command::Ask { .. }
            | Command::Preview { .. }
            | Command::Redis { .. }
            | Command::Close { .. }
            | Command::Cancel { .. }
            | Command::Export(_)
            | Command::CancelExport(_)
            | Command::Reveal { .. }
            | Command::OpenPrivacySettings
            | Command::Notify { .. }
            | Command::LoadSecret { .. }
            | Command::StoreSecret { .. }
            | Command::Save { .. }
            | Command::WatchSettings { .. }
            | Command::LoadZones
            | Command::FollowColorScheme
            | Command::EditSettingsFile { .. }
            | Command::RevealSettingsFile { .. }
            | Command::OpenKeysList { .. }
            | Command::ReadTheme { .. }
            | Command::ReadFont { .. }
            | Command::ListFonts
            | Command::Flush { .. }
            | Command::Agents(_)
            | Command::Updates(_)
            | Command::Assistant(_)
            | Command::Stored(_)
            | Command::Library(_)
            | Command::History(
                HistoryCommand::Clear { .. }
                | HistoryCommand::Trim { .. }
                | HistoryCommand::Held { .. },
            ) => Vec::new(),
        })
    }
}

/// The session open now, which `command` asks of `session`, or the error
/// that it came before any was open, or to a session the runner closed:
/// the one open now would answer what another was asked.
fn opened<'a>(
    connection: &'a Option<(SessionId, Connection)>,
    session: SessionId,
    command: &Command,
) -> Result<&'a Connection, String> {
    match connection {
        None => Err(format!("the app asked {command:?} before it connected")),
        Some((open, connection)) if *open == session => Ok(connection),
        Some(_) => Err(format!(
            "the app asked {command:?} of a session the runner closed"
        )),
    }
}

/// What `spec` names, opened read-only with `attaching` attached, as a
/// Connect opens it: a Files connection never writes, nor what it
/// attaches.
async fn open(
    spec: &ConnectSpec,
    secrets: &Secrets,
    attaching: &[Attaching],
) -> tabletist_db::Result<Connection> {
    match spec.driver {
        Driver::Files => {
            Connection::connect_files(
                spec,
                attaching,
                &HostKeys::default(),
                Access::ReadOnly,
                None,
            )
            .await
        }
        Driver::Sqlite
        | Driver::Postgres
        | Driver::MySql
        | Driver::BigQuery
        | Driver::Redis
        | Driver::ClickHouse => Connection::connect(spec, secrets).await,
    }
}

/// Each of `attach` with its login from `logins`, as the backend reads it
/// from the keyring. One whose saved connection is gone stops the run:
/// the scenario saved every connection the dialog may attach.
fn attaching_of(
    attach: &[AttachTo],
    logins: &HashMap<ConnectionId, Secrets>,
) -> Result<Vec<Attaching>, String> {
    attach
        .iter()
        .map(|to| match &to.saved {
            Some(saved) => Ok(Attaching {
                name: to.name.clone(),
                spec: saved.spec.clone(),
                secrets: logins.get(&saved.id).cloned().unwrap_or_default(),
            }),
            None => Err(format!(
                "the app attaches {}, whose saved connection is gone",
                to.name
            )),
        })
        .collect()
}

/// A Files connection's Test, as the backend answers it: what it read of
/// every file, then each file checked to its end, one at a time.
fn test_files(
    runtime: &tokio::runtime::Runtime,
    request: RequestId,
    spec: &ConnectSpec,
    attaching: &[Attaching],
) -> Vec<Event> {
    runtime.block_on(async {
        let opened =
            Connection::open_files_to_test_with(spec, attaching, &HostKeys::default(), None).await;
        let connection = match opened {
            Ok(connection) => connection,
            Err(error) => {
                return vec![Event::FilesTested {
                    request,
                    result: Err(error),
                }];
            }
        };
        let read = connection
            .read_files()
            .await
            .unwrap_or(Err(tabletist_db::Error::Unsupported(
                "only a Files connection reads files",
            )));
        let checks = match &read {
            Ok(read) => read.checks.clone(),
            Err(_) => Vec::new(),
        };
        let mut events = vec![Event::FilesTested {
            request,
            result: read,
        }];
        let mut left = checks.len();
        for name in checks {
            left -= 1;
            // A check that cannot finish says nothing of the file: it is
            // not a row the file has.
            let failure = connection.check_file(&name).await.ok().flatten();
            events.push(Event::FileChecked {
                request,
                failure,
                left,
            });
        }
        let _ = connection.close().await;
        events
    })
}

/// A runtime of its own for the session, on the runner's thread.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tabletist_db::files::Source;
    use tabletist_db::{Access, ChangeSet, ConnectSpec, HostKeys, ObjectRef, Secrets};

    use super::{Live, test_files};
    use crate::backend::{Command, Event, RequestId, SessionId};

    /// A Connect of session `id` to the Bookshop's exports in `folder`.
    fn connect(folder: &std::path::Path, id: u64) -> Command {
        Command::Connect {
            session: SessionId(id),
            request: RequestId(id),
            spec: ConnectSpec::files(Source::Folder(folder.into())),
            secrets: Secrets::default(),
            password_from: crate::password_from::PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        }
    }

    fn schemas(id: u64) -> Command {
        Command::ListSchemas {
            session: SessionId(id),
            request: RequestId(100 + id),
        }
    }

    #[test]
    fn only_the_session_open_now_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_bookshop_files(dir.path()).unwrap();
        let mut live = Live::new(HashMap::new());
        let error = live.answer(&schemas(1)).unwrap_err();
        assert!(error.contains("before it connected"), "{error}");
        let events = live.answer(&connect(dir.path(), 1)).unwrap();
        assert!(
            matches!(events[..], [Event::Connected { .. }]),
            "{events:?}"
        );
        let events = live.answer(&schemas(1)).unwrap();
        assert!(matches!(events[..], [Event::Schemas { .. }]), "{events:?}");
        // The next Connect closes the first session.
        live.answer(&connect(dir.path(), 2)).unwrap();
        let error = live.answer(&schemas(1)).unwrap_err();
        assert!(error.contains("of a session the runner closed"), "{error}");
        assert!(live.answer(&schemas(2)).is_ok());
    }

    #[test]
    fn a_files_connect_asked_writable_stops_the_run() {
        let dir = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_bookshop_files(dir.path()).unwrap();
        let mut live = Live::new(HashMap::new());
        let mut writable = connect(dir.path(), 1);
        if let Command::Connect { access, .. } = &mut writable {
            *access = Access::Writable;
        }
        let error = live.answer(&writable).unwrap_err();
        assert!(error.contains("read-only"), "{error}");
        assert_eq!(live.access(), None);
    }

    #[test]
    fn a_save_where_nothing_changed_meanwhile_stops_the_run() {
        let dir = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_bookshop_files(dir.path()).unwrap();
        let mut live = Live::new(HashMap::new());
        live.answer(&connect(dir.path(), 1)).unwrap();
        let save = Command::Write {
            session: SessionId(1),
            request: RequestId(9),
            changes: ChangeSet {
                object: ObjectRef::new("main", "books"),
                inserts: Vec::new(),
                rows: Vec::new(),
                deletes: Vec::new(),
            },
        };
        let error = live.answer(&save).unwrap_err();
        assert!(error.contains("the app saved"), "{error}");
    }

    #[test]
    fn a_files_test_says_what_it_read_and_then_each_check() {
        let dir = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_bookshop_files(dir.path()).unwrap();
        super::super::runner::write_shipments(dir.path()).unwrap();
        let spec = ConnectSpec::files(Source::Folder(dir.path().into()));
        let runtime = super::runtime();
        let events = test_files(&runtime, RequestId(7), &spec, &[]);
        let Event::FilesTested {
            request: RequestId(7),
            result: Ok(read),
        } = &events[0]
        else {
            panic!("{events:?}")
        };
        assert_eq!(read.failed, Vec::new());
        let failures: Vec<_> = events[1..]
            .iter()
            .filter_map(|event| match event {
                Event::FileChecked {
                    failure: Some(failure),
                    ..
                } => Some(failure.file.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(failures, ["shipments.csv"]);
        let Some(Event::FileChecked { left: 0, .. }) = events.last() else {
            panic!("{events:?}")
        };
    }
}
