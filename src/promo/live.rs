//! The app's backend, answered by a real SQLite session reading the
//! scenario's file, or a real Files session reading the Bookshop's exports
//! with what it attaches. Every SQLite session is `query_only`, a Files
//! session is read-only and attaches read-only: nothing is written, saved
//! or stored. The query history is kept in memory.
//!
//! A save is answered only where the scenario says what someone else
//! changed meanwhile, by [`Server`]: with the rows the change touched,
//! changed on the server. The file itself is never written.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::Path;

use tabletist_db::files::Attaching;
use tabletist_db::{Access, ConnectSpec, Connection, Driver, HostKeys, Secrets, StopFlag};

use super::server::Server;

use crate::backend::{Command, Event, HistoryCommand, HistoryEvent};
use crate::connections::ConnectionId;
use crate::history::Entry;
use crate::model::Action;
use crate::testing::Harness;

/// The file's connection, how many of the app's commands it answered, the
/// statements the history was given, oldest first, and the server a save
/// is answered from.
pub struct Live {
    runtime: tokio::runtime::Runtime,
    /// None while the video is at the Connections list, nothing connected.
    connection: Option<Connection>,
    /// The login of each saved connection the dialog may attach, which
    /// only the session is given: the app's saved connection keeps none.
    #[expect(dead_code, reason = "read once a Connect is answered here")]
    logins: HashMap<ConnectionId, Secrets>,
    answered: usize,
    history: Vec<Entry>,
    /// The copy of the file with what changed meanwhile: None where the
    /// scenario says nothing changed, and no save is answered.
    server: Option<Server>,
}

impl Live {
    /// The SQLite file or the files `spec` names, opened read-only, with
    /// `attaching` attached to files, or why it would not open.
    pub fn open(spec: &ConnectSpec, attaching: &[Attaching]) -> tabletist_db::Result<Self> {
        let runtime = runtime();
        let connection = match spec.driver {
            Driver::Files => runtime.block_on(Connection::connect_files(
                spec,
                attaching,
                &HostKeys::default(),
                Access::ReadOnly,
                None,
            ))?,
            Driver::Sqlite | Driver::Postgres | Driver::MySql | Driver::BigQuery => {
                runtime.block_on(Connection::connect(spec, &Secrets::default()))?
            }
        };
        Ok(Self {
            runtime,
            connection: Some(connection),
            logins: HashMap::new(),
            answered: 0,
            history: Vec::new(),
            server: None,
        })
    }

