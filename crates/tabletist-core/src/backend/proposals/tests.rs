//! The actor on a SQLite Bookshop of each test's own, through the gateway
//! a program's request reaches: a proposal writes nothing until the person
//! approves it, once; every admission takes a lowering; status is told
//! only while the connection is served as it was.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tabletist_access::Gateway;
use tabletist_access::proposals::{By, ProposalId, Status};
use tabletist_db::agent::{TableName, Tables};
use tabletist_db::proposal::{
    Change, HookAction, Hooks, Proposal, Request, Scalar, SqlRequest, Step,
};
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

pub(crate) fn bookshop(dir: &Path) -> PathBuf {
    let path = dir.join("shop.sqlite3");
    tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
    path
}

pub(crate) fn grant(limits: Limits) -> Proposals {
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
pub(crate) fn served(path: &Path) -> Agentable {
    let saved = SavedConnection {
        id: ConnectionId("shop".into()),
        name: "Shop".into(),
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
    };
    let mut served = agentable(&[saved]).pop().unwrap();
    served.proposals = Some(grant(Limits::default()));
    served.writable = true;
    served
}

/// A gateway serving `served`, programmatic access on (as the service's
/// start turns it on).
pub(crate) fn gateway(served: &Agentable) -> AppGateway {
    let gateway = AppGateway::new(Keyring::memory());
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    gateway.set_serving(true);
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

pub(crate) fn phones_off() -> Request {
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

pub(crate) async fn propose(
    gateway: &AppGateway,
    request: &Request,
) -> Result<ProposalStatus, Refused> {
    propose_as(gateway, &Proposal::Changes(request.clone())).await
}

async fn propose_as(gateway: &AppGateway, proposal: &Proposal) -> Result<ProposalStatus, Refused> {
    let listed = gateway.connections().pop().unwrap();
    gateway
        .propose(
            &listed,
            "Phones of closed orders",
            proposal,
            &program(),
            &CancellationToken::new(),
        )
        .await
}

pub(crate) fn id_of(told: &ProposalStatus) -> ProposalId {
    ProposalId::parse(&told.proposal).unwrap()
}

pub(crate) fn digest_of(gateway: &AppGateway, id: &ProposalId) -> String {
    gateway.proposals().review(id).unwrap().1
}

/// The status, once it is finished.
pub(crate) async fn finished(gateway: &AppGateway, id: &ProposalId) -> Status {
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

pub(crate) fn phones(path: &Path) -> Vec<Option<String>> {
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

/// A program that sends its proposal again has made another: each waits for
/// an approval of its own, and what one wrote is not written twice.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_proposal_sent_twice_is_two_to_approve() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let first = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let second = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    assert_ne!(first, second);
    let digest = digest_of(&gateway, &first);
    gateway.approve_proposal(&first, &digest).unwrap();
    assert_eq!(finished(&gateway, &first).await, Status::Committed);
    assert_eq!(gateway.proposal(&second).unwrap().status, "pending");
    let digest = digest_of(&gateway, &second);
    gateway.approve_proposal(&second, &digest).unwrap();
    assert_eq!(finished(&gateway, &second).await, Status::Stale);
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

/// The connection moved to 1Password with a proposal waiting: it is no
/// program's any more, and approving it writes nothing. Given to the
/// gateway with its grant all the same, no proposal opens it.
#[tokio::test(flavor = "multi_thread")]
async fn a_move_to_1password_revokes_what_waits_and_takes_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let before = phones(&path);
    let served = served(&path);
    let moved = Agentable {
        password: PasswordMode::OnePassword,
        ..served.clone()
    };
    for policy in [Vec::new(), vec![moved.clone()]] {
        let gateway = gateway(&served);
        let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
        let digest = digest_of(&gateway, &id);
        gateway.set_policy(policy, HostKeys::default());
        assert_eq!(
            gateway.proposal(&id).unwrap_err().code,
            code::UNKNOWN_PROPOSAL
        );
        assert!(gateway.approve_proposal(&id, &digest).is_err());
        assert_eq!(finished(&gateway, &id).await, Status::Revoked);
    }
    let gateway = gateway(&moved);
    assert!(propose(&gateway, &phones_off()).await.is_err());
    assert_eq!(phones(&path), before);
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

/// Programmatic access turned off: every proposal not yet committing is
/// revoked, a write blocked on its lock stopped and rolled back, and
/// nothing is made, approved or told while it is off, a policy refreshed
/// meanwhile included. Turned on again, what was made before stays
/// revoked (off and on is a change, as A to B to A is), and a new one is
/// made.
#[tokio::test(flavor = "multi_thread")]
async fn access_turned_off_revokes_and_refuses_until_it_is_on_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let before = phones(&path);
    let pending = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let writing = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &writing);
    let waiting = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let waiting_digest = digest_of(&gateway, &waiting);
    let pending_digest = digest_of(&gateway, &pending);
    let holder = rusqlite::Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    gateway.approve_proposal(&writing, &digest).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        gateway.proposals().status_now(&writing),
        Some(Status::Executing)
    );
    // Approved, behind the blocked write in its connection's turn.
    gateway.approve_proposal(&waiting, &waiting_digest).unwrap();
    let waits = gateway.proposals().status_now(&waiting);
    let stopped = std::time::Instant::now();
    gateway.set_serving(false);
    assert_eq!(
        gateway.proposals().status_now(&waiting),
        Some(Status::Revoked),
        "{waits:?}"
    );
    assert_eq!(
        gateway.proposals().status_now(&pending),
        Some(Status::Revoked)
    );
    assert_eq!(
        gateway.proposals().status_now(&writing),
        Some(Status::Revoked)
    );
    assert_eq!(finished(&gateway, &writing).await, Status::Revoked);
    assert_eq!(finished(&gateway, &waiting).await, Status::Revoked);
    assert!(stopped.elapsed() < Duration::from_secs(4));
    holder.execute_batch("ROLLBACK").unwrap();
    assert_eq!(phones(&path), before);
    // Off: a policy refreshed grants nothing.
    gateway.set_policy(vec![served.clone()], HostKeys::default());
    assert_eq!(
        propose(&gateway, &phones_off()).await.unwrap_err().code,
        code::PROPOSALS_OFF
    );
    assert_eq!(
        gateway.proposal(&pending).unwrap_err().code,
        code::UNKNOWN_PROPOSAL
    );
    assert_eq!(
        gateway.approve_proposal(&pending, &pending_digest),
        Err(NotApproved::NotNow)
    );
    // On again: the old ones are told as revoked, never approved.
    gateway.set_serving(true);
    assert_eq!(gateway.proposal(&pending).unwrap().status, "revoked");
    assert_eq!(
        gateway.approve_proposal(&pending, &pending_digest),
        Err(NotApproved::NotNow)
    );
    let fresh = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let fresh_digest = digest_of(&gateway, &fresh);
    gateway.approve_proposal(&fresh, &fresh_digest).unwrap();
    assert_eq!(finished(&gateway, &fresh).await, Status::Committed);
}

/// A preview under way while access is turned off and on again is never
/// held, nor told what it read: its epoch is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_preview_overtaken_by_a_restart_is_refused() {
    // One that would be held, and one that would be told a row it read is
    // not there: both are told only that proposals are off.
    let unknown_row = Request {
        changes: vec![Change::Update {
            key: vec![("id".into(), Scalar::Int(999_999))],
            set: vec![("phone".into(), Scalar::Null)],
        }],
        ..phones_off()
    };
    for request in [phones_off(), unknown_row] {
        let dir = tempfile::tempdir().unwrap();
        let path = bookshop(dir.path());
        let gateway = gateway(&served(&path));
        // Readers wait while another holds the file whole.
        let holder = rusqlite::Connection::open(&path).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let proposing = tokio::spawn({
            let gateway = gateway.clone();
            async move { propose(&gateway, &request).await }
        });
        // Its preview counted: read after the epoch, which it has then.
        let deadline = tokio::time::Instant::now() + WAIT;
        while lock(&gateway.proposals().shared.state)
            .store
            .reading("shop")
            == 0
        {
            assert!(tokio::time::Instant::now() < deadline, "no preview began");
            tokio::task::yield_now().await;
        }
        gateway.set_serving(false);
        gateway.set_serving(true);
        holder.execute_batch("ROLLBACK").unwrap();
        let answer = proposing.await.unwrap().unwrap_err();
        assert_eq!(answer.code, code::PROPOSALS_OFF, "{}", answer.message);
        assert!(lock(&gateway.proposals().shared.state).kept.is_empty());
    }
}

/// The environment as the backend reads it from the saved connection:
/// one that takes no proposals is refused, whatever grant it is given.
#[tokio::test(flavor = "multi_thread")]
async fn an_environment_that_takes_no_proposals_is_refused_in_the_backend() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let saved = SavedConnection {
        id: ConnectionId("shop".into()),
        name: "Shop".into(),
        group: None,
        environment: Environment::Production,
        read_only: Some(false),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec: ConnectSpec::sqlite(&path),
        agents: AgentSettings {
            access: AgentAccess::Read,
            ..AgentSettings::default()
        },
    };
    let mut production = agentable(&[saved]).pop().unwrap();
    assert!(!production.takes_proposals);
    production.proposals = Some(grant(Limits::default()));
    production.writable = true;
    let gateway = gateway(&production);
    assert_eq!(
        propose(&gateway, &phones_off()).await.unwrap_err().code,
        code::PROPOSALS_OFF
    );
}

