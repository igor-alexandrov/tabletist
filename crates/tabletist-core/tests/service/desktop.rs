//! A desktop with no window, as the background service starts one: the
//! backend the window has, in the same role, and what it hears written down
//! for the test in `desktop-<pid>.said`, a JSON line each. What the test has
//! it do is read from `desktop-<pid>.do.<n>`, in order. How a desktop comes
//! up is told by files beside them: `desktop.never` shows no window, and
//! `desktop.crash` ends before it does.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value as Json, json};
use tabletist_access::Reference;
use tabletist_access::proposals::ProposalId;
use tabletist_core::approvals::lowering::Lowering;
use tabletist_core::backend::replay::Kept;
use tabletist_core::backend::{
    AgentsCommand, AgentsEvent, Backend, Beginning, Command, Event, ServiceCommand, Waker,
};
use tabletist_core::paths::AppDirs;
use tabletist_core::secrets::Keyring;
use tabletist_core::startup::Command as Change;
use tabletist_core::startup::login::Seen;
use tabletist_core::supervision::Supervision;

pub fn run(root: &Path, dirs: &AppDirs, beginning: Beginning) -> ExitCode {
    if root.join("desktop.crash").exists() {
        return ExitCode::FAILURE;
    }
    let me = std::process::id();
    let mut said = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(format!("desktop-{me}.said")))
        .expect("the test's folder");
    let mut backend = Backend::start_as(
        Waker::new(|| {}),
        Keyring::start(crate::store::FileStore::new(root)),
        beginning,
    );
    let service = |command| Command::Agents(AgentsCommand::Service(command));
    if !root.join("desktop.never").exists() {
        backend.send(service(ServiceCommand::Shown));
    }
    let mut next = 0;
    let mut shown: Option<Seen> = None;
    let mut programs: Vec<std::process::Child> = Vec::new();
    loop {
        for event in backend.poll() {
            if let Event::Agents(event) = event {
                if let AgentsEvent::Login { result, .. } = &event {
                    shown = Some(match result {
                        Ok(seen) => seen.clone(),
                        Err(undone) => (*undone.now).clone(),
                    });
                }
                let line = line(&event, true);
                writeln!(said, "{line}").expect("the test's folder");
            }
        }
        let file = root.join(format!("desktop-{me}.do.{next}"));
        if let Ok(text) = std::fs::read_to_string(&file) {
            next += 1;
            let asked: Json = serde_json::from_str(&text).expect("a command");
            let dir = dirs.agents_dir();
            match asked["do"].as_str().unwrap_or_default() {
                "quit" => {
                    for mut program in programs {
                        let _ = program.kill();
                        let _ = program.wait();
                    }
                    return ExitCode::SUCCESS;
                }
                "stop_session" => backend.send(Command::Agents(AgentsCommand::StopSession(
                    asked["id"].as_str().unwrap_or_default().to_owned(),
                ))),
                "read_log" => backend.send(Command::Agents(AgentsCommand::ReadLog {
                    log: root.join("not the log"),
                    filter: Default::default(),
                    before: None,
                    asked: 7,
                })),
                "review" => backend.send(Command::Agents(AgentsCommand::ReviewProposal(proposal(
                    &asked,
                )))),
                "approve" => backend.send(Command::Agents(AgentsCommand::ApproveProposal {
                    id: proposal(&asked),
                    digest: asked["digest"].as_str().unwrap_or_default().to_owned(),
                })),
                "reject" => backend.send(Command::Agents(AgentsCommand::RejectProposal {
                    id: proposal(&asked),
                    digest: asked["digest"].as_str().unwrap_or_default().to_owned(),
                })),
                "lower" => backend.send(service(ServiceCommand::Lower(vec![Lowering::Server]))),
                "check" => backend.send(Command::Agents(AgentsCommand::ReplayCheck {
                    kept: Kept {
                        log: root.join("not the log"),
                        days: 1,
                    },
                    reference: reference(&asked),
                    asked: 8,
                })),
                "replay" => backend.send(Command::Agents(AgentsCommand::Replay {
                    kept: Kept {
                        log: root.join("not the log"),
                        days: 1,
                    },
                    reference: reference(&asked),
                    asked: asked["asked"].as_u64().unwrap_or(9),
                })),
                "cancel" => {
                    backend.send(Command::Agents(AgentsCommand::CancelReplay { asked: 9 }));
                }
                "stop_service" => backend.send(service(ServiceCommand::Stop {
                    dir,
                    instance: None,
                })),
                "start_service" => backend.send(service(ServiceCommand::Start { dir })),
                "restart" => backend.send(service(ServiceCommand::Restart {
                    dir,
                    instance: asked["instance"].as_str().unwrap_or_default().to_owned(),
                })),
                // On what was read last, as a window's button is.
                "login" => backend.send(service(ServiceCommand::Login {
                    dirs: dirs.clone(),
                    login: crate::system::login,
                    change: match asked["change"].as_str() {
                        Some("enable") => Some((Change::Enable, shown.clone().expect("a read"))),
                        Some("disable") => Some((Change::Disable, shown.clone().expect("a read"))),
                        _ => None,
                    },
                    asked: 1,
                })),
                "look" => backend.send(service(ServiceCommand::Check {
                    dirs: dirs.clone(),
                    asks: asked["asks"] == true,
                    asked: asked["asked"].as_u64().unwrap_or_default(),
                })),
                // What a password command or a tunnel has, for the test to
                // look at: it ends once this desktop does.
                "child" => {
                    let child = std::process::Command::new("sleep")
                        .arg("20")
                        .spawn()
                        .expect("sleep");
                    let id = child.id();
                    programs.push(child);
                    writeln!(said, "{}", json!({ "child": id })).expect("the test's folder");
                }
                other => panic!("no such command: {other}"),
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn proposal(asked: &Json) -> ProposalId {
    ProposalId::parse(asked["id"].as_str().unwrap_or_default()).expect("an id")
}

fn reference(asked: &Json) -> Reference {
    Reference::parse(asked["reference"].as_str().unwrap_or_default()).expect("a reference")
}

/// `event` as the test reads it; `keeps`: this desktop tells the person.
fn line(event: &AgentsEvent, keeps: bool) -> Json {
    match event {
        AgentsEvent::Service(Supervision::Attached(status)) => {
            json!({ "service": "attached", "status": status })
        }
        AgentsEvent::Service(Supervision::Beside(status)) => {
            json!({ "service": "beside", "status": status })
        }
        AgentsEvent::Service(Supervision::Gone) => json!({ "service": "gone" }),
        AgentsEvent::Service(Supervision::Embedded) => json!({ "service": "embedded" }),
        AgentsEvent::Snapshot {
            sessions,
            proposals,
            calls,
        } => json!({
            "snapshot": sessions.iter().map(|open| &open.id).collect::<Vec<_>>(),
            "proposals": proposals.len(),
            "calls": calls.iter().map(|(call, _)| call.logged).collect::<Vec<_>>(),
        }),
        AgentsEvent::Sessions(open) => json!({
            "sessions": open.iter().map(|open| &open.id).collect::<Vec<_>>(),
            "keeps": keeps,
        }),
        AgentsEvent::Called(call) => json!({
            "called": call.logged, "result": call.result, "keeps": keeps,
        }),
        AgentsEvent::Quiet(event) => line(event, false),
        AgentsEvent::LogRead { asked, page } => json!({
            "log": page.as_ref().map(|page| page.total).ok(), "asked": asked,
        }),
        AgentsEvent::Readiness {
            asked,
            given,
            checked,
        } => json!({ "looked": asked, "given": given, "found": checked }),
        AgentsEvent::Login { result, .. } => match result {
            Ok(seen) => json!({ "login": seen.startup, "code": null }),
            Err(undone) => json!({ "login": undone.now.startup, "code": undone.code }),
        },
        AgentsEvent::ServiceSaid(said) => json!({ "said": format!("{said:?}") }),
        AgentsEvent::Proposals(cards) => json!({
            "cards": cards.iter().map(|card| json!([card.id.as_str(), card.status.key()]))
                .collect::<Vec<_>>(),
            "keeps": keeps,
        }),
        AgentsEvent::ProposalReview { id, review } => json!({
            "review": id.as_str(),
            "digest": review.as_ref().map(|review| &review.card.digest),
            "reason": review.as_ref().map(|review| &review.reason),
            "rows": review.as_ref().map(|review| review.rows.len()),
        }),
        AgentsEvent::ProposalAnswered { id, answer } => json!({
            "answered": id.as_str(), "answer": format!("{answer:?}"),
        }),
        AgentsEvent::ReplayChecked { checked, .. } => json!({
            "checked": checked.call.is_some(),
            "unavailable": format!("{:?}", checked.unavailable),
        }),
        AgentsEvent::Replayed { result, logged, .. } => json!({
            "replayed": match result {
                Ok(answer) => serde_json::to_value(&answer.0).expect("rows"),
                Err(why) => json!(format!("{why:?}")),
            },
            "logged": logged,
        }),
        AgentsEvent::LinkOver => json!({ "link": "over" }),
        _ => json!({ "other": true }),
    }
}
