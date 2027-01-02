use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Mutex;

use serde_json::json;
use tabletist_access::contract::{ParamType, Parameter};
use tabletist_access::tracked::{Consent, Sealed, Sealer};
use tabletist_access::wire::{self, TrackedAsked, Values};
use tabletist_access::{Approved, Asked, Cell, Level, Origin, Tracking, Transport};
use tabletist_db::agent::Tables;
use tabletist_db::{ConnectSpec, Dialect, HostKeys};
use tokio::sync::Notify;

use super::*;
use crate::backend::{Offering, Operation, agentable, offering};
use crate::connections::{
    AgentAccess, Agents as AgentSettings, ConnectionId, PasswordMode, SavedConnection,
};
use crate::env::Environment;
use crate::secrets::{Keyring, SecretError, SecretStore};

const NAME: &str = "Bookshop · dev";

/// Tabletist's access service over one Bookshop, its log and its seal, and
/// what replays its calls.
struct World {
    dir: tempfile::TempDir,
    saved: SavedConnection,
    keep: Consent,
    keyring: Keyring,
    replays: Replays,
    service: Service<AppGateway>,
    /// Whoever serves programs now.
    serving: Arc<Mutex<Option<Service<AppGateway>>>>,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookshop.db");
        tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
        Self::over(dir, saved(&path), Keyring::memory())
    }

    fn over(dir: tempfile::TempDir, saved: SavedConnection, keyring: Keyring) -> Self {
        let kept = Kept {
            log: dir.path().join("agents.sqlite3"),
            days: 30,
        };
        let gateway = AppGateway::new(keyring.clone());
        let keep = Consent::new(true);
        let seal = || CallSeal::new(keyring.clone(), dir.path(), keep.clone());
        let service = Service::with_sealer(
            gateway.clone(),
            Log::open(&kept.log).unwrap().log,
            "0.0.0-test",
            Arc::new(seal()),
        );
        let serving = Arc::new(Mutex::new(Some(service.clone())));
        let serves = Arc::clone(&serving);
        let world = Self {
            replays: Replays {
                kept,
                seal: Arc::new(seal()),
                gateway,
                serves: Arc::new(move || serves.lock().unwrap().clone()),
                unserved: Unavailable::AccessOff,
            },
            dir,
            saved,
            keep,
            keyring,
            service,
            serving,
        };
        world.serve(&world.saved);
        world
    }

    /// Lets programs read `saved`, and nothing else.
    fn serve(&self, saved: &SavedConnection) {
        self.replays
            .gateway
            .set_policy(agentable(std::slice::from_ref(saved)), HostKeys::default());
    }

    /// Offers `operations` on `saved`, at Published.
    fn publish(&self, saved: &SavedConnection, operations: &[Approved]) {
        let offered = Offering {
            agentable: offering(std::slice::from_ref(saved)).remove(0),
            level: Level::Published,
            operations: operations
                .iter()
                .map(|approved| Operation {
                    approved: approved.clone(),
                    attached: Vec::new(),
                })
                .collect(),
        };
        self.replays
            .gateway
            .set_policies(Vec::new(), vec![offered], HostKeys::default());
    }

    /// What a command line is answered.
    async fn ask(&self, request: Request) -> Response {
        let origin = Origin {
            transport: Transport::Cli,
            project: Some("shop".into()),
        };
        self.service
            .serve_request(origin, wire::REVISION, &request, &CancellationToken::new())
            .await
    }

    /// The same, tracked: its answer and its reference.
    async fn tracked(&self, request: Request) -> (Response, Reference) {
        let asked = Request::Tracked(TrackedAsked {
            investigation: tabletist_access::Investigation::parse("renewal-check"),
            reference: true,
            request: Box::new(request),
        });
        match self.ask(asked).await {
            Response::Tracked { call, response } => (*response, call.reference.unwrap()),
            other => panic!("{other:?}"),
        }
    }

    async fn check(&self, reference: &Reference) -> Checked {
        self.replays.check(reference).await
    }

    async fn run(&self, reference: &Reference) -> Result<Answer, NotReplayed> {
        let (result, logged) = self.replays.run(reference, &CancellationToken::new()).await;
        assert!(logged);
        result
    }

    /// Both a check and a run say `why`.
    async fn refused(&self, reference: &Reference, why: Unavailable) {
        assert_eq!(self.check(reference).await.unavailable, Some(why));
        assert_eq!(
            self.run(reference).await,
            Err(NotReplayed::Unavailable(why))
        );
    }

    /// Changes the log's file as another program would.
    fn edit(&self, sql: &str) {
        rusqlite::Connection::open(&self.replays.kept.log)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    async fn logged(&self) -> Vec<Entry> {
        let log = Log::open_to_read(&self.replays.kept.log).unwrap().unwrap();
        log.latest(1_000).await.unwrap()
    }
}