/// The connection's effective limits are part of what its proposals are
/// bound to; so is the SSH trust of one that goes through SSH.
#[tokio::test(flavor = "multi_thread")]
async fn limits_and_ssh_trust_are_bound() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let mut slower = served.clone();
    slower.limits.timeout += Duration::from_secs(1);
    gateway.set_policy(vec![slower], HostKeys::default());
    assert_eq!(gateway.proposals().status_now(&id), Some(Status::Revoked));
    // Trust changes nothing of a connection with no SSH; everything of
    // one with it.
    let mut trusted = HostKeys::default();
    trusted.trust("bastion.example", 22, "SHA256:abc");
    assert_eq!(
        Grant::of(&served, &HostKeys::default()),
        Grant::of(&served, &trusted)
    );
    let mut tunnelled = served.clone();
    tunnelled.spec.ssh = Some(tabletist_db::SshSpec {
        host: "bastion.example".into(),
        port: None,
        user: "me".into(),
        auth: tabletist_db::SshAuth::Agent,
    });
    assert_ne!(
        Grant::of(&tunnelled, &HostKeys::default()),
        Grant::of(&tunnelled, &trusted)
    );
}

/// Every component of what a connection reaches moves its target's
/// digest; nothing of it is lost in the spec's serialization.
#[test]
fn each_part_of_the_target_moves_its_digest() {
    let dir = tempfile::tempdir().unwrap();
    let base = served(&dir.path().join("a.sqlite3"));
    let digest = |agentable: &Agentable| Served::of(agentable).target;
    let mut changed = Vec::new();
    let mut each = |change: &dyn Fn(&mut Agentable)| {
        let mut other = base.clone();
        change(&mut other);
        changed.push(digest(&other));
    };
    each(&|a| a.spec.host = "elsewhere".into());
    each(&|a| a.spec.port = 6543);
    each(&|a| a.spec.user = "other".into());
    each(&|a| a.spec.database = "other".into());
    each(&|a| a.spec.sqlite_path = Some("/elsewhere.db".into()));
    each(&|a| a.spec.ca_file = Some("/ca.pem".into()));
    each(&|a| {
        a.spec.ssh = Some(tabletist_db::SshSpec {
            host: "bastion.example".into(),
            port: None,
            user: "me".into(),
            auth: tabletist_db::SshAuth::Agent,
        })
    });
    each(&|a| a.password = PasswordMode::Keyring);
    each(&|a| a.ssh_secret = PasswordMode::Keyring);
    each(&|a| a.password_command = vec!["pass".into()]);
    for one in &changed {
        assert_ne!(*one, digest(&base));
    }
    let base_digest = digest(&base);
    assert!(!base_digest.contains("a.sqlite3"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desktop_is_told_each_change_and_reviews_only_what_waits() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let served = served(&path);
    let gateway = gateway(&served);
    let actor = gateway.proposals();
    let mut changes = actor.changes();
    let told = propose(&gateway, &phones_off()).await.unwrap();
    let id = id_of(&told);
    assert!(changes.has_changed().unwrap(), "an arrival is told");
    changes.borrow_and_update();
    let cards = actor.cards();
    assert_eq!(cards.len(), 1);
    let card = &cards[0];
    assert_eq!(card.id, id);
    assert_eq!(card.rows, 2);
    assert_eq!(card.status, Status::Pending);
    assert_eq!(card.table.name, "orders");
    // Its Debug says counts, never a value or the reason.
    let debug = format!("{card:?}");
    assert!(
        !debug.contains("orders") && !debug.contains("Phones"),
        "{debug}"
    );
    let review = actor
        .review_of(&id)
        .expect("a pending proposal is reviewed");
    assert_eq!(review.card.digest, digest_of(&gateway, &id));
    assert_eq!(review.reason, "Phones of closed orders");
    assert_eq!(review.target.engine, "SQLite");
    assert_eq!(
        review.target.database.as_deref(),
        Some(path.to_str().unwrap())
    );
    assert_eq!(review.rows.len(), 2);
    assert_eq!(review.sent.len(), 2);
    // What will run, in order, each statement with its values.
    let writes: Vec<_> = review
        .statements
        .iter()
        .filter(|statement| statement.step == crate::proposals::review::Step::Write)
        .collect();
    assert_eq!(writes.len(), 2);
    assert!(writes.iter().all(|write| write.text.starts_with("UPDATE")));
    assert!(writes.iter().all(|write| !write.params.is_empty()));
    let debug = format!("{review:?}");
    assert!(
        !debug.contains("Phones") && !debug.contains("UPDATE"),
        "{debug}"
    );
    // A rejection of another plan than the one shown takes nothing.
    assert_eq!(
        actor.reject(&id, "not the plan shown"),
        Err(NotApproved::NotNow)
    );
    assert_eq!(actor.status_now(&id), Some(Status::Pending));
    actor.reject(&id, &review.card.digest).unwrap();
    assert!(changes.has_changed().unwrap(), "a rejection is told");
    assert_eq!(actor.status_now(&id), Some(Status::Rejected));
    assert_eq!(actor.cards()[0].status, Status::Rejected);
    // Finished, its rows and statements are no longer given.
    assert!(actor.review_of(&id).is_none());
    assert_eq!(
        phones(&path),
        phones(&bookshop(tempfile::tempdir().unwrap().path()))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_statement_is_shown_as_sent_and_written_row_by_row_once_approved() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let text = "UPDATE orders SET phone = NULL WHERE customer_id = ? AND id < ?";
    let told = propose_as(
        &gateway,
        &Proposal::Sql(SqlRequest {
            text: text.into(),
            params: vec![Scalar::Int(8), Scalar::Int(12)],
        }),
    )
    .await
    .unwrap();
    assert_eq!(told.status, "pending");
    assert_eq!(told.impact.operation, "update");
    assert_eq!(told.impact.rows, 2);
    let id = id_of(&told);
    let digest = digest_of(&gateway, &id);
    let review = gateway.proposals().review_of(&id).unwrap();
    // As sent, exactly, each value with the column it stands for.
    let sql = review.sql.as_ref().unwrap();
    assert_eq!(sql.text, text);
    assert_eq!(
        sql.params,
        [
            (tabletist_db::Value::Int(8), vec!["customer_id".to_owned()]),
            (tabletist_db::Value::Int(12), vec!["id".to_owned()]),
        ]
    );
    // What runs: keyed writes, never the statement.
    assert!(
        review
            .statements
            .iter()
            .all(|statement| statement.text != text)
    );
    assert_eq!(
        review
            .statements
            .iter()
            .filter(|statement| statement.step == crate::proposals::review::Step::Write)
            .count(),
        2
    );
    gateway.approve_proposal(&id, &digest).unwrap();
    assert_eq!(finished(&gateway, &id).await, Status::Committed);
    let after = phones(&path);
    assert_eq!(after[2], None);
    assert_eq!(after[10], None);
}

/// `customers` granted `operations`, beside `orders`.
fn customers_granted(path: &Path, operations: &[Operation]) -> Agentable {
    let mut served = served(path);
    let mut grant = grant(Limits::default());
    grant.tables.push(AllowedTable {
        table: TableName {
            schema: Some("main".into()),
            name: "customers".into(),
        },
        operations: operations.to_vec(),
    });
    served.proposals = Some(grant);
    served
}

fn customers(changes: Vec<Change>) -> Proposal {
    Proposal::Changes(Request {
        schema: None,
        table: "customers".into(),
        changes,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn each_operation_of_a_batch_is_granted_on_its_own_and_written_together() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let insert = Change::Insert {
        values: vec![
            ("id".into(), Scalar::Int(40)),
            ("name".into(), Scalar::Text("Forty".into())),
            ("email".into(), Scalar::Text("forty@example.com".into())),
            ("phone".into(), Scalar::Null),
        ],
    };
    let update = Change::Update {
        key: vec![("id".into(), Scalar::Int(2))],
        set: vec![("phone".into(), Scalar::Null)],
    };
    let batch = customers(vec![insert, update]);
    // Updates alone granted: the insert is refused, nothing held.
    let gateway = gateway(&customers_granted(&path, &[Operation::Update]));
    assert_eq!(
        propose_as(&gateway, &batch).await.unwrap_err().code,
        code::PROPOSALS_OFF
    );
    let gateway = self::gateway(&customers_granted(
        &path,
        &[Operation::Insert, Operation::Update],
    ));
    let told = propose_as(&gateway, &batch).await.unwrap();
    assert_eq!(told.impact.operation, "mixed");
    assert_eq!(told.impact.rows, 2);
    let id = id_of(&told);
    let digest = digest_of(&gateway, &id);
    let review = gateway.proposals().review_of(&id).unwrap();
    assert_eq!(
        review.card.operations,
        [(Operation::Insert, 1), (Operation::Update, 1)]
    );
    let operations: Vec<Operation> = review.rows.iter().map(|row| row.operation).collect();
    assert_eq!(operations, [Operation::Update, Operation::Insert]);
    assert!(review.rows[1].before.is_none());
    assert!(review.sql.is_none());
    gateway.approve_proposal(&id, &digest).unwrap();
    assert_eq!(finished(&gateway, &id).await, Status::Committed);
    let connection = rusqlite::Connection::open(&path).unwrap();
    let name: String = connection
        .query_row("SELECT name FROM customers WHERE id = 40", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(name, "Forty");
    let phone: Option<String> = connection
        .query_row("SELECT phone FROM customers WHERE id = 2", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(phone, None);
}

/// The log's entries of `id`'s steps once there are `steps` of them, by
/// their events' names: each one's event and its counts of each kind.
/// Each step is written to the log on a task of its own, so the log's
/// order is not the steps'.
async fn logged_counts(
    log: &tabletist_access::Log,
    id: &ProposalId,
    steps: usize,
) -> Vec<(String, serde_json::Value)> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let mut steps_of: Vec<(String, serde_json::Value)> = log
            .latest(50)
            .await
            .unwrap()
            .into_iter()
            .filter(|entry| entry.tool == tabletist_access::proposals::EVENT_TOOL)
            .filter_map(|entry| {
                let request: serde_json::Value =
                    serde_json::from_str(entry.request.as_deref()?).ok()?;
                (request["proposal"] == id.as_str()).then(|| {
                    (
                        request["event"].as_str().unwrap().to_owned(),
                        request["operations"].clone(),
                    )
                })
            })
            .collect();
        if steps_of.len() >= steps || tokio::time::Instant::now() > deadline {
            steps_of.sort_by(|a, b| a.0.cmp(&b.0));
            return steps_of;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A customer no order names, so a delete of it is taken.
fn lone_customer(path: &Path, id: i64) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO customers (id, name, email, phone) VALUES (?1, 'Lone', 'lone@example.com', NULL)",
            [id],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_is_logged_as_a_delete_at_every_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    lone_customer(&path, 50);
    let log = tabletist_access::Log::open_to_write(&dir.path().join("calls.sqlite3")).unwrap();
    let gateway = gateway(&customers_granted(&path, &[Operation::Delete]));
    gateway.proposals().set_log(Some(log.clone()));
    let delete = Change::Delete {
        key: vec![("id".into(), Scalar::Int(50))],
    };
    let told = propose_as(&gateway, &customers(vec![delete]))
        .await
        .unwrap();
    assert_eq!(told.impact.operation, "delete");
    let id = id_of(&told);
    let digest = digest_of(&gateway, &id);
    gateway.proposals().reject(&id, &digest).unwrap();
    let deleting = serde_json::json!({"insert": 0, "update": 0, "delete": 1});
    assert_eq!(
        logged_counts(&log, &id, 2).await,
        [
            ("rejected".to_owned(), deleting.clone()),
            ("submitted".to_owned(), deleting),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mixed_batch_is_logged_by_kind_through_its_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    lone_customer(&path, 50);
    let log = tabletist_access::Log::open_to_write(&dir.path().join("calls.sqlite3")).unwrap();
    let gateway = gateway(&customers_granted(
        &path,
        &[Operation::Insert, Operation::Update, Operation::Delete],
    ));
    gateway.proposals().set_log(Some(log.clone()));
    let batch = customers(vec![
        Change::Insert {
            values: vec![
                ("id".into(), Scalar::Int(40)),
                ("name".into(), Scalar::Text("Forty".into())),
                ("email".into(), Scalar::Text("forty@example.com".into())),
                ("phone".into(), Scalar::Null),
            ],
        },
        Change::Update {
            key: vec![("id".into(), Scalar::Int(2))],
            set: vec![("phone".into(), Scalar::Null)],
        },
        Change::Update {
            key: vec![("id".into(), Scalar::Int(3))],
            set: vec![("phone".into(), Scalar::Null)],
        },
        Change::Delete {
            key: vec![("id".into(), Scalar::Int(50))],
        },
    ]);
    let told = propose_as(&gateway, &batch).await.unwrap();
    assert_eq!(told.impact.operation, "mixed");
    assert_eq!(told.impact.rows, 4);
    let id = id_of(&told);
    let digest = digest_of(&gateway, &id);
    gateway.approve_proposal(&id, &digest).unwrap();
    assert_eq!(finished(&gateway, &id).await, Status::Committed);
    let counts = serde_json::json!({"insert": 1, "update": 2, "delete": 1});
    assert_eq!(
        logged_counts(&log, &id, 3).await,
        [
            ("approved".to_owned(), counts.clone()),
            ("committed".to_owned(), counts.clone()),
            ("submitted".to_owned(), counts),
        ]
    );
    let left: i64 = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM customers WHERE id = 50", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(left, 0);
}

/// The steps of `id` in `log` once there are `steps` of them, in the order
/// they were written.
async fn logged_in_order(
    log: &tabletist_access::Log,
    id: &ProposalId,
    steps: usize,
) -> Vec<String> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let mut events: Vec<String> = log
            .latest(50)
            .await
            .unwrap()
            .into_iter()
            .filter_map(|entry| {
                let request: serde_json::Value =
                    serde_json::from_str(entry.request.as_deref()?).ok()?;
                (request["proposal"] == id.as_str())
                    .then(|| request["event"].as_str().unwrap().to_owned())
            })
            .collect();
        if events.len() >= steps || tokio::time::Instant::now() > deadline {
            // The newest first.
            events.reverse();
            return events;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A write admitted to commit goes on when access stops, and its end is
/// logged where it began, in order after its other steps, though the
/// service's log was let go and another taken meanwhile; what was pending
/// is revoked, logged there too, and approved no more. Each lets its log
/// go with its last step.
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_under_way_when_access_stops_is_logged_to_its_own_log() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let first = tabletist_access::Log::open_to_write(&dir.path().join("first.sqlite3")).unwrap();
    let gateway = gateway(&served(&path));
    gateway.proposals().set_log(Some(first.clone()));
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    let pending = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let pending_digest = digest_of(&gateway, &pending);
    let reached = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    gateway.proposals().set_hooks(Hooks::new({
        let (reached, release) = (reached.clone(), release.clone());
        move |at| {
            let (reached, release) = (reached.clone(), release.clone());
            Box::pin(async move {
                if at == Step::Committing {
                    reached.notify_one();
                    release.notified().await;
                }
                HookAction::Go
            })
        }
    }));
    gateway.approve_proposal(&id, &digest).unwrap();
    tokio::time::timeout(WAIT, reached.notified())
        .await
        .unwrap();
    assert_eq!(
        gateway.proposals().status_now(&id),
        Some(Status::Committing)
    );
    // Stopped as the service stops, then started on another log.
    gateway.set_serving(false);
    gateway.proposals().set_log(None);
    assert_eq!(
        gateway.approve_proposal(&pending, &pending_digest),
        Err(NotApproved::NotNow)
    );
    let second = tabletist_access::Log::open_to_write(&dir.path().join("second.sqlite3")).unwrap();
    gateway.proposals().set_log(Some(second.clone()));
    gateway.set_serving(true);
    assert_eq!(
        gateway.approve_proposal(&pending, &pending_digest),
        Err(NotApproved::NotNow)
    );
    let told = *gateway.proposals().shared.changes.borrow();
    release.notify_one();
    assert_eq!(finished(&gateway, &id).await, Status::Committed);
    assert!(
        *gateway.proposals().shared.changes.borrow() > told,
        "the desktop is told"
    );
    assert_eq!(
        logged_in_order(&first, &id, 3).await,
        ["submitted", "approved", "committed"]
    );
    assert_eq!(
        logged_in_order(&first, &pending, 2).await,
        ["submitted", "revoked"]
    );
    assert!(second.latest(50).await.unwrap().is_empty());
    let state = lock(&gateway.proposals().shared.state);
    for each in [&id, &pending] {
        assert!(state.kept[each].log.is_none(), "its log is let go");
    }
    drop(state);
    assert_eq!(phones(&path)[11], None);
}

/// A step that is not a proposal's last never takes its log, though the
/// proposal has ended by the time it is told (as where a step's telling
/// was overtaken): its last step, told after it, is still logged, and
/// lets the log go.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_told_after_its_proposal_ended_leaves_the_log_to_its_last() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let log = tabletist_access::Log::open_to_write(&dir.path().join("log.sqlite3")).unwrap();
    let gateway = gateway(&served(&path));
    let actor = gateway.proposals().clone();
    actor.set_log(Some(log.clone()));
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    // Ended in the store, its last step not yet told.
    lock(&actor.shared.state)
        .store
        .reject(&id, std::time::Instant::now())
        .unwrap();
    actor.event(&id, By::Desktop, Happened::Approved, None, None);
    assert!(
        lock(&actor.shared.state).kept[&id].log.is_some(),
        "a step not its last keeps the log for it"
    );
    actor.event(&id, By::Desktop, Happened::Rejected, None, None);
    assert!(lock(&actor.shared.state).kept[&id].log.is_none());
    assert_eq!(
        logged_in_order(&log, &id, 3).await,
        ["submitted", "approved", "rejected"]
    );
}

/// A finished proposal forgotten with no step to tell (nothing expired at
/// that tick) still tells the inbox, whose card goes.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_proposal_forgotten_tells_the_inbox() {
    let dir = tempfile::tempdir().unwrap();
    let path = bookshop(dir.path());
    let gateway = gateway(&served(&path));
    let actor = gateway.proposals().clone();
    let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
    let digest = digest_of(&gateway, &id);
    actor.reject(&id, &digest).unwrap();
    assert_eq!(actor.cards().len(), 1);
    let mut told = actor.changes();
    told.borrow_and_update();
    actor.tick_at(Instant::now() + crate::proposals::store::KEEP_FINISHED + Duration::from_secs(1));
    assert!(actor.cards().is_empty());
    assert!(told.has_changed().unwrap(), "the inbox is told");
}
