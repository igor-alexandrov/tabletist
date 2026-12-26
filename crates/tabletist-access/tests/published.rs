//! Published queries over the Bookshop: what each kind of session may ask
//! of a connection at each level, how a run pins its publication, and that
//! no answer, refusal or log entry carries a statement or a value.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use std::time::Duration;

use serde_json::{Value as Json, json};
use shop::{Shop, entries, service};
use tabletist_access::contract::{ParamType, Parameter};
use tabletist_access::wire::{
    Given, InspectAsked, QueriesAsked, Request, Response, RunAsked, Values,
};
use tabletist_access::{Approved, ApprovedColumn, Asked, Level, Refused, Stop, code};
use tabletist_db::agent::{Limits, Param, Sources, Tables};
use tabletist_db::{Access, ConnectSpec, Connection, Dialect, HostKeys, Secrets, StopFlag};

const MONTHLY: &str = "SELECT count(*) AS orders, sum(total) AS revenue FROM orders \
                       WHERE placed_at >= ? AND placed_at < date(?, '+1 month')";

/// The connection a test offers its queries on.
const SHOP: &str = "Bookshop · dev";

/// What `sql` answers on the Bookshop with `params`, as a publication
/// keeps its columns.
async fn columns_of(shop: &Shop, sql: &str, params: Vec<Param>) -> Vec<ApprovedColumn> {
    let connection = Connection::connect_with(
        &ConnectSpec::sqlite(shop.bookshop()),
        &Secrets::default(),
        &HostKeys::default(),
        Access::ReadOnly,
    )
    .await
    .unwrap();
    let read = tabletist_db::agent::check_read(Dialect::Sqlite, sql, &params).unwrap();
    let answer = connection
        .run_agent_read(&read, shop::LIMITS, &Sources::default(), &StopFlag::new())
        .await
        .unwrap();
    tabletist_access::published::columns_of(&answer)
}

fn month() -> Parameter {
    Parameter {
        name: "month".into(),
        kind: ParamType::Date,
        description: "First day of the month".into(),
        nullable: false,
        choices: None,
    }
}

/// A publication of `sql` named `name`, its token from `token`.
fn approved(
    name: &str,
    token: &str,
    revision: u64,
    sql: &str,
    parameters: Vec<Parameter>,
    slots: Vec<usize>,
    columns: Vec<ApprovedColumn>,
) -> Approved {
    Approved {
        publication: format!("pub_{token:0>32}"),
        query: format!("q-{name}"),
        connection: format!("id:{SHOP}"),
        revision,
        name: name.into(),
        title: "Orders and revenue in a month".into(),
        description: String::new(),
        parameters,
        slots,
        sql: sql.into(),
        dialect: Dialect::Sqlite,
        columns,
        limits: shop::LIMITS,
    }
}

/// `monthly_revenue`, as the person approved it.
async fn monthly(shop: &Shop) -> Approved {
    let params = vec![
        Param::Date("2026-12-01".into()),
        Param::Date("2026-12-01".into()),
    ];
    let columns = columns_of(shop, MONTHLY, params).await;
    approved(
        "monthly_revenue",
        "a1",
        3,
        MONTHLY,
        vec![month()],
        vec![0, 0],
        columns,
    )
}

/// A shop that offers `monthly_revenue` on its connection at `level`.
async fn offering(level: Level) -> (Shop, Approved) {
    let shop = Shop::new();
    let monthly = monthly(&shop).await;
    shop.offer(SHOP, &shop.bookshop(), level, vec![monthly.clone()]);
    (shop, monthly)
}

async fn ask(shop: &Shop, request: &Request, revision: u32) -> Result<Response, Refused> {
    tabletist_access::requests::run(shop, &Stop::new(), request, revision)
        .await
        .0
}

fn run_of(approved: &Approved, month: &str) -> Request {
    Request::Run(RunAsked {
        connection: SHOP.into(),
        query: approved.name.clone(),
        publication: approved.publication.clone(),
        values: Values([("month".to_owned(), Given::Text(month.into()))].into()),
        asked: Asked::default(),
    })
}

fn refused(answer: Result<Response, Refused>) -> Refused {
    match answer {
        Err(refused) => refused,
        Ok(response) => panic!("answered {response:?}"),
    }
}