fn saved(path: &Path) -> SavedConnection {
    SavedConnection {
        id: ConnectionId("shop".into()),
        name: "Bookshop".into(),
        group: None,
        environment: Environment::Dev,
        read_only: Some(false),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec: ConnectSpec::sqlite(path),
        agents: AgentSettings {
            access: AgentAccess::Read,
            ..AgentSettings::default()
        },
    }
}

fn query(sql: &str, params: Vec<Json>) -> Request {
    Request::Query {
        connection: NAME.into(),
        sql: sql.into(),
        params,
        asked: Asked::default(),
    }
}

/// `titled`, a published query that takes a title.
fn approved(token: &str) -> Approved {
    Approved {
        publication: format!("pub_{token:0>32}"),
        query: "q1".into(),
        connection: "shop".into(),
        revision: 4,
        name: "titled".into(),
        title: String::new(),
        description: String::new(),
        parameters: vec![Parameter {
            name: "title".into(),
            kind: ParamType::Text,
            description: String::new(),
            nullable: false,
            choices: None,
        }],
        slots: vec![0],
        sql: "SELECT count(*) AS found FROM books WHERE title = ?".into(),
        dialect: Dialect::Sqlite,
        columns: vec![tabletist_access::ApprovedColumn {
            name: "found".into(),
            kind: "number".into(),
        }],
        limits: tabletist_db::agent::Limits {
            rows: 500,
            timeout: Duration::from_secs(10),
        },
    }
}

fn run_of(approved: &Approved, title: &str) -> Request {
    Request::Run(RunAsked {
        connection: NAME.into(),
        query: approved.name.clone(),
        publication: approved.publication.clone(),
        values: Values([("title".to_owned(), Given::Text(title.into()))].into()),
        asked: Asked::default(),
    })
}

/// A statement that takes minutes.
fn slow() -> String {
    let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
    let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
    format!(
        "SELECT count(*) AS n FROM {} WHERE {} < 0",
        tables.join(", "),
        sum.join(" + ")
    )
}

/// An answer without the time it took.
fn told(rows: &Rows) -> Json {
    let mut value = serde_json::to_value(rows).unwrap();
    value.as_object_mut().unwrap().remove("took_ms");
    value
}