    /// Nothing connected: the video starts at the Connections list, with
    /// `logins` for the saved connections the dialog may attach. It
    /// answers nothing yet.
    pub fn idle(logins: HashMap<ConnectionId, Secrets>) -> Self {
        Self {
            runtime: runtime(),
            connection: None,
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
        self.connection.as_ref().map(Connection::access)
    }

    /// Answers every command the app sent since the last call, and those
    /// the answers make it send. A save that the server would not answer
    /// with a conflict stops it: what it would answer, the runner cannot.
    pub fn pump(&mut self, harness: &mut Harness) -> Result<(), String> {
        let Some(connection) = &self.connection else {
            return Ok(());
        };
        while let Some(command) = harness.app.backend.sent.get(self.answered) {
            self.answered += 1;
            let run = &self.runtime;
            let history = &mut self.history;
            let server = &self.server;
            // An `Open`'s rows, which answer before its structure, or a
            // `ListTree`'s schemas, which answer before its objects.
            let mut first = None;
            let event = match command {
                Command::Connect {
                    session,
                    request,
                    access,
                    ..
                } => Some(Event::Connected {
                    session: *session,
                    request: *request,
                    driver: connection.driver(),
                    encrypted: false,
                    access: *access,
                }),
                Command::ListSchemas { session, request } => Some(Event::Schemas {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.list_schemas()),
                }),
                Command::ListObjects {
                    session,
                    request,
                    schema,
                } => Some(Event::Objects {
                    session: *session,
                    request: *request,
                    schema: schema.clone(),
                    result: run.block_on(connection.list_objects(schema)),
                }),
                // Answered as the backend answers it: the schemas, then
                // the objects.
                Command::ListTree {
                    session,
                    schemas,
                    objects,
                    schema,
                } => {
                    let (listed, tables) = run.block_on(connection.list_tree(schema));
                    first = Some(Event::Schemas {
                        session: *session,
                        request: *schemas,
                        result: listed,
                    });
                    Some(Event::Objects {
                        session: *session,
                        request: *objects,
                        schema: schema.clone(),
                        result: tables,
                    })
                }
                Command::Describe {
                    session,
                    request,
                    object,
                } => Some(Event::Structure {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.describe(object)),
                }),
                Command::FetchRows {
                    session,
                    request,
                    query,
                } => Some(Event::Rows {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.fetch_rows(query)),
                }),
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
                        run.block_on(connection.open(object, query, &StopFlag::new()));
                    first = Some(Event::Rows {
                        session: *session,
                        request: *rows,
                        result: page,
                    });
                    Some(Event::Structure {
                        session: *session,
                        request: *structure,
                        result: described,
                    })
                }
                Command::CountRows {
                    session,
                    request,
                    query,
                } => Some(Event::Count {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.count_rows(query)),
                }),
                Command::Lookup {
                    session,
                    request,
                    lookup,
                } => Some(Event::Lookup {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.lookup(lookup)),
                }),
                Command::ReadDdl {
                    session,
                    request,
                    object,
                } => Some(Event::Ddl {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.ddl(object)),
                }),
                // The zone database is read here, as the backend does.
                Command::SessionZone { session, request } => Some(Event::SessionZone {
                    session: *session,
                    request: *request,
                    result: run
                        .block_on(connection.session_zone())
                        .map(|named| named.as_deref().and_then(crate::zones::session)),
                }),
                Command::ListDatabases { session, request } => Some(Event::Databases {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.list_databases()),
                }),
                Command::ServerVersion { session, request } => Some(Event::ServerVersion {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.server_version()),
                }),
                Command::RunSql {
                    session,
                    request,
                    statements,
                    limit,
                    mode,
                    ..
                } => Some(Event::SqlRan {
                    session: *session,
                    request: *request,
                    result: run.block_on(connection.run_script(
                        statements,
                        *limit,
                        *mode,
                        &StopFlag::new(),
                    )),
                    cancel: None,
                }),
                Command::Write {
                    session,
                    request,
                    changes,
                } => match server {
                    None => None,
                    Some(server) => Some(Event::Written {
                        session: *session,
                        request: *request,
                        result: Ok(server.answer(run, changes)?),
                    }),
                },
                // No names, as for a folder that cannot be read: a folder
                // on this machine is never read into a video. The answer
                // lets the float ask again for the line as it is then.
                Command::ListFolder { asked, typed, .. } => Some(Event::FolderListed {
                    asked: *asked,
                    typed: typed.clone(),
                    names: Vec::new(),
                }),
                Command::History(HistoryCommand::Append { entry, .. }) => {
                    history.push(entry.as_ref().clone());
                    None
                }
                Command::History(HistoryCommand::Load {
                    connection,
                    keep,
                    asked,
                    ..
                }) => Some(Event::History(HistoryEvent::Loaded {
                    asked: *asked,
                    result: Ok(super::history::newest(history, connection, *keep)),
                })),
                // Nothing is written, saved, stored, watched, exported,
                // revealed, notified or closed here.
                // The promo's scenes are of a SQL database: no Redis.
                Command::Test { .. }
                | Command::Redis { .. }
                | Command::StopCheck { .. }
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
                | Command::EditSettingsFile { .. }
                | Command::RevealSettingsFile { .. }
                | Command::OpenKeysList { .. }
                | Command::ReadTheme { .. }
                | Command::ReadFont { .. }
                | Command::ListFonts
                | Command::Flush { .. }
                | Command::Agents(_)
                | Command::Updates(_)
                | Command::History(
                    HistoryCommand::Clear { .. }
                    | HistoryCommand::Trim { .. }
                    | HistoryCommand::Held { .. },
                ) => None,
            };
            for event in first.into_iter().chain(event) {
                harness.app.apply(Action::Backend(event));
            }
        }
        Ok(())
    }
}

/// A runtime of its own for the session, on the runner's thread.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