/// Every request a session may send, on the shop's connection.
fn every_request(approved: &Approved) -> Vec<Request> {
    vec![
        Request::Connections,
        Request::Capabilities {
            connection: SHOP.into(),
        },
        Request::Schemas {
            connection: SHOP.into(),
        },
        Request::Tables {
            connection: SHOP.into(),
            schema: None,
        },
        Request::Describe {
            connection: SHOP.into(),
            table: "orders".into(),
        },
        Request::Query {
            connection: SHOP.into(),
            sql: "SELECT 1".into(),
            params: Vec::new(),
            asked: Asked::default(),
        },
        Request::Queries(QueriesAsked {
            connection: SHOP.into(),
        }),
        Request::Inspect(InspectAsked {
            connection: SHOP.into(),
            query: approved.name.clone(),
        }),
        run_of(approved, "2026-12-01"),
    ]
}

#[tokio::test]
async fn each_level_answers_each_session_as_the_matrix_says() {
    for level in [None, Some(Level::Published), Some(Level::Read)] {
        let shop = Shop::new();
        shop.unlist(SHOP);
        let monthly = monthly(&shop).await;
        if let Some(level) = level {
            shop.offer(SHOP, &shop.bookshop(), level, vec![monthly.clone()]);
        }
        for revision in [2, 3] {
            for request in every_request(&monthly) {
                let said = format!("{level:?} at revision {revision}: {}", request.operation());
                let answer = ask(&shop, &request, revision).await;
                let code = answer.as_ref().err().map(|refused| refused.code);
                let operations = matches!(
                    request,
                    Request::Queries(_) | Request::Inspect(_) | Request::Run(_)
                );
                match (level, revision, &request) {
                    (_, 2, _) if operations => {
                        assert_eq!(code, Some(code::INVALID_ARGUMENTS), "{said}")
                    }
                    (_, _, Request::Connections) => {
                        let Ok(Response::Connections {
                            connections,
                            published,
                            ..
                        }) = &answer
                        else {
                            panic!("{said}: {answer:?}")
                        };
                        let read = level == Some(Level::Read);
                        assert_eq!(connections.iter().any(|c| c.name == SHOP), read, "{said}");
                        let only = level == Some(Level::Published) && revision == 3;
                        assert_eq!(published.iter().any(|c| c.name == SHOP), only, "{said}");
                        // A Read-only session is told of nothing new.
                        if revision == 2 {
                            assert!(
                                connections.iter().all(|c| c.capabilities.queries.is_none()),
                                "{said}"
                            );
                        }
                    }
                    (None, _, _) => assert_eq!(code, Some(code::UNKNOWN_CONNECTION), "{said}"),
                    (Some(Level::Published), 2, _) => {
                        assert_eq!(code, Some(code::UNKNOWN_CONNECTION), "{said}")
                    }
                    (Some(Level::Published), _, Request::Capabilities { .. }) => {
                        let Ok(Response::Offered { connection }) = &answer else {
                            panic!("{said}: {answer:?}")
                        };
                        assert_eq!(connection.access, "published");
                        assert_eq!(connection.capabilities.queries, Some(true));
                        assert!(
                            !connection.capabilities.query && !connection.capabilities.list_tables
                        );
                        let entry = serde_json::to_value(connection).unwrap();
                        for absent in ["parameters", "execution", "person", "administrator"] {
                            assert!(entry.get(absent).is_none(), "{said}: {entry}");
                        }
                    }
                    (Some(Level::Published), _, _) if !operations => {
                        assert_eq!(code, Some(code::OPERATIONS_ONLY), "{said}")
                    }
                    _ => assert!(answer.is_ok(), "{said}: {answer:?}"),
                }
            }
        }
    }
}

#[tokio::test]
async fn the_bookshop_example_runs_as_approved() {
    let (shop, monthly) = offering(Level::Published).await;
    let expected = [
        // Orders 6 and 12.
        ("2026-12-01", json!(2), Some(170.92)),
        ("2025-02-01", json!(1), Some(176.25)),
        ("2026-11-01", json!(0), None),
    ];
    for (month, orders, revenue) in expected {
        let Ok(Response::Ran { query, rows }) = ask(&shop, &run_of(&monthly, month), 3).await
        else {
            panic!("{month}")
        };
        assert_eq!(
            (
                query.name.as_str(),
                query.revision,
                query.publication.as_str()
            ),
            ("monthly_revenue", 3, monthly.publication.as_str())
        );
        let row = &rows.rows[0];
        assert_eq!(row[0].json(), orders, "{month}");
        match revenue {
            Some(revenue) => {
                let got = row[1].json().as_f64().unwrap();
                assert!((got - revenue).abs() < 1e-9, "{month}: {got}");
            }
            None => assert_eq!(row[1].json(), Json::Null, "{month}"),
        }
    }
}

