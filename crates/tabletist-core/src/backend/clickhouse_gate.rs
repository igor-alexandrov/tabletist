//! Programs read a ClickHouse connection with the command line alone: an
//! MCP agent is told of none, and nobody runs a published query or proposes
//! a change there, whoever hands the desktop's gateway one. The service's
//! processes, which work out what programs get from the files, are in
//! `tests/service/clickhouse.rs`.

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use serde_json::{Value as Json, json};
    use tabletist_access::proposals::By;
    use tabletist_access::{Approved, Gateway, Level, Log, Origin, Service, Transport};
    use tabletist_db::proposal::{Proposal, SqlRequest};
    use tabletist_db::{ConnectSpec, Dialect, Driver, HostKeys, TlsMode};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio_util::sync::CancellationToken;

    use super::super::agents::{Agentable, AppGateway, Offering, Operation, agentable};
    use crate::connections::{AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection};
    use crate::env::Environment;
    use crate::proposals::{AllowedTable, Operation as Change, Proposals};
    use crate::secrets::{Keyring, SecretError, SecretStore};

    const PUBLICATION: &str = "pub_00000000000000000000000000000001";

    /// A Bookshop's file as programs get it: read, asked its published
    /// query and sent proposals.
    fn served(dir: &Path, id: &str, name: &str) -> Agentable {
        let file = dir.join(format!("{id}.db"));
        tabletist_db::fixtures::write_sqlite_bookshop(&file).unwrap();
        let saved = SavedConnection {
            id: ConnectionId(id.into()),
            name: name.into(),
            group: None,
            environment: Environment::Dev,
            read_only: Some(false),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec: ConnectSpec::sqlite(file),
            agents: Agents {
                access: AgentAccess::Read,
                ..Agents::default()
            },
        };
        let mut served = agentable(&[saved]).remove(0);
        served.writable = true;
        served.proposals = Some(Proposals {
            tables: vec![AllowedTable {
                table: "main.books".parse().unwrap(),
                operations: vec![Change::Update],
            }],
            limits: Default::default(),
        });
        served
    }

    fn offering(agentable: &Agentable) -> Offering {
        Offering {
            agentable: agentable.clone(),
            level: Level::Read,
            operations: vec![Operation {
                approved: Approved {
                    publication: PUBLICATION.into(),
                    query: "q1".into(),
                    connection: agentable.id.0.clone(),
                    revision: 1,
                    name: "titles".into(),
                    title: String::new(),
                    description: String::new(),
                    parameters: Vec::new(),
                    slots: Vec::new(),
                    sql: "SELECT title FROM books".into(),
                    dialect: Dialect::Sqlite,
                    columns: Vec::new(),
                    limits: agentable.limits,
                },
                attached: Vec::new(),
            }],
        }
    }

    fn gateway(served: &[Agentable]) -> AppGateway {
        let gateway = AppGateway::new(Keyring::memory());
        let offered = served.iter().map(offering).collect();
        gateway.set_policies(served.to_vec(), offered, HostKeys::default());
        gateway
    }

    /// What an MCP agent is told over `gateway`: its tools, its connections,
    /// and each tool's answer for the connection called `Events`, by its
    /// name and by its id.
    async fn told(gateway: AppGateway, log: &Path) -> Vec<Json> {
        let log = Log::open(log).unwrap().log;
        let server = Service::new(gateway, log, "test");
        let (ours, theirs) = tokio::io::duplex(1024 * 1024);
        let serving = tokio::spawn(async move {
            let origin = Origin {
                transport: Transport::Mcp,
                project: None,
            };
            tabletist_mcp::serve(&server, theirs, origin).await;
        });
        let mut asked = vec![
            (
                "initialize",
                json!({
                    "protocolVersion": "2025-11-25", "capabilities": {},
                    "clientInfo": { "name": "claude-code", "version": "1" },
                }),
            ),
            ("tools/list", json!({})),
            (
                "tools/call",
                json!({ "name": "list_connections", "arguments": {} }),
            ),
        ];
        for connection in ["Events · dev", "events"] {
            for (name, arguments) in [
                (
                    "run_query",
                    json!({ "connection": connection, "sql": "SELECT 1" }),
                ),
                ("describe_schema", json!({ "connection": connection })),
            ] {
                asked.push((
                    "tools/call",
                    json!({ "name": name, "arguments": arguments }),
                ));
            }
        }
        let (read, mut write) = tokio::io::split(ours);
        let mut lines = BufReader::new(read).lines();
        let mut said = Vec::new();
        for (id, (method, params)) in asked.into_iter().enumerate() {
            let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            write
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            let answer = lines.next_line().await.unwrap().unwrap();
            said.push(serde_json::from_str(&answer).unwrap());
            if id == 0 {
                let line = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
                write
                    .write_all(format!("{line}\n").as_bytes())
                    .await
                    .unwrap();
            }
        }
        write.shutdown().await.unwrap();
        serving.await.unwrap();
        said
    }

    #[tokio::test]
    async fn a_clickhouse_connection_is_the_command_lines_and_nobody_elses() {
        let dir = tempfile::tempdir().unwrap();
        let shop = served(dir.path(), "shop", "Shop");
        let was = served(dir.path(), "events", "Events");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let command_ran = dir.path().join("ran");
        let mut forged = was.clone();
        forged.spec = ConnectSpec {
            driver: Driver::ClickHouse,
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            tls: TlsMode::Disable,
            ..ConnectSpec::default()
        };
        let (was_plain, forged_spec) = (was.clone(), forged.spec.clone());
        forged.password = PasswordMode::Command;
        forged.password_command = vec!["touch".into(), command_ran.display().to_string()];

        // As the file it was, it is served each way: the refusals below are
        // its engine's.
        let before = gateway(&[was]);
        let listed = before.connections().remove(0);
        assert_eq!((before.offered().len(), before.proposable()), (1, 0));
        let stop = CancellationToken::new();
        assert!(before.open("events", &stop).await.is_ok());
        let operation = before.open_operation("events", PUBLICATION, &stop);
        assert!(operation.await.is_ok());

        let gate = gateway(&[forged, shop.clone()]);
        let names: Vec<String> = gate.connections().into_iter().map(|each| each.id).collect();
        assert_eq!(names, ["events", "shop"]);
        let offered: Vec<String> = gate
            .offered()
            .into_iter()
            .map(|each| each.listed.id)
            .collect();
        assert_eq!(offered, ["shop"]);
        assert!(gate.redis().is_empty());
        // By its id, past every listing, and as who read it before.
        let operation = gate.open_operation("events", PUBLICATION, &stop);
        assert!(operation.await.is_err());
        let proposal = Proposal::Sql(SqlRequest {
            text: "UPDATE books SET title = ? WHERE id = ?".into(),
            params: vec![
                tabletist_db::proposal::Scalar::Text("Emma, 1815".into()),
                tabletist_db::proposal::Scalar::Int(2),
            ],
        });
        let by = By::Desktop;
        let proposed = gate.propose(&listed, "Its title", &proposal, &by, &stop);
        assert!(proposed.await.is_err());

        // An MCP agent is told what it is where there is none.
        let without = told(gateway(&[shop]), &dir.path().join("without.sqlite3")).await;
        let agent = told(gate.clone(), &dir.path().join("with.sqlite3")).await;
        assert_eq!(agent, without);
        for refused in &without[3..] {
            let code = &refused["result"]["structuredContent"]["refused"];
            assert_eq!(code, "unknown_connection", "{refused}");
        }

        assert!(!command_ran.exists(), "its password was asked for");
        let asked = tokio::time::timeout(Duration::from_millis(100), listener.accept()).await;
        assert!(asked.is_err(), "its server was asked");

        // The command line is told of it, and opens it: its server is asked.
        let log = Log::open(&dir.path().join("cli.sqlite3")).unwrap().log;
        let service = Service::new(gate.clone(), log, "test");
        let origin = Origin {
            transport: Transport::Cli,
            project: None,
        };
        let revision = tabletist_access::wire::REVISION;
        let listing = tabletist_access::wire::Request::Connections;
        let listed = service
            .serve_request(origin, revision, &listing, &stop)
            .await;
        assert!(json!(listed).to_string().contains("ClickHouse"));
        let mut plain = was_plain;
        plain.spec = forged_spec;
        gate.set_policies(vec![plain], Vec::new(), HostKeys::default());
        let (opened, accepted) = tokio::join!(
            async {
                tokio::select! {
                    opened = gate.open("events", &stop) => opened.is_ok(),
                    () = tokio::time::sleep(Duration::from_millis(300)) => false,
                }
            },
            tokio::time::timeout(Duration::from_secs(5), listener.accept()),
        );
        assert!(!opened && accepted.is_ok(), "its server was not asked");
    }

    /// A keyring that counts its reads.
    struct Counted(Arc<AtomicUsize>);

    impl SecretStore for Counted {
        fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Some("t0ken".into()))
        }

        fn write(&mut self, _: &str, _: &str) -> Result<(), SecretError> {
            Ok(())
        }

        fn delete(&mut self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
    }

    /// A call that waited for its turn is given the connection as it is
    /// then, and it may be of another engine: who is not served that one
    /// has no password read for it and nothing sent to its server.
    #[tokio::test]
    async fn a_connection_that_became_clickhouse_while_a_call_waited_is_not_opened_for_it() {
        for (transport, is_opened) in [
            (Transport::Mcp, false),
            (Transport::Standalone, false),
            (Transport::Cli, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let was = served(dir.path(), "events", "Events");
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut now = was.clone();
            now.spec = ConnectSpec {
                driver: Driver::ClickHouse,
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                tls: TlsMode::Disable,
                ..ConnectSpec::default()
            };
            now.password = PasswordMode::Keyring;
            let reads = Arc::new(AtomicUsize::new(0));
            let gate = AppGateway::new(Keyring::start(Counted(Arc::clone(&reads))));
            gate.set_policies(vec![was.clone()], Vec::new(), HostKeys::default());
            let log = Log::open(&dir.path().join("log.sqlite3")).unwrap().log;
            let service = Service::new(gate.clone(), log, "test");
            let stop = CancellationToken::new();
            let ask = tabletist_access::wire::Request::Query {
                connection: gate.connections().remove(0).name,
                sql: "SELECT 1".into(),
                params: Vec::new(),
                asked: Default::default(),
            };
            let origin = Origin {
                transport,
                project: None,
            };
            let holding = gate.open("events", &stop).await.unwrap();
            let revision = tabletist_access::wire::REVISION;
            let (answer, asked) = tokio::join!(
                service.serve_request(origin, revision, &ask, &stop),
                async {
                    let waits = async {
                        while !gate.is_waited_for(&was.id) {
                            tokio::time::sleep(Duration::from_millis(2)).await;
                        }
                    };
                    tokio::time::timeout(Duration::from_secs(10), waits)
                        .await
                        .expect("the call never waited");
                    gate.set_policies(vec![now], Vec::new(), HostKeys::default());
                    drop(holding);
                    // Hung up on at once, where it is asked at all.
                    let within = match is_opened {
                        true => Duration::from_secs(10),
                        false => Duration::from_millis(200),
                    };
                    tokio::time::timeout(within, listener.accept())
                        .await
                        .is_ok()
                },
            );
            let answer = json!(answer).to_string();
            assert!(answer.contains("connection_unavailable"), "{answer}");
            assert_eq!(asked, is_opened, "{transport:?}: its server");
            let read = reads.load(Ordering::SeqCst) > 0;
            assert_eq!(read, is_opened, "{transport:?}: its password");
        }
    }
}
