//! The actor on a SQLite Bookshop of each test's own, through the gateway
//! a program's request reaches: a proposal writes nothing until the person
//! approves it, once; every admission takes a lowering; status is told
//! only while the connection is served as it was.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tabletist_access::Gateway;
use tabletist_access::proposals::{By, ProposalId, Status};
use tabletist_db::agent::{TableName, Tables};
use tabletist_db::proposal::{Change, HookAction, Hooks, Request, Scalar, Step};
use tabletist_db::{ConnectSpec, HostKeys};

use super::*;
use crate::backend::agents::{AppGateway, agentable};
use crate::connections::{
    AgentAccess, Agents as AgentSettings, ConnectionId, PasswordMode, SavedConnection,
};
use crate::env::Environment;
use crate::proposals::{AllowedTable, Limits, Operation, Proposals};
use crate::secrets::Keyring;

const WAIT: Duration = Duration::from_secs(20);

fn bookshop(dir: &Path) -> PathBuf {
    let path = dir.join("shop.sqlite3");
    tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
    path
}

fn grant(limits: Limits) -> Proposals {
    Proposals {
        tables: vec![AllowedTable {
            table: TableName {
                schema: Some("main".into()),
                name: "orders".into(),
            },
            operations: vec![Operation::Update],
        }],
        limits,
    }
}

/// The Bookshop as programs are served it, proposals granted on `orders`.
fn served(path: &Path) -> Agentable {
    let saved = SavedConnection {
        id: ConnectionId("shop".into()),
        name: "Shop".into(),
        group: None,
        environment: Environment::Dev,
        read_only: Some(false),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        spec: ConnectSpec::sqlite(path),
        agents: AgentSettings {
            access: AgentAccess::Read,
            ..AgentSettings::default()
        },
    };
    let mut served = agentable(&[saved]).pop().unwrap();
    served.proposals = Some(grant(Limits::default()));
    served.writable = true;
    served
}

fn gateway(served: &Agentable) -> AppGateway {
    let gateway = AppGateway::new(Keyring::memory());
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    gateway
}

fn program() -> By {
    By::Program {
        session: "s1".into(),
        agent: "test".into(),
        project: None,
        transport: "cli".into(),
    }
}

fn phones_off() -> Request {
    let update = |id: i64, phone: Scalar| Change::Update {
        key: vec![("id".into(), Scalar::Int(id))],
        set: vec![("phone".into(), phone)],
    };
    Request {
        schema: None,
        table: "orders".into(),
        changes: vec![update(12, Scalar::Null), update(11, Scalar::Null)],
    }
}

async fn propose(gateway: &AppGateway, request: &Request) -> Result<ProposalStatus, Refused> {
    let listed = gateway.connections().pop().unwrap();
    gateway
        .propose(
            &listed,
            "Phones of closed orders",
            request,
            &program(),
            &CancellationToken::new(),
        )
        .await
}

fn id_of(told: &ProposalStatus) -> ProposalId {
    ProposalId::parse(&told.proposal).unwrap()
}

fn digest_of(gateway: &AppGateway, id: &ProposalId) -> String {
    gateway.proposals().review(id).unwrap().1
}