#[tokio::test]
async fn a_run_runs_the_publication_it_pinned_or_nothing() {
    let (shop, monthly) = offering(Level::Read).await;
    // Published again: a new token and a higher revision.
    let mut again = monthly.clone();
    again.publication = format!("pub_{:0>32}", "b2");
    again.revision = 4;
    shop.publications(SHOP, vec![again.clone()]);
    let said = refused(ask(&shop, &run_of(&monthly, "2026-12-01"), 3).await);
    assert_eq!(said.code, code::QUERY_CHANGED);
    assert!(said.message.contains("revision 4"), "{}", said.message);
    assert!(ask(&shop, &run_of(&again, "2026-12-01"), 3).await.is_ok());
    // A token of another query, under this one's name.
    let mut other = again.clone();
    other.name = "other_query".into();
    other.publication = format!("pub_{:0>32}", "c3");
    shop.publications(SHOP, vec![again.clone(), other.clone()]);
    let mut crossed = run_of(&again, "2026-12-01");
    if let Request::Run(asked) = &mut crossed {
        asked.publication = other.publication.clone();
    }
    assert_eq!(
        refused(ask(&shop, &crossed, 3).await).code,
        code::QUERY_CHANGED
    );
    // Renamed: the old name is unknown.
    let mut renamed = again.clone();
    renamed.name = "revenue_by_month".into();
    renamed.publication = format!("pub_{:0>32}", "d4");
    shop.publications(SHOP, vec![renamed]);
    assert_eq!(
        refused(ask(&shop, &run_of(&again, "2026-12-01"), 3).await).code,
        code::UNKNOWN_QUERY
    );
    // Withdrawn: unknown too.
    shop.publications(SHOP, Vec::new());
    assert_eq!(
        refused(ask(&shop, &run_of(&again, "2026-12-01"), 3).await).code,
        code::UNKNOWN_QUERY
    );
}

#[tokio::test]
async fn a_token_of_one_connection_does_nothing_on_another() {
    let shop = Shop::new();
    let monthly = monthly(&shop).await;
    shop.offer(
        SHOP,
        &shop.bookshop(),
        Level::Published,
        vec![monthly.clone()],
    );
    // The same name on a second connection, published there on its own.
    let second = "Bookshop · staging";
    let mut theirs = monthly.clone();
    theirs.connection = format!("id:{second}");
    theirs.publication = format!("pub_{:0>32}", "e5");
    shop.offer(
        second,
        &shop.bookshop(),
        Level::Published,
        vec![theirs.clone()],
    );
    let mut asked = run_of(&monthly, "2026-12-01");
    if let Request::Run(run) = &mut asked {
        run.connection = second.into();
    }
    // Ours is not theirs, whatever the name: theirs is in force there.
    assert_eq!(
        refused(ask(&shop, &asked, 3).await).code,
        code::QUERY_CHANGED
    );
    let Ok(Response::Ran { query, .. }) = ask(&shop, &run_of(&monthly, "2026-12-01"), 3).await
    else {
        panic!()
    };
    assert_eq!(query.publication, monthly.publication);
}