fn rows_of(response: &Response) -> &Rows {
    match response {
        Response::Rows { rows } | Response::Ran { rows, .. } => rows,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_replay_answers_what_the_command_line_is_answered() {
    let mut world = World::new();
    world.saved.agents.masked = vec!["customers.email".parse().unwrap()];
    world.serve(&world.saved);
    let request = query(
        "SELECT id, name, email FROM customers WHERE id <= ? ORDER BY id",
        vec![json!(3)],
    );
    let (answered, reference) = world.tracked(request).await;
    let checked = world.check(&reference).await;
    assert_eq!(checked.unavailable, None);
    let call = checked.call.unwrap();
    assert_eq!((&*call.connection, &*call.agent), (NAME, "tabletist CLI"));
    assert_eq!(call.investigation.as_deref(), Some("renewal-check"));
    let again = world.run(&reference).await.unwrap();
    assert_eq!(told(&again.0), told(rows_of(&answered)));
    assert!(again.0.columns[2].masked);
    // And a published query's.
    let approved = approved("a1");
    world.publish(&world.saved, std::slice::from_ref(&approved));
    let (answered, reference) = world.tracked(run_of(&approved, "Dune")).await;
    let again = world.run(&reference).await.unwrap();
    assert_eq!(told(&again.0), told(rows_of(&answered)));
}

#[tokio::test]
async fn every_value_comes_back_exactly() {
    let world = World::new();
    let decimal = "1234567890.123456789012345678901234567890";
    let values = vec![
        json!(i64::MIN),
        json!(i64::MAX),
        json!(0.1),
        json!(5e-324),
        json!(f64::MAX),
        json!(-0.0),
        json!(2.225_073_858_507_201e-308),
        Json::Null,
        json!(true),
        json!("1"),
        json!(1),
        json!(decimal),
    ];
    let sql = format!(
        "SELECT {}",
        (0..values.len())
            .map(|at| format!("? AS v{at}, typeof(?) AS t{at}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let twice: Vec<Json> = values
        .iter()
        .flat_map(|value| [value.clone(), value.clone()])
        .collect();
    let (answered, reference) = world.tracked(query(&sql, twice)).await;
    let again = world.run(&reference).await.unwrap();
    assert_eq!(told(&again.0), told(rows_of(&answered)));
    let row = &again.0.rows[0];
    let bits = |at: usize| match row[at * 2] {
        Cell::Float(value) => value.to_bits(),
        ref other => panic!("{other:?}"),
    };
    assert_eq!(row[0], Cell::Int(i64::MIN));
    assert_eq!(row[2], Cell::Int(i64::MAX));
    for (at, exact) in [
        (2, 0.1),
        (3, 5e-324),
        (4, f64::MAX),
        (5, -0.0),
        (6, 2.225_073_858_507_201e-308),
    ] {
        assert_eq!(bits(at), f64::to_bits(exact), "{at}");
    }
    assert_eq!(row[14], Cell::Null);
    // Text stays text, and a number a number.
    let text = |text: &str| Cell::Text(text.into());
    assert_eq!((&row[18], &row[19]), (&text("1"), &text("text")));
    assert_eq!((&row[20], &row[21]), (&Cell::Int(1), &text("integer")));
    assert_eq!(row[22], text(decimal));
    // And the tab shows each with its type and all of its digits.
    let What::Query { values, .. } = world.check(&reference).await.call.unwrap().what else {
        panic!()
    };
    let shown = |at: usize| (values[at * 2].kind, values[at * 2].text.as_str());
    assert_eq!(shown(1), (ShownKind::Number, "9223372036854775807"));
    assert_eq!(shown(7), (ShownKind::Null, "NULL"));
    assert_eq!(shown(9), (ShownKind::Text, "1"));
    assert_eq!(shown(10), (ShownKind::Number, "1"));
    assert_eq!(shown(11), (ShownKind::Text, decimal));
}

/// Taking no parameters is not the same as having lost them: neither for a
/// query nor for a published run.
#[tokio::test]
async fn a_call_without_values_is_replayed() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT 1 AS n", Vec::new())).await;
    assert!(world.run(&reference).await.is_ok());
    let mut plain = approved("a1");
    plain.parameters.clear();
    plain.slots.clear();
    plain.sql = "SELECT count(*) AS found FROM books GROUP BY id".into();
    world.publish(&world.saved, std::slice::from_ref(&plain));
    let mut request = run_of(&plain, "");
    if let Request::Run(asked) = &mut request {
        asked.values = Values::default();
    }
    let (_, reference) = world.tracked(request).await;
    assert_eq!(world.run(&reference).await.unwrap().0.rows.len(), 12);
}

/// Values no driver is sent, or cut ones, whatever wrote them.
#[tokio::test]
async fn a_value_that_cannot_be_sent_is_not_replayed() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT ? AS n", vec![json!(1)])).await;
    let (mut entry, opened) = world.replays.found(&reference).await.unwrap();
    for (params, why) in [
        ("[18446744073709551615]", Unavailable::Unverified),
        ("[[1]]", Unavailable::Unverified),
        (r#"[{"a":1}]"#, Unavailable::Unverified),
        (r#"{"cut":"[1","bytes":200000}"#, Unavailable::ValuesCut),
    ] {
        entry.params = Some(params.into());
        assert_eq!(
            request_of(&entry, &opened, NAME).err(),
            Some(why),
            "{params}"
        );
    }
    // Cut as it was logged.
    let long = "x".repeat(tabletist_db::agent::MAX_SQL_BYTES + 1);
    let (_, reference) = world
        .tracked(query("SELECT length(?) AS n", vec![json!(long)]))
        .await;
    world.refused(&reference, Unavailable::ValuesCut).await;
}

#[tokio::test]
async fn a_mask_added_since_applies() {
    let mut world = World::new();
    let (answered, reference) = world
        .tracked(query("SELECT email FROM customers WHERE id = 1", vec![]))
        .await;
    assert!(!rows_of(&answered).columns[0].masked);
    world.saved.agents.masked = vec!["customers.email".parse().unwrap()];
    world.serve(&world.saved);
    let again = world.run(&reference).await.unwrap().0;
    assert!(again.columns[0].masked);
    assert_eq!(
        again.rows[0][0],
        Cell::Text(tabletist_db::agent::MASKED.into())
    );
}

#[tokio::test]
async fn a_table_hidden_since_is_refused() {
    let mut world = World::new();
    let (_, reference) = world
        .tracked(query("SELECT email FROM customers", vec![]))
        .await;
    world.saved.agents.tables = Tables::AllExcept(vec!["customers".parse().unwrap()]);
    world.serve(&world.saved);
    // Known only once the statement is checked: the words are a program's.
    assert_eq!(world.check(&reference).await.unavailable, None);
    let Err(NotReplayed::Refused(said)) = world.run(&reference).await else {
        panic!()
    };
    assert!(said.contains("customers"), "{said}");
    assert_eq!(
        world.logged().await[0].code.as_deref(),
        Some("table_hidden")
    );
}

#[tokio::test]
async fn lower_limits_since_apply_and_higher_ones_do_not() {
    let mut world = World::new();
    let mut request = query("SELECT id FROM books", vec![]);
    if let Request::Query { asked, .. } = &mut request {
        asked.rows = Some(5);
    }
    let (_, reference) = world.tracked(request).await;
    for (allowed, answered) in [(3, 3), (5_000, 5)] {
        world.saved.agents.rows = allowed;
        world.serve(&world.saved);
        assert_eq!(
            world.run(&reference).await.unwrap().0.rows.len(),
            answered,
            "{allowed}"
        );
    }
}

#[tokio::test]
async fn access_withdrawn_or_off_blocks_it() {
    let mut world = World::new();
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    // Published is not Read.
    world.publish(&world.saved, &[]);
    world
        .refused(&reference, Unavailable::NoLongerAllowed)
        .await;
    world.saved.agents.access = AgentAccess::Off;
    world.serve(&world.saved);
    world
        .refused(&reference, Unavailable::NoLongerAllowed)
        .await;
    // The call shows all the same: its seal holds.
    assert!(world.check(&reference).await.call.is_some());
    // The service is off, whatever the policy says.
    world.saved.agents.access = AgentAccess::Read;
    world.serve(&world.saved);
    world.serving.lock().unwrap().take().unwrap().stop();
    world.refused(&reference, Unavailable::AccessOff).await;
    // Where another serves, or would, that is not what it says.
    world.replays.unserved = Unavailable::NotServed;
    world.refused(&reference, Unavailable::NotServed).await;
}

/// Runs `reference`, does `then` once its statement is at the database,
/// and says what it came to.
async fn while_it_runs(
    world: &World,
    reference: &Reference,
    then: impl FnOnce(&CancellationToken),
) -> Result<Answer, NotReplayed> {
    let cancel = CancellationToken::new();
    let run = world.replays.run(reference, &cancel);
    tokio::pin!(run);
    // A moment is more than an open of a file takes, and far less than the
    // statement does.
    let early = tokio::time::timeout(Duration::from_millis(400), &mut run).await;
    assert!(early.is_err(), "it ended by itself: {early:?}");
    then(&cancel);
    let (result, logged) = tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .expect("it did not end");
    assert!(logged);
    result
}

/// A call whose statement was quick when it was made and takes minutes now.
async fn slowed(world: &World) -> Reference {
    let path = world.dir.path().join("bookshop.db");
    let change = |sql: &str| {
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    };
    change("CREATE VIEW turning AS SELECT 1 AS n");
    let (_, reference) = world.tracked(query("SELECT n FROM turning", vec![])).await;
    change(&format!(
        "DROP VIEW turning; CREATE VIEW turning AS {}",
        slow()
    ));
    reference
}

#[tokio::test]
async fn access_withdrawn_while_it_runs_ends_it() {
    let world = World::new();
    let reference = slowed(&world).await;
    let mut off = world.saved.clone();
    off.agents.access = AgentAccess::Off;
    let ended = while_it_runs(&world, &reference, |_| world.serve(&off)).await;
    assert!(ended.is_err(), "{ended:?}");
    world.serve(&world.saved);
    let ended = while_it_runs(&world, &reference, |_| world.service.stop()).await;
    assert_eq!(ended, Err(NotReplayed::Unavailable(Unavailable::AccessOff)));
}

#[tokio::test]
async fn a_cancel_stops_it_at_the_database() {
    let world = World::new();
    let reference = slowed(&world).await;
    let ended = while_it_runs(&world, &reference, CancellationToken::cancel).await;
    assert_eq!(ended, Err(NotReplayed::Cancelled));
    assert_eq!(world.logged().await[0].result, "cancelled");
    // Its connection is free for the next call.
    let (answered, _) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    assert_eq!(rows_of(&answered).rows.len(), 1);
    // One cancelled before it began runs nothing.
    let before = world.logged().await.len();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let (ended, _) = world.replays.run(&reference, &cancel).await;
    assert_eq!(ended, Err(NotReplayed::Cancelled));
    assert_eq!(world.logged().await.len(), before);
}

#[tokio::test]
async fn another_target_under_the_same_name_is_refused() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    let other = world.dir.path().join("other.db");
    tabletist_db::fixtures::write_sqlite_bookshop(&other).unwrap();
    let mut moved = world.saved.clone();
    moved.spec = ConnectSpec::sqlite(&other);
    world.serve(&moved);
    world.refused(&reference, Unavailable::TargetChanged).await;
    // Another connection under the name, over the very same file.
    let mut another = world.saved.clone();
    another.id = ConnectionId("another".into());
    world.serve(&another);
    world
        .refused(&reference, Unavailable::NoLongerAllowed)
        .await;
}

#[tokio::test]
async fn a_renamed_connection_is_still_its_own() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    let mut renamed = world.saved.clone();
    renamed.name = "Shop".into();
    world.serve(&renamed);
    assert_eq!(
        world.check(&reference).await.call.unwrap().connection,
        "Shop · dev"
    );
    assert!(world.run(&reference).await.is_ok());
}

#[tokio::test]
async fn a_publication_replaced_or_withdrawn_is_refused() {
    let world = World::new();
    let first = approved("a1");
    world.publish(&world.saved, std::slice::from_ref(&first));
    let (_, reference) = world.tracked(run_of(&first, "Dune")).await;
    assert!(world.run(&reference).await.is_ok());
    let mut second = approved("b2");
    second.revision = 5;
    let mut renamed = first.clone();
    renamed.name = "another".into();
    for now in [vec![second], vec![renamed], Vec::new()] {
        world.publish(&world.saved, &now);
        world
            .refused(&reference, Unavailable::PublicationChanged)
            .await;
    }
    // The owner stopped letting values be kept.
    world.publish(&world.saved, std::slice::from_ref(&first));
    world.keep.set(false).await;
    world
        .refused(&reference, Unavailable::ValuesNotAllowed)
        .await;
}

/// A keyring that says when it is asked for the key, and answers when it is
/// let go on.
struct Slow {
    key: String,
    asked: Arc<Notify>,
    go_on: std::sync::mpsc::Receiver<()>,
}

impl SecretStore for Slow {
    fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
        self.asked.notify_one();
        self.go_on.recv().unwrap();
        Ok(Some(self.key.clone()))
    }
    fn write(&mut self, _: &str, _: &str) -> Result<(), SecretError> {
        panic!("it has a key");
    }
    fn delete(&mut self, _: &str) -> Result<(), SecretError> {
        panic!("nothing is deleted");
    }
}

/// Tabletist's own seal, which says when it has sealed a call.
struct Telling {
    seal: CallSeal,
    sealed: Arc<Notify>,
}

impl Sealer for Telling {
    fn seal<'a>(
        &'a self,
        call: tabletist_access::tracked::Answered<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<Sealed, Withheld>> + Send + 'a>> {
        Box::pin(async move {
            let made = self.seal.seal(call).await;
            assert!(made.is_ok(), "sealed while the owner allows it");
            self.sealed.notify_one();
            made
        })
    }
}

impl World {
    /// The call of `reference` is found, says why it cannot be replayed, and
    /// holds nothing of its values, though the owner allows it by now.
    async fn withheld(&self, reference: &Reference) {
        assert!(self.keep.given().await);
        let log = Log::open_to_read(&self.replays.kept.log).unwrap().unwrap();
        let entry = log.by_reference(reference).await.unwrap().unwrap().entry;
        assert_eq!(entry.result, "ok");
        assert_eq!((&entry.sql, &entry.params), (&None, &None));
        assert_eq!(
            entry.tracking.replay.as_deref(),
            Some(r#"{"v":1,"withheld":"not_allowed"}"#)
        );
        assert_eq!(entry.tracking.seal, None);
        self.refused(reference, Unavailable::ValuesNotAllowed).await;
    }
}

/// A run whose values the owner allowed as it was asked, and not any more
/// once the keyring answered: allowing it again is not for that run.
#[tokio::test]
async fn consent_taken_back_while_the_keyring_is_asked_keeps_no_values() {
    let asked = Arc::new(Notify::new());
    let (go_on, waits) = std::sync::mpsc::channel();
    let keyring = Keyring::start(Slow {
        key: "0a".repeat(32),
        asked: Arc::clone(&asked),
        go_on: waits,
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bookshop.db");
    tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
    let world = World::over(dir, saved(&path), keyring);
    let approved = approved("a1");
    world.publish(&world.saved, std::slice::from_ref(&approved));
    let request = tracked_run(&approved);
    let (answer, ()) = tokio::join!(world.ask(request.clone()), async {
        asked.notified().await;
        world.keep.set(false).await;
        world.keep.set(true).await;
        go_on.send(()).unwrap();
    });
    let Response::Tracked { call, response } = answer else {
        panic!("{answer:?}")
    };
    assert!(matches!(*response, Response::Ran { .. }), "{response:?}");
    assert!(call.recorded && !call.replayable);
    // The replays' own seal asks the keyring for itself.
    go_on.send(()).unwrap();
    world.withheld(&call.reference.unwrap()).await;
    // The next run is under the consent as it is now.
    let (_, next) = world.tracked(run_of(&approved, "Dune")).await;
    assert!(world.run(&next).await.is_ok());
}

/// The same for a run that is sealed and waits for the log, also where its
/// command is gone by then. What the log had before stays as it was.
#[tokio::test]
async fn consent_taken_back_while_a_sealed_call_waits_for_the_log_keeps_no_values() {
    for gone in [false, true] {
        let world = World::new();
        let approved = approved("a1");
        world.publish(&world.saved, std::slice::from_ref(&approved));
        let (_, before) = world.tracked(run_of(&approved, "Dune")).await;
        let sealed = Arc::new(Notify::new());
        let service = Service::with_sealer(
            world.replays.gateway.clone(),
            Log::open(&world.replays.kept.log).unwrap().log,
            "0.0.0-test",
            Arc::new(Telling {
                seal: CallSeal::new(world.keyring.clone(), world.dir.path(), world.keep.clone()),
                sealed: Arc::clone(&sealed),
            }),
        );
        let reader = rusqlite::Connection::open(&world.replays.kept.log).unwrap();
        reader
            .execute_batch("BEGIN; SELECT count(*) FROM calls;")
            .unwrap();
        let origin = Origin {
            transport: Transport::Cli,
            project: None,
        };
        let (request, cancelled) = (tracked_run(&approved), CancellationToken::new());
        let mut asking =
            Box::pin(service.serve_request(origin, wire::REVISION, &request, &cancelled));
        tokio::select! {
            biased;
            answer = &mut asking => panic!("answered before it is in the log: {answer:?}"),
            () = sealed.notified() => {}
        }
        world.keep.set(false).await;
        world.keep.set(true).await;
        let asking = (!gone).then_some(asking);
        reader.execute_batch("COMMIT").unwrap();
        if let Some(asking) = asking {
            let Response::Tracked { call, .. } = asking.await else {
                panic!("not tracked")
            };
            assert!(call.recorded && !call.replayable);
        }
        let entry = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let calls = world.logged().await;
                if calls.len() == 2 {
                    break calls.into_iter().next().unwrap();
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        let entry = entry.await.expect("the call is written all the same");
        let reference = Reference::parse(entry.tracking.reference.as_deref().unwrap()).unwrap();
        assert_ne!(reference, before);
        world.withheld(&reference).await;
        assert!(world.run(&before).await.is_ok(), "{gone}");
    }
}

fn tracked_run(approved: &Approved) -> Request {
    Request::Tracked(TrackedAsked {
        investigation: None,
        reference: true,
        request: Box::new(run_of(approved, "Dune")),
    })
}

/// What the tab is given of a published run: its name and its values.
#[tokio::test]
async fn a_published_run_is_shown_without_its_statement() {
    let world = World::new();
    let approved = approved("a1");
    world.publish(&world.saved, std::slice::from_ref(&approved));
    let (_, reference) = world.tracked(run_of(&approved, "Dune")).await;
    let call = world.check(&reference).await.call.unwrap();
    let What::Run {
        name,
        revision,
        values,
    } = &call.what
    else {
        panic!()
    };
    assert_eq!((&**name, *revision), ("titled", 4));
    assert_eq!(values[0].0, "title");
    assert_eq!(
        (values[0].1.kind, &*values[0].1.text),
        (ShownKind::Param, "Dune")
    );
    assert!(!format!("{call:?}").contains("Dune"));
}

#[tokio::test]
async fn a_row_written_by_hand_is_not_replayed() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    let (mut entry, _) = world.replays.found(&reference).await.unwrap();
    entry.sql = Some("SELECT * FROM customers".into());
    // With the seal of another call, with one made up, with none, and with
    // no word of a replay at all.
    let real = entry.tracking.clone();
    for tracking in [
        real.clone(),
        Tracking {
            seal: Some("00".repeat(32)),
            ..real.clone()
        },
        Tracking {
            seal: None,
            ..real.clone()
        },
        Tracking {
            replay: None,
            seal: None,
            ..real
        },
    ] {
        let forged = Reference::new();
        entry.tracking = Tracking {
            reference: Some(forged.as_str().to_owned()),
            ..tracking
        };
        let log = Log::open(&world.replays.kept.log).unwrap().log;
        log.record(entry.clone()).await.unwrap();
        world.refused(&forged, Unavailable::Unverified).await;
        // Nothing the row says is shown as a call's.
        assert_eq!(world.check(&forged).await.call, None);
    }
}

#[tokio::test]
async fn an_edited_row_is_not_replayed() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT ? AS n", vec![json!(1)])).await;
    for (change, back) in [
        ("sql = 'SELECT 2 + ? AS n'", "sql = 'SELECT ? AS n'"),
        ("params = '[2]'", "params = '[1]'"),
        ("connection_id = 'other'", "connection_id = 'shop'"),
    ] {
        world.edit(&format!("UPDATE calls SET {change}"));
        world.refused(&reference, Unavailable::Unverified).await;
        world.edit(&format!("UPDATE calls SET {back}"));
    }
    assert!(world.run(&reference).await.is_ok());
    // A keyring without a key says so, and another's key makes no row good.
    let mut elsewhere = World::new();
    elsewhere.replays.kept = world.replays.kept.clone();
    elsewhere.refused(&reference, Unavailable::NoKey).await;
    let own = elsewhere.replays.seal.pin("anything").await;
    assert_eq!(own, None);
    elsewhere.tracked(query("SELECT 1 AS n", vec![])).await;
    elsewhere.refused(&reference, Unavailable::Unverified).await;
}

#[tokio::test]
async fn an_expired_call_is_not_found() {
    let mut world = World::new();
    world
        .refused(&Reference::new(), Unavailable::NotInLog)
        .await;
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    // Eight days ago, in a log that keeps thirty and then seven: whether
    // or not the chores ran since.
    let then = oldest(8);
    world.edit(&format!("UPDATE calls SET at_ms = {then}"));
    assert_eq!(
        world.check(&reference).await.unavailable,
        Some(Unavailable::Unverified)
    );
    world.replays.kept.days = 7;
    world.refused(&reference, Unavailable::NotInLog).await;
    // No log at all, and one that cannot be read.
    world.replays.kept.log = world.dir.path().join("none.sqlite3");
    world.refused(&reference, Unavailable::NotInLog).await;
    std::fs::write(
        &world.replays.kept.log,
        "not a database, and long enough to say so".repeat(40),
    )
    .unwrap();
    world.refused(&reference, Unavailable::LogUnread).await;
}

#[tokio::test]
async fn a_call_of_an_older_log_is_not_replayable() {
    let world = World::new();
    // An untracked call has no reference, as every call of an older log.
    world.ask(query("SELECT 1 AS n", vec![])).await;
    let entry = world.logged().await.remove(0);
    assert_eq!(Unavailable::of(&entry), Some(Unavailable::Untracked));
}

#[tokio::test]
async fn proposals_asks_and_replays_are_never_replayable() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    world.run(&reference).await.unwrap();
    let logged = world.logged().await;
    assert_eq!(logged[0].tool, "replay");
    assert_eq!(
        Unavailable::of(&logged[0]),
        Some(Unavailable::NotReplayable)
    );
    // Whatever is tracked and is no read says so, seal or none.
    let (_, described) = world
        .tracked(Request::Describe {
            connection: NAME.into(),
            table: "books".into(),
        })
        .await;
    world.refused(&described, Unavailable::NotReplayable).await;
    // One that did not answer.
    let (_, failed) = world
        .tracked(query("SELECT nothing FROM books", vec![]))
        .await;
    world.refused(&failed, Unavailable::NoAnswer).await;
    for tool in ["propose_changes", "proposal_status", "ask", "replay", "x"] {
        world.edit(&format!("UPDATE calls SET tool = '{tool}'"));
        world.refused(&reference, Unavailable::NotReplayable).await;
    }
}

#[tokio::test]
async fn a_replay_is_logged_without_its_sql() {
    let world = World::new();
    let sql = "SELECT title AS marked_name FROM books WHERE title <> ?";
    let (_, reference) = world.tracked(query(sql, vec![json!("marked-value")])).await;
    world.run(&reference).await.unwrap();
    let entry = world.logged().await.remove(0);
    assert_eq!((&*entry.agent, &*entry.tool), ("Tabletist", "replay"));
    assert_eq!((&*entry.result, entry.rows), ("ok", Some(12)));
    assert_eq!(
        entry.request,
        Some(json!({ "reference": reference }).to_string())
    );
    assert!(entry.tracking.is_empty());
    assert!(!format!("{entry:?}").contains("marked"), "{entry:?}");
    // One the log cannot take says so.
    world
        .edit("CREATE TRIGGER full BEFORE INSERT ON calls BEGIN SELECT RAISE(ABORT, 'full'); END;");
    let (result, logged) = world
        .replays
        .run(&reference, &CancellationToken::new())
        .await;
    assert!(result.is_ok() && !logged);
}

/// It reads the log and the policy: the connection's file may be gone.
#[tokio::test]
async fn a_check_opens_no_database() {
    let world = World::new();
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    world.replays.gateway.close_all();
    std::fs::remove_file(world.dir.path().join("bookshop.db")).unwrap();
    let before = world.logged().await.len();
    assert_eq!(world.check(&reference).await.unavailable, None);
    assert_eq!(world.logged().await.len(), before);
    assert!(world.run(&reference).await.is_err());
}

/// A role whose search path changed on the server: the names of the call
/// would mean other tables. The role is this test's own.
#[tokio::test]
async fn a_changed_search_path_is_refused() {
    let Some(url) = std::env::var("TABLETIST_TEST_PG_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
    else {
        eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
        return;
    };
    let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
    spec.tls = tabletist_db::TlsMode::Disable;
    let owner = tabletist_db::Connection::connect_with(
        &spec,
        &secrets,
        &HostKeys::default(),
        tabletist_db::Access::Writable,
    )
    .await
    .unwrap();
    let as_owner = async |sql: String| {
        let statements = tabletist_db::sql::statements(Dialect::Postgres, &sql);
        let outcome = owner
            .run_script(
                &statements,
                10,
                tabletist_db::ScriptMode::Write,
                &tabletist_db::StopFlag::new(),
            )
            .await
            .unwrap();
        for result in outcome.results {
            if let tabletist_db::StatementOutcome::Error { error, .. } = result.outcome {
                panic!("{error}");
            }
        }
    };
    let role = format!("replayed_{}", std::process::id());
    as_owner(format!("CREATE ROLE {role} LOGIN PASSWORD 'replayed'")).await;
    let keyring = Keyring::memory();
    let mut there = saved(Path::new(""));
    there.spec = spec.clone();
    there.spec.user = role.clone();
    there.password = PasswordMode::Keyring;
    keyring
        .write(
            &crate::secrets::password_account(&there.id),
            crate::secrets::SecretString("replayed".into()),
        )
        .wait()
        .await
        .unwrap();
    let world = World::over(tempfile::tempdir().unwrap(), there, keyring);
    let (_, reference) = world.tracked(query("SELECT 1 AS n", vec![])).await;
    let same = world.run(&reference).await;
    as_owner(format!("ALTER ROLE {role} SET search_path = pg_temp")).await;
    // A new session has it, as one opened after the idle one was closed.
    world.replays.gateway.close_all();
    let changed = world.run(&reference).await;
    world.replays.gateway.close_all();
    as_owner(format!("DROP ROLE {role}")).await;
    assert!(same.is_ok(), "{same:?}");
    assert_eq!(
        changed,
        Err(NotReplayed::Unavailable(Unavailable::ContextChanged))
    );
}