/// The status, once it is finished.
async fn finished(gateway: &AppGateway, id: &ProposalId) -> Status {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let status = gateway.proposals().status_now(id).unwrap();
        if status.finished() {
            // And its worker ended.
            if lock(&gateway.proposals().shared.state).running.is_empty() {
                return status;
            }
        }
        assert!(tokio::time::Instant::now() < deadline, "{status:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn phones(path: &Path) -> Vec<Option<String>> {
    let connection = rusqlite::Connection::open(path).unwrap();
    let mut statement = connection
        .prepare("SELECT phone FROM orders ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposal_writes_nothing_until_the_person_approves_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let before = phones(&path);
    let told = propose(&gateway, &phones_off()).await.unwrap();
    assert_eq!(told.status, "pending");
    assert_eq!(told.impact.rows, 2);
    assert_eq!(told.connection, "Shop · dev");
    assert_eq!(phones(&path), before);
    // The preview's session is closed: the file can be held whole at once.
    let holder = rusqlite::Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN EXCLUSIVE; ROLLBACK").unwrap();
    let id = id_of(&told);
    assert_eq!(gateway.proposal(&id).unwrap().status, "pending");
    assert_eq!(
        gateway.approve_proposal(&id, "not the plan shown"),
        Err(NotApproved::NotNow)
    );
    let digest = digest_of(&gateway, &id);
    gateway.approve_proposal(&id, &digest).unwrap();
    assert_eq!(
        gateway.approve_proposal(&id, &digest),
        Err(NotApproved::NotNow)
    );
    assert_eq!(finished(&gateway, &id).await, Status::Committed);
    let after = phones(&path);
    assert_eq!(after[10], None);
    assert_eq!(after[11], None);
    let told = gateway.proposal(&id).unwrap();
    assert_eq!(told.status, "committed");
    assert_eq!(told.outcome.unwrap().rows_written, Some(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_grant_does_not_allow_is_refused_before_anything_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let mut served = served(&path);
    let customers = Request {
        table: "customers".into(),
        ..phones_off()
    };
    let gateway = gateway(&served);
    assert_eq!(
        propose(&gateway, &customers).await.unwrap_err().code,
        code::PROPOSALS_OFF
    );
    served.proposals = None;
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    assert_eq!(
        propose(&gateway, &phones_off()).await.unwrap_err().code,
        code::PROPOSALS_OFF
    );
    served.proposals = Some(grant(Limits::default()));
    served.writable = false;
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    assert_eq!(
        propose(&gateway, &phones_off()).await.unwrap_err().code,
        code::PROPOSALS_OFF
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposal_past_its_time_is_expired_and_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let before = phones(&path);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    gateway
        .proposals()
        .tick_at(Instant::now() + Duration::from_secs(60 * 60 + 1));
    assert_eq!(gateway.proposal(&id).unwrap().status, "expired");
    assert_eq!(
        gateway.approve_proposal(&id, &digest),
        Err(NotApproved::NotNow)
    );
    assert_eq!(phones(&path), before);
}

/// The Bookshop served again with another environment: another grant.
fn lowered(served: &Agentable) -> Agentable {
    Agentable {
        environment: Some("staging".into()),
        ..served.clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grant_changed_and_changed_back_revokes_what_was_made_under_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    gateway.set_policy(vec![lowered(&served)], HostKeys::default());
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    assert_eq!(
        gateway.approve_proposal(&id, &digest),
        Err(NotApproved::NotNow)
    );
    assert_eq!(gateway.proposals().status_now(&id), Some(Status::Revoked));
    // Told, since the connection is served as it was again.
    assert_eq!(gateway.proposal(&id).unwrap().status, "revoked");
}

/// A lowering inside the write, at `step`: before the commit's admission
/// it is rolled back, revoked; at `Committing` it was admitted already,
/// and is committed.
async fn lowered_at(step: Step) -> (Status, Vec<Option<String>>, Vec<Option<String>>) {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let before = phones(&path);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    let lowering = gateway.clone();
    let other = lowered(&served);
    gateway.proposals().set_hooks(Hooks::new(move |at| {
        if at == step {
            lowering.set_policy(vec![other.clone()], HostKeys::default());
        }
        Box::pin(async { HookAction::Go })
    }));
    gateway.approve_proposal(&id, &digest).unwrap();
    let status = finished(&gateway, &id).await;
    (status, before, phones(&path))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lowering_at_each_admission_rolls_back_until_the_commit_is_admitted() {
    for step in [Step::Locked, Step::Reread, Step::Changed] {
        let (status, before, after) = lowered_at(step).await;
        assert_eq!(status, Status::Revoked, "{step:?}");
        assert_eq!(after, before, "{step:?}");
    }
    let (status, before, after) = lowered_at(Step::Committing).await;
    assert_eq!(status, Status::Committed);
    assert_ne!(after, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lowering_while_the_write_waits_for_its_lock_takes_effect_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let before = phones(&path);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    let holder = rusqlite::Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    gateway.approve_proposal(&id, &digest).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(gateway.proposals().status_now(&id), Some(Status::Executing));
    gateway.set_policy(vec![lowered(&served)], HostKeys::default());
    assert_eq!(gateway.proposals().status_now(&id), Some(Status::Revoked));
    holder.execute_batch("ROLLBACK").unwrap();
    assert_eq!(finished(&gateway, &id).await, Status::Revoked);
    assert_eq!(phones(&path), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_approved_proposals_of_one_row_write_one_and_find_the_other_stale() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let one = Request {
        changes: vec![Change::Update {
            key: vec![("id".into(), Scalar::Int(11))],
            set: vec![("phone".into(), Scalar::Text("+1 555 0001".into()))],
        }],
        ..phones_off()
    };
    let first = id_of(&propose(&gateway, &one).await.unwrap());
    let second = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let (first_digest, second_digest) = (digest_of(&gateway, &first), digest_of(&gateway, &second));
    gateway.approve_proposal(&first, &first_digest).unwrap();
    gateway.approve_proposal(&second, &second_digest).unwrap();
    let ended = [
        finished(&gateway, &first).await,
        finished(&gateway, &second).await,
    ];
    assert!(ended.contains(&Status::Committed), "{ended:?}");
    assert!(ended.contains(&Status::Stale), "{ended:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn status_is_told_only_while_the_connection_is_served_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    assert!(gateway.proposal(&id).is_ok());
    let unknown = |gateway: &AppGateway| gateway.proposal(&id).unwrap_err().code;
    // Another environment.
    gateway.set_policy(vec![lowered(&served)], HostKeys::default());
    assert_eq!(unknown(&gateway), code::UNKNOWN_PROPOSAL);
    // The table hidden.
    let mut hidden = served.clone();
    hidden.sources = tabletist_db::agent::Sources::person(
        Tables::AllExcept(vec!["orders".parse().unwrap()]),
        Vec::new(),
    );
    gateway.set_policy(vec![hidden], HostKeys::default());
    assert_eq!(unknown(&gateway), code::UNKNOWN_PROPOSAL);
    // Not served at all, or to another target.
    gateway.set_policy(Vec::new(), HostKeys::default());
    assert_eq!(unknown(&gateway), code::UNKNOWN_PROPOSAL);
    let elsewhere = Agentable {
        spec: ConnectSpec::sqlite(dir.path().join("other.sqlite3")),
        ..served.clone()
    };
    gateway.set_policy(vec![elsewhere], HostKeys::default());
    assert_eq!(unknown(&gateway), code::UNKNOWN_PROPOSAL);
    // No longer writable, or another password command: the same.
    let read_only = Agentable {
        writable: false,
        ..served.clone()
    };
    gateway.set_policy(vec![read_only], HostKeys::default());
    assert_eq!(unknown(&gateway), code::UNKNOWN_PROPOSAL);
    let commanded = Agentable {
        password: PasswordMode::Command,
        password_command: vec!["pass".into(), "show".into(), "shop".into()],
        ..served.clone()
    };
    gateway.set_policy(vec![commanded], HostKeys::default());
    assert_eq!(unknown(&gateway), code::UNKNOWN_PROPOSAL);
    // Served as it was again: told, revoked by the changes between.
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    assert_eq!(gateway.proposal(&id).unwrap().status, "revoked");
    // An id that is no proposal's is told the same.
    assert_eq!(
        gateway.proposal(&ProposalId::new()).unwrap_err().code,
        code::UNKNOWN_PROPOSAL
    );
}

/// The grant withdrawn, or the guards changed with the table still
/// visible: the connection is the same one, the proposal is revoked, and a
/// program that may read the connection is told so.
#[tokio::test(flavor = "multi_thread")]
async fn a_withdrawn_grant_is_told_as_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let withdrawn = Agentable {
        proposals: None,
        ..served.clone()
    };
    gateway.set_policy(vec![withdrawn], HostKeys::default());
    let told = gateway.proposal(&id).unwrap();
    assert_eq!(told.status, "revoked");
    assert_eq!(told.outcome.unwrap().code, "policy_changed");
    // Granted again, then another table hidden: orders is visible still.
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    let other = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let mut guarded = served.clone();
    guarded.sources = tabletist_db::agent::Sources::person(
        Tables::AllExcept(vec!["customers".parse().unwrap()]),
        Vec::new(),
    );
    gateway.set_policy(vec![guarded], HostKeys::default());
    assert_eq!(gateway.proposal(&other).unwrap().status, "revoked");
}

#[tokio::test(flavor = "multi_thread")]
async fn previews_and_pending_proposals_are_bounded_by_the_grant() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let mut served = served(&path);
    served.proposals = Some(grant(Limits {
        pending: 1,
        ..Limits::default()
    }));
    let gateway = gateway(&served);
    propose(&gateway, &phones_off()).await.unwrap();
    assert_eq!(
        propose(&gateway, &phones_off()).await.unwrap_err().code,
        code::QUEUE_FULL
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_step_is_logged_with_counts_and_codes_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let log = tabletist_access::Log::open_to_write(&dir.path().join("calls.sqlite3")).unwrap();
    let gateway = gateway(&served(&path));
    gateway.proposals().set_log(Some(log.clone()));
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    gateway.approve_proposal(&id, &digest).unwrap();
    assert_eq!(finished(&gateway, &id).await, Status::Committed);
    let deadline = tokio::time::Instant::now() + WAIT;
    let entries = loop {
        let entries = log.latest(10).await.unwrap();
        if entries.len() >= 3 || tokio::time::Instant::now() > deadline {
            break entries;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(entries.len(), 3);
    let written = format!("{entries:?}");
    for never in ["orders", "phone", "Phones of closed", &digest, "main"] {
        assert!(!written.contains(never), "{never}: {written}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_whose_answer_was_lost_is_uncertain_never_failed() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    gateway.proposals().set_hooks(Hooks::new(|at| {
        Box::pin(async move {
            match at {
                Step::Committing => HookAction::LoseCommitAnswer,
                Step::Locked | Step::Reread | Step::Changed => HookAction::Go,
            }
        })
    }));
    gateway.approve_proposal(&id, &digest).unwrap();
    assert_eq!(finished(&gateway, &id).await, Status::Uncertain);
    let told = gateway.proposal(&id).unwrap();
    assert_eq!(told.status, "uncertain");
    assert_eq!(told.outcome.unwrap().code, "no_answer");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_stopped_while_it_waits_for_its_lock_rolls_back_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let before = phones(&path);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    let holder = rusqlite::Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    gateway.approve_proposal(&id, &digest).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let stopped = std::time::Instant::now();
    gateway.proposals().stop(&id);
    assert_eq!(finished(&gateway, &id).await, Status::Failed);
    // Not after the lock's five seconds.
    assert!(
        stopped.elapsed() < Duration::from_secs(4),
        "{:?}",
        stopped.elapsed()
    );
    holder.execute_batch("ROLLBACK").unwrap();
    assert_eq!(phones(&path), before);
    let told = gateway.proposal(&id).unwrap();
    assert_eq!(told.outcome.unwrap().code, "cancelled");
}

/// A write out of its time before its commit is admitted: never
/// committed, even where its last step and its timer end together.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_past_its_time_is_never_admitted_to_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let before = phones(&path);
    gateway
        .proposals()
        .set_write_time(Duration::from_millis(300));
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    gateway.proposals().set_hooks(Hooks::new(|at| {
        // Blocks its thread: the timer and the step are ready at once.
        if at == Step::Changed {
            std::thread::sleep(Duration::from_millis(500));
        }
        Box::pin(async { HookAction::Go })
    }));
    gateway.approve_proposal(&id, &digest).unwrap();
    assert_eq!(finished(&gateway, &id).await, Status::Failed);
    assert_eq!(
        gateway.proposal(&id).unwrap().outcome.unwrap().code,
        "timeout"
    );
    assert_eq!(phones(&path), before);
}