#[tokio::test]
async fn every_value_problem_names_the_parameter_and_never_the_value() {
    let shop = Shop::new();
    let name = Parameter {
        name: "name".into(),
        kind: ParamType::Text,
        description: String::new(),
        nullable: false,
        choices: Some(vec!["Northlight Books".into()]),
    };
    let sql = "SELECT city FROM publishers WHERE name = ?";
    let columns = columns_of(&shop, sql, vec![Param::Text("Northlight Books".into())]).await;
    let by_name = approved("city_of", "f6", 1, sql, vec![name], vec![0], columns);
    shop.offer(
        SHOP,
        &shop.bookshop(),
        Level::Published,
        vec![by_name.clone()],
    );
    let with = |values: Vec<(&str, Given)>| {
        Request::Run(RunAsked {
            connection: SHOP.into(),
            query: "city_of".into(),
            publication: by_name.publication.clone(),
            values: Values(
                values
                    .into_iter()
                    .map(|(name, given)| (name.to_owned(), given))
                    .collect(),
            ),
            asked: Asked::default(),
        })
    };
    let secret = "O'Brien; --";
    let cases = [
        (vec![], "missing"),
        (
            vec![
                ("name", Given::Text("Northlight Books".into())),
                ("nope", Given::Text(secret.into())),
            ],
            "no parameter nope",
        ),
        (vec![("name", Given::Json(Json::Null))], "null"),
        (vec![("name", Given::Json(json!(42)))], "not a text"),
        (vec![("name", Given::Text(secret.into()))], "not one of"),
    ];
    for (values, says) in cases {
        let said = refused(ask(&shop, &with(values), 3).await);
        assert_eq!(said.code, code::INVALID_PARAMS, "{says}");
        assert!(said.message.contains(says), "{says}: {}", said.message);
        assert!(!said.message.contains(secret), "{}", said.message);
    }
    // A value that is a choice runs, and finds Bergen.
    let Ok(Response::Ran { rows, .. }) = ask(
        &shop,
        &with(vec![("name", Given::Text("Northlight Books".into()))]),
        3,
    )
    .await
    else {
        panic!()
    };
    assert_eq!(rows.rows[0][0].json(), json!("Bergen"));
}

#[tokio::test]
async fn nothing_a_caller_is_told_holds_the_statement_or_a_value() {
    let (shop, monthly) = offering(Level::Read).await;
    let (server, log) = service(&shop);
    let mut answers = Vec::new();
    for request in [
        Request::Queries(QueriesAsked {
            connection: SHOP.into(),
        }),
        Request::Inspect(InspectAsked {
            connection: SHOP.into(),
            query: "monthly_revenue".into(),
        }),
        run_of(&monthly, "2026-12-01"),
        run_of(&monthly, "2026-13-45"),
    ] {
        answers.push(line(&server, &serde_json::to_vec(&request).unwrap(), 3).await);
    }
    for answer in &answers {
        let text = answer.to_string();
        for fragment in [
            "SELECT",
            "placed_at",
            "+1 month",
            "2026-13-45",
            "2026-12-01",
        ] {
            assert!(!text.contains(fragment), "{fragment} in {text}");
        }
    }
    // The log keeps the name, token and revision of a run, never its
    // statement or its values.
    let logged = entries(&log).await;
    let runs: Vec<_> = logged
        .iter()
        .filter(|entry| entry.tool == "run_query_operation")
        .collect();
    assert_eq!(runs.len(), 2);
    for entry in runs {
        assert!(entry.sql.is_none() && entry.params.is_none(), "{entry:?}");
        let request: Json = serde_json::from_str(entry.request.as_deref().unwrap()).unwrap();
        assert_eq!(
            request,
            json!({ "query": "monthly_revenue", "publication": monthly.publication, "revision": 3 })
        );
    }
    assert!(logged.iter().any(|entry| entry.tool == "list_queries"));
    assert!(logged.iter().any(|entry| entry.tool == "inspect_query"));
}

#[tokio::test]
async fn a_databases_words_are_not_in_a_runs_refusal() {
    let shop = Shop::new();
    // Passes every check, and overflows at the database.
    let sql = "SELECT abs(-9223372036854775807 - 1) AS too_big";
    let failing = approved("too_big", "a7", 1, sql, Vec::new(), Vec::new(), Vec::new());
    shop.offer(
        SHOP,
        &shop.bookshop(),
        Level::Published,
        vec![failing.clone()],
    );
    let said = refused(
        ask(
            &shop,
            &Request::Run(RunAsked {
                connection: SHOP.into(),
                query: "too_big".into(),
                publication: failing.publication.clone(),
                values: Values::default(),
                asked: Asked::default(),
            }),
            3,
        )
        .await,
    );
    assert_eq!(said.code, code::QUERY_FAILED);
    assert!(
        !said.message.to_lowercase().contains("overflow"),
        "{}",
        said.message
    );
    assert!(said.message.starts_with("The query failed on the database"));
}

#[tokio::test]
async fn columns_that_changed_pause_the_query() {
    let (shop, mut monthly) = offering(Level::Published).await;
    monthly.columns[1].name = "takings".into();
    shop.publications(SHOP, vec![monthly.clone()]);
    let said = refused(ask(&shop, &run_of(&monthly, "2026-12-01"), 3).await);
    assert_eq!(said.code, code::OPERATIONS_PAUSED);
    assert!(said.message.contains("columns changed"));
    // The app's words, which send a person to publish it again in the app;
    // standalone mode says its own (tabletist-cli's `standalone_words`).
    assert_eq!(
        said.message,
        "The result's columns changed since monthly_revenue was published: it is paused until \
         it is published again in Tabletist."
    );
}

#[tokio::test]
async fn what_is_hidden_or_masked_holds_for_a_publication_too() {
    let shop = Shop::new();
    let sql = "SELECT name, email FROM customers ORDER BY id";
    let columns = columns_of(&shop, sql, Vec::new()).await;
    let emails = approved("emails", "a8", 1, sql, Vec::new(), Vec::new(), columns);
    shop.offer(
        SHOP,
        &shop.bookshop(),
        Level::Published,
        vec![emails.clone()],
    );
    let run = Request::Run(RunAsked {
        connection: SHOP.into(),
        query: "emails".into(),
        publication: emails.publication.clone(),
        values: Values::default(),
        asked: Asked {
            rows: Some(2),
            timeout_ms: None,
        },
    });
    // Masked: its values are •••, and the answer is cut at the rows asked.
    let mut sources = Sources::default();
    sources.person.masked = vec!["customers.email".parse().unwrap()];
    shop.guard_offered(SHOP, sources);
    let Ok(Response::Ran { rows, .. }) = ask(&shop, &run, 3).await else {
        panic!()
    };
    assert_eq!(rows.rows.len(), 2);
    assert!(rows.cut.is_some());
    assert!(rows.columns[1].masked);
    assert_eq!(rows.rows[0][1].json(), json!(tabletist_db::agent::MASKED));
    // Hidden: refused, and nothing of the table is said.
    let mut sources = Sources::default();
    sources.person.tables = Tables::AllExcept(vec!["customers".parse().unwrap()]);
    shop.guard_offered(SHOP, sources);
    let said = refused(ask(&shop, &run, 3).await);
    assert_eq!(said.code, code::OPERATIONS_PAUSED, "{}", said.message);
    assert!(
        said.message.ends_with("published again."),
        "{}",
        said.message
    );
}

#[tokio::test]
async fn a_publication_withdrawn_while_it_ran_answers_nothing_of_it() {
    let (shop, _) = offering(Level::Published).await;
    let slow = shop::slow(6);
    let columns = vec![ApprovedColumn {
        name: "count(*)".into(),
        kind: "int".into(),
    }];
    let mut long = approved("long", "a9", 1, &slow, Vec::new(), Vec::new(), columns);
    // Ended by the service's own clock soon: the shop's gateway does not
    // end a call whose publication goes, as the app's does.
    long.limits.timeout = Duration::from_millis(500);
    shop.publications(SHOP, vec![long.clone()]);
    shop.without_the_databases_timeout();
    let run = Request::Run(RunAsked {
        connection: SHOP.into(),
        query: "long".into(),
        publication: long.publication.clone(),
        values: Values::default(),
        asked: Asked::default(),
    });
    let running = tokio::spawn({
        let shop = shop.clone();
        async move { ask(&shop, &run, 3).await }
    });
    while shop.reads_begun() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    shop.publications(SHOP, Vec::new());
    let said = refused(running.await.unwrap());
    assert_eq!(said.code, code::UNKNOWN_QUERY, "{}", said.message);
}

#[tokio::test]
async fn a_run_stopped_while_it_waits_for_its_turn_or_reads_is_cancelled() {
    let (shop, _) = offering(Level::Published).await;
    let slow = shop::slow(6);
    let long = approved("long", "aa", 1, &slow, Vec::new(), Vec::new(), Vec::new());
    shop.publications(SHOP, vec![long.clone()]);
    shop.without_the_databases_timeout();
    let stop = Stop::new();
    let run = Request::Run(RunAsked {
        connection: SHOP.into(),
        query: "long".into(),
        publication: long.publication.clone(),
        values: Values::default(),
        asked: Asked::default(),
    });
    let running = tokio::spawn({
        let (shop, stop) = (shop.clone(), stop.clone());
        async move {
            tabletist_access::requests::run(&shop, &stop, &run, 3)
                .await
                .0
        }
    });
    while shop.reads_begun() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    stop.end(tabletist_access::Why::Client);
    let said = refused(running.await.unwrap());
    assert_eq!(said.code, code::CANCELLED);
    assert_eq!(shop.reads_ended(), 1, "the read was awaited to its end");
}

#[tokio::test]
async fn a_timeout_asked_only_lowers_the_limit() {
    let (shop, _) = offering(Level::Published).await;
    let Ok(Response::Inspected { query }) = ask(
        &shop,
        &Request::Inspect(InspectAsked {
            connection: SHOP.into(),
            query: "monthly_revenue".into(),
        }),
        3,
    )
    .await
    else {
        panic!()
    };
    assert_eq!(query.rows, Some(shop::LIMITS.rows));
    assert_eq!(query.timeout_ms, Some(10_000));
    let limits = Asked {
        rows: Some(1_000_000),
        timeout_ms: Some(3_600_000),
    }
    .within(Limits {
        rows: 500,
        timeout: Duration::from_secs(10),
    });
    assert_eq!(
        (limits.rows, limits.timeout),
        (500, Duration::from_secs(10))
    );
}

/// Sends `line` to a command-line session of revision `revision`, and
/// reads its answer.
async fn line<G: tabletist_access::Gateway>(
    server: &tabletist_access::Service<G>,
    line: &[u8],
    revision: u32,
) -> Json {
    use tabletist_access::{Origin, Transport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut ours, theirs) = tokio::io::duplex(1 << 20);
    let served = tokio::spawn({
        let server = server.clone();
        async move {
            let origin = Origin {
                transport: Transport::Cli,
                project: None,
            };
            server.serve_cli_at(theirs, origin, revision).await;
        }
    });
    let mut sent = line.to_vec();
    sent.push(b'\n');
    ours.write_all(&sent).await.unwrap();
    let mut answer = Vec::new();
    ours.read_to_end(&mut answer).await.unwrap();
    served.await.unwrap();
    serde_json::from_slice(&answer).unwrap()
}

#[tokio::test]
async fn a_crafted_line_is_refused_before_it_runs() {
    let (shop, monthly) = offering(Level::Published).await;
    let (server, log) = service(&shop);
    let token = &monthly.publication;
    let crafted = [
        // A statement of its own.
        format!(
            r#"{{"op":"run","connection":"{SHOP}","query":"monthly_revenue","publication":"{token}","sql":"DELETE FROM orders"}}"#
        ),
        // Any field the run does not have.
        format!(
            r#"{{"op":"run","connection":"{SHOP}","query":"monthly_revenue","publication":"{token}","params":[1]}}"#
        ),
        // A key twice, at the top, in the values and in what it asks.
        format!(
            r#"{{"op":"run","connection":"{SHOP}","connection":"Other","query":"monthly_revenue","publication":"{token}"}}"#
        ),
        format!(
            r#"{{"op":"run","connection":"{SHOP}","query":"monthly_revenue","publication":"{token}","values":{{"month":{{"text":"2026-12-01"}},"month":{{"text":"2025-02-01"}}}}}}"#
        ),
        format!(
            r#"{{"op":"run","connection":"{SHOP}","query":"monthly_revenue","publication":"{token}","asked":{{"rows":1,"rows":2}}}}"#
        ),
        // A value of another shape.
        format!(
            r#"{{"op":"run","connection":"{SHOP}","query":"monthly_revenue","publication":"{token}","values":{{"month":{{"number":1}}}}}}"#
        ),
        format!(
            r#"{{"op":"run","connection":"{SHOP}","query":"monthly_revenue","publication":"{token}","values":{{"month":{{"text":"2026-12-01","json":1}}}}}}"#
        ),
        format!(
            r#"{{"op":"run","connection":"{SHOP}","query":"monthly_revenue","publication":"{token}","values":{{"month":"2026-12-01"}}}}"#
        ),
        // A key twice in an old request.
        format!(r#"{{"op":"tables","connection":"{SHOP}","connection":"x"}}"#),
    ];
    for crafted in &crafted {
        let answer = line(&server, crafted.as_bytes(), 3).await;
        assert_eq!(answer["answer"], "refused", "{crafted}: {answer}");
        assert_eq!(
            answer["code"],
            code::INVALID_ARGUMENTS,
            "{crafted}: {answer}"
        );
    }
    assert!(shop.reads_begun() == 0 && shop.opened() == 0);
    // An older command line's session cannot ask for one at all.
    let request = serde_json::to_vec(&run_of(&monthly, "2026-12-01")).unwrap();
    let answer = line(&server, &request, 2).await;
    assert_eq!(answer["code"], code::INVALID_ARGUMENTS, "{answer}");
    // Nothing that did not read was a call.
    assert!(entries(&log).await.is_empty());
}

#[tokio::test]
async fn a_discovery_answer_longer_than_a_message_is_refused_whole() {
    let shop = Shop::new();
    let mut monthly = monthly(&shop).await;
    // 30 000 control characters: 30 kB as text, 180 kB as JSON writes
    // each (`\u0001`). Twelve such are under a message as text, and over
    // it as the line the service would write.
    monthly.description = "\u{1}".repeat(30_000);
    let many: Vec<Approved> = (0..12)
        .map(|n| {
            let mut one = monthly.clone();
            one.name = format!("monthly_revenue_{n}");
            one.publication = format!("pub_{n:0>32}");
            one
        })
        .collect();
    let raw: usize = many.iter().map(|one| one.description.len()).sum();
    assert!(raw < tabletist_access::MAX_MESSAGE_BYTES);
    shop.offer(SHOP, &shop.bookshop(), Level::Published, many);
    let listed = refused(
        ask(
            &shop,
            &Request::Queries(QueriesAsked {
                connection: SHOP.into(),
            }),
            3,
        )
        .await,
    );
    assert_eq!(listed.code, code::TOO_LARGE);
    assert!(!listed.message.contains('\u{1}'));
    // One of them fits, and is answered.
    let one = ask(
        &shop,
        &Request::Inspect(InspectAsked {
            connection: SHOP.into(),
            query: "monthly_revenue_3".into(),
        }),
        3,
    )
    .await
    .unwrap();
    assert!(matches!(one, Response::Inspected { .. }));
    let line = serde_json::to_vec(&one).unwrap();
    assert!(line.len() < tabletist_access::MAX_MESSAGE_BYTES);
}

#[tokio::test]
async fn status_counts_a_published_connection_from_revision_three_only() {
    let (shop, _) = offering(Level::Published).await;
    let (server, _log) = service(&shop);
    let status = br#"{"op":"status"}"#;
    // The shop's own connection is Read, and the offered one Published.
    let read = tabletist_access::Gateway::connections(&shop).len();
    for (revision, counted) in [(2, read), (3, read + 1), (4, read + 1)] {
        let answer = line(&server, status, revision).await;
        assert_eq!(
            answer["connections"], counted,
            "revision {revision}: {answer}"
        );
    }
    // A request above the session's revision is a line it did not send.
    let answer = line(&server, status, 1).await;
    assert_eq!(answer["code"], "invalid_arguments", "{answer}");
}

/// A Read connection says it runs published queries only while it has
/// one: with none it is told as it always was.
#[tokio::test]
async fn a_read_connection_offers_queries_only_while_it_has_a_publication() {
    let shop = Shop::new();
    shop.unlist(SHOP);
    let monthly = monthly(&shop).await;
    for (operations, queries) in [(Vec::new(), None), (vec![monthly], Some(true))] {
        shop.offer(SHOP, &shop.bookshop(), Level::Read, operations);
        let Ok(Response::Connections { connections, .. }) =
            ask(&shop, &Request::Connections, 3).await
        else {
            panic!()
        };
        let entry = connections.iter().find(|c| c.name == SHOP).unwrap();
        assert_eq!(entry.capabilities.queries, queries, "connections");
        let capabilities = Request::Capabilities {
            connection: SHOP.into(),
        };
        let Ok(Response::Capabilities { connection }) = ask(&shop, &capabilities, 3).await else {
            panic!()
        };
        assert_eq!(connection.capabilities.queries, queries, "capabilities");
    }
}

/// A command-line session that runs a published query works on its
/// connection from the moment the call comes: a long run shows where it
/// is, though the connection is offered for its published queries only.
#[tokio::test]
async fn a_session_running_a_published_query_shows_its_connection_the_while() {
    let (shop, _) = offering(Level::Published).await;
    let slow = shop::slow(6);
    let mut long = approved("long", "ab", 1, &slow, Vec::new(), Vec::new(), Vec::new());
    long.limits.timeout = Duration::from_millis(1_500);
    shop.publications(SHOP, vec![long.clone()]);
    shop.without_the_databases_timeout();
    let id = tabletist_access::published::published_only(&shop, SHOP)
        .unwrap()
        .listed
        .id;
    let (server, _log) = service(&shop);
    let token = &long.publication;
    let request =
        format!(r#"{{"op":"run","connection":"{SHOP}","query":"long","publication":"{token}"}}"#);
    let running = tokio::spawn({
        let server = server.clone();
        async move { line(&server, request.as_bytes(), 3).await }
    });
    while shop.reads_begun() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let sessions = server.open_sessions();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].connections, [id]);
    running.await.unwrap();
}

/// A decimal on SQLite runs as the number it is, in an aggregate too, and
/// one SQLite would round is refused by its parameter's name, never its
/// value, and nothing runs.
#[tokio::test]
async fn a_decimal_runs_as_its_number_on_sqlite_or_is_refused_unrounded() {
    let (shop, _) = offering(Level::Published).await;
    let amount = Parameter {
        name: "amount".into(),
        kind: ParamType::Decimal,
        description: String::new(),
        nullable: false,
        choices: None,
    };
    let sql = "SELECT customer_id FROM orders GROUP BY customer_id \
               HAVING sum(total) > ? ORDER BY customer_id";
    let columns = columns_of(&shop, sql, vec![Param::Decimal("100".into())]).await;
    let over = approved("over", "ac", 1, sql, vec![amount], vec![0], columns);
    shop.publications(SHOP, vec![over.clone()]);
    let run = |value: &str| {
        Request::Run(RunAsked {
            connection: SHOP.into(),
            query: "over".into(),
            publication: over.publication.clone(),
            values: Values([("amount".to_owned(), Given::Text(value.into()))].into()),
            asked: Asked::default(),
        })
    };
    let Ok(Response::Ran { rows, .. }) = ask(&shop, &run("100"), 3).await else {
        panic!()
    };
    assert!(!rows.rows.is_empty(), "customers who spent over 100");
    let begun = shop.reads_begun();
    let digits = "12345678901234567890.0123456789";
    let said = refused(ask(&shop, &run(digits), 3).await);
    assert_eq!(said.code, code::INVALID_PARAMS, "{}", said.message);
    assert!(said.message.contains("amount"), "{}", said.message);
    assert!(!said.message.contains(digits), "{}", said.message);
    assert_eq!(shop.reads_begun(), begun, "nothing ran for it");
}

/// A connection that offers only its published queries says `queries`
/// only while it has one: with none, then one, then none again, it stays
/// `published`, offers nothing else, and tells nothing of its schema.
#[tokio::test]
async fn a_published_connection_offers_queries_only_while_it_has_a_publication() {
    let shop = Shop::new();
    shop.unlist(SHOP);
    let monthly = monthly(&shop).await;
    for (operations, queries) in [
        (Vec::new(), None),
        (vec![monthly], Some(true)),
        (Vec::new(), None),
    ] {
        shop.offer(SHOP, &shop.bookshop(), Level::Published, operations);
        let Ok(Response::Connections {
            connections,
            published,
            ..
        }) = ask(&shop, &Request::Connections, 3).await
        else {
            panic!()
        };
        assert!(connections.iter().all(|c| c.name != SHOP));
        let entry = published.iter().find(|c| c.name == SHOP).unwrap();
        let capabilities = Request::Capabilities {
            connection: SHOP.into(),
        };
        let Ok(Response::Offered { connection }) = ask(&shop, &capabilities, 3).await else {
            panic!()
        };
        for (info, said) in [(entry, "connections"), (&connection, "capabilities")] {
            assert_eq!(info.access, "published", "{said}");
            assert_eq!(info.capabilities.queries, queries, "{said}");
            let can = &info.capabilities;
            assert!(
                !(can.list_schemas
                    || can.list_tables
                    || can.describe_tables
                    || can.query
                    || can.parameters
                    || can.explain
                    || can.write),
                "{said}"
            );
        }
        // Its schema stays its own, with a publication or without.
        let schemas = Request::Schemas {
            connection: SHOP.into(),
        };
        assert_eq!(
            refused(ask(&shop, &schemas, 3).await).code,
            code::OPERATIONS_ONLY
        );
    }
}
