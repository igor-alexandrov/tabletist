//! What programs get, written out for each kind of change to the files,
//! the administrator's policy and the approvals: recorded from the window's
//! own derivation, so that moving it changes nothing it gives. Each case
//! starts from the same approved Bookshop.

use std::fmt::Write as _;
use std::path::Path;

use crate::app::App;
use crate::approvals::store::MemoryAnchor;
use crate::approvals::{
    Audience, Authority, Edit, Guards, Level, Limits, ProposeGrant, Shaped, Shared, Subject,
    ToPublish,
};
use crate::connections::{AgentAccess, ConnectionId, SavedConnection};
use crate::descriptions::{Described, Descriptions, Key, Object, Words};
use crate::managed::Managed;
use crate::model::Action;
use crate::paths::AppDirs;
use crate::proposals::{AllowedTable, Operation, Proposals};
use tabletist_db::agent::Tables;

fn id(id: &str) -> ConnectionId {
    ConnectionId(id.into())
}

/// The database of `shop`'s target: a SQLite connection names none.
const DATABASE: &str = "";

fn proposals(operations: Vec<Operation>) -> Proposals {
    Proposals {
        tables: vec![AllowedTable {
            table: "main.orders".parse().unwrap(),
            operations,
        }],
        limits: crate::proposals::Limits::default(),
    }
}

/// Where a connection's database would be, as this system writes the whole
/// of a path: an administrator's rule is compared with that.
fn file(name: &str) -> String {
    let path = std::path::absolute(format!("/srv/{name}.db")).unwrap();
    path.to_str().unwrap().to_owned()
}

fn sqlite(name: &str, access: AgentAccess) -> SavedConnection {
    let mut saved = crate::testing::fixture_connection();
    saved.id = id(name);
    saved.name = name.into();
    saved.read_only = Some(false);
    saved.spec = tabletist_db::ConnectSpec::sqlite(file(name));
    saved.agents.access = access;
    saved
}

fn edit(app: &mut App, name: &str, change: impl FnOnce(&mut SavedConnection)) {
    let mut saved = app.connections.get(&id(name)).unwrap().clone();
    change(&mut saved);
    app.connections.upsert(saved);
}

/// Four connections, approved: `shop` read with a hidden table, a masked
/// column, a description, a publication and proposals; `ledger` published
/// with one query; `stock` read whole, and `lake`, files that attach both
/// `shop` and `stock`.
fn approved(dir: &Path) -> App {
    let mut backend = crate::backend::Backend::recording();
    backend.anchor = Some(MemoryAnchor::default());
    let settings = crate::settings::Settings {
        mcp_enabled: true,
        ..Default::default()
    };
    let mut app = App::new(AppDirs::at(dir), settings.into(), backend);
    app.managed = Managed::None;
    let mut shop = sqlite("shop", AgentAccess::Read);
    shop.agents.tables = Tables::AllExcept(vec!["customers".parse().unwrap()]);
    shop.agents.masked = vec!["orders.email".parse().unwrap()];
    shop.agents.proposals = Some(proposals(vec![Operation::Update, Operation::Insert]));
    let mut lake = sqlite("lake", AgentAccess::Read);
    lake.spec =
        tabletist_db::ConnectSpec::files(tabletist_db::files::Source::Folder("lake".into()));
    lake.spec.attach = ["shop", "stock"]
        .map(|name| tabletist_db::files::Attach {
            connection: name.into(),
            name: name.into(),
        })
        .to_vec();
    for saved in [
        shop,
        sqlite("ledger", AgentAccess::Published),
        sqlite("stock", AgentAccess::Read),
        lake,
    ] {
        app.connections.upsert(saved);
    }
    app.notes.read = Some(Ok(described()));
    app.check_agents();
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    let mut edits = Vec::new();
    for (query, connection) in [("q-shop", "shop"), ("q-ledger", "ledger")] {
        let granted = app.approvals.record.connections[connection].clone();
        edits.push(Edit::Publish(Box::new(ToPublish {
            query: query.into(),
            connection: connection.into(),
            name: "monthly_revenue".into(),
            title: String::new(),
            description: String::new(),
            parameters: Vec::new(),
            slots: Vec::new(),
            sql: "SELECT count(*) AS orders FROM orders".into(),
            dialect: "sqlite".into(),
            columns: Vec::new(),
            target: granted.target,
            guards: granted.guards,
            limits: Limits {
                rows: 50,
                timeout_ms: 5_000,
            },
            attached: Vec::new(),
        })));
    }
    let granted = app.approvals.record.connections["shop"].clone();
    edits.push(Edit::Propose {
        connection: "shop".into(),
        grant: Box::new(ProposeGrant {
            target: granted.target.clone(),
            guards: granted.guards,
            environment: crate::env::Environment::Dev,
            writable: true,
            proposals: proposals(vec![Operation::Update]),
            approved_ms: 0,
        }),
    });
    let words = Words::text("What was bought.".into());
    edits.push(Edit::Share(Box::new(Shared {
        connection: "shop".into(),
        subject: Subject::Table { key: key() },
        audience: Audience::Programs,
        target: granted.target,
        shape: vec![Shaped {
            schema: "main".into(),
            table: "orders".into(),
            columns: Vec::new(),
        }],
        digest: words.digest(),
        words,
        approved_ms: 0,
    })));
    app.approve(edits, Vec::new());
    assert_eq!(app.approvals.authority(), Authority::Anchored);
    // Or the cases below would say nothing of descriptions.
    assert_eq!(app.programs().notes.len(), 1);
    app
}

fn key() -> Key {
    Key {
        database: DATABASE.into(),
        schema: "main".into(),
        table: "orders".into(),
    }
}

fn described() -> Descriptions {
    let mut file = Descriptions::default();
    file.connections.insert(
        "shop".into(),
        Described {
            objects: vec![Object {
                database: DATABASE.into(),
                schema: "main".into(),
                table: "orders".into(),
                text: "What was bought.".into(),
                columns: Vec::new(),
            }],
            guidance: Vec::new(),
        },
    );
    file
}

fn tables(sources: &tabletist_db::agent::Sources) -> String {
    Guards::of(sources).map_or("unread".into(), |guards| {
        let one = |guard: &crate::approvals::Guard| {
            format!(
                "{}[{}]-[{}]",
                guard.tables,
                guard.list.join(","),
                guard.masked.join(",")
            )
        };
        std::iter::once(&guards.person)
            .chain(&guards.administrator)
            .map(one)
            .collect::<Vec<_>>()
            .join(" & ")
    })
}

/// Everything programs would be told, in lines.
fn told(app: &App) -> String {
    let mut out = String::new();
    let programs = app.programs();
    writeln!(out, "on={}", app.agents_on()).unwrap();
    let held: Vec<String> = app
        .agents_held
        .iter()
        .map(|raise| {
            let kind = format!("{raise:?}");
            let kind = kind.split([' ', '{']).next().unwrap_or_default().to_owned();
            match raise.connection() {
                Some(id) => format!("{kind}({})", id.0),
                None => kind,
            }
        })
        .collect();
    writeln!(out, "held={}", held.join(" ")).unwrap();
    for saved in &programs.shown {
        writeln!(
            out,
            "shown {} {:?} rows={} secs={}",
            saved.name, saved.agents.access, saved.agents.rows, saved.agents.timeout_secs
        )
        .unwrap();
    }
    for read in &programs.readable {
        let attach: Vec<&str> = read.attach.iter().map(|to| to.name.as_str()).collect();
        let proposes = read.proposals.as_ref().map_or("none".into(), |proposals| {
            format!("{:?}", proposals.tables[0].operations)
        });
        writeln!(
            out,
            "read {} {} rows={} secs={} attach=[{}] writable={} proposes={proposes}",
            read.id.0,
            tables(&read.sources),
            read.limits.rows,
            read.limits.timeout.as_secs(),
            attach.join(","),
            read.writable,
        )
        .unwrap();
    }
    for offering in &programs.offered {
        let runs: Vec<String> = offering
            .operations
            .iter()
            .map(|run| {
                format!(
                    "{}@{} rows={} secs={}",
                    run.approved.name,
                    run.approved.revision,
                    run.approved.limits.rows,
                    run.approved.limits.timeout.as_secs()
                )
            })
            .collect();
        writeln!(
            out,
            "offer {} {:?} {} [{}]",
            offering.agentable.id.0,
            offering.level,
            tables(&offering.agentable.sources),
            runs.join("; ")
        )
        .unwrap();
    }
    let mut notes: Vec<&String> = programs.notes.keys().collect();
    notes.sort();
    writeln!(out, "notes={notes:?}").unwrap();
    // The publish review's own reading, which is the same derivation.
    let levels: Vec<String> = ["shop", "ledger", "stock", "lake"]
        .iter()
        .filter_map(|name| {
            let effective = app.effective(&id(name))?;
            let level: Level = effective.level;
            Some(format!("{name}={level:?}"))
        })
        .collect();
    writeln!(out, "effective {}", levels.join(" ")).unwrap();
    let asks: Vec<String> = app
        .connections
        .connections
        .iter()
        .filter(|saved| saved.agents.proposals.is_some())
        .map(|saved| {
            let now = app.proposable_now(saved);
            let said = match &now.allowed {
                Ok(_) => "allowed".into(),
                Err(why) => format!("{why:?}"),
            };
            format!("{} {said} held={}", saved.id.0, now.held)
        })
        .collect();
    let asks = format!("propose {}", asks.join(" "));
    // With none, no space at the line's end.
    writeln!(out, "{}", asks.trim_end()).unwrap();
    out
}

fn managed(text: &str) -> Managed {
    let read = Managed::parse(Path::new("/etc/tabletist/managed.toml"), text, true);
    assert!(matches!(read, Managed::Read { .. }), "{read:?}");
    read
}

type Change = fn(&mut App);

const CASES: &[(&str, Change)] = &[
    ("as approved", |_| {}),
    ("the switch off in the files", |app| {
        app.settings.mcp_enabled = false;
    }),
    ("a level lowered", |app| {
        edit(app, "shop", |shop| {
            shop.agents.access = AgentAccess::Published;
        });
    }),
    ("a level raised", |app| {
        edit(app, "ledger", |ledger| {
            ledger.agents.access = AgentAccess::Read;
        });
    }),
    ("lowered, then raised back", |app| {
        edit(app, "stock", |stock| stock.agents.access = AgentAccess::Off);
        app.check_agents();
        edit(app, "stock", |stock| {
            stock.agents.access = AgentAccess::Read;
        });
    }),
    ("another target", |app| {
        edit(app, "shop", |shop| {
            shop.spec = tabletist_db::ConnectSpec::sqlite(file("elsewhere"));
        });
    }),
    ("nothing hidden or masked", |app| {
        edit(app, "shop", |shop| {
            shop.agents.tables = Tables::All;
            shop.agents.masked.clear();
        });
    }),
    ("more hidden and masked", |app| {
        edit(app, "stock", |stock| {
            stock.agents.tables = Tables::AllExcept(vec!["costs".parse().unwrap()]);
            stock.agents.masked = vec!["items.price".parse().unwrap()];
        });
    }),
    ("rows raised and time lowered", |app| {
        edit(app, "stock", |stock| {
            stock.agents.rows += 1_000;
            stock.agents.timeout_secs = 3;
        });
    }),
    ("proposals asked for more", |app| {
        edit(app, "shop", |shop| {
            shop.agents.proposals = Some(proposals(vec![Operation::Update, Operation::Delete]));
        });
    }),
    ("proposals on a read-only connection", |app| {
        edit(app, "shop", |shop| shop.read_only = Some(true));
    }),
    ("production", |app| {
        edit(app, "shop", |shop| {
            shop.environment = crate::env::Environment::Production;
        });
    }),
    ("a connection deleted", |app| {
        app.connections
            .connections
            .retain(|saved| saved.id != id("shop"));
    }),
    ("a connection never approved", |app| {
        app.connections.upsert(sqlite("new", AgentAccess::Read));
    }),
    ("descriptions changed", |app| {
        let mut file = described();
        file.connections.get_mut("shop").unwrap().objects[0].text = "Else.".into();
        app.notes.read = Some(Ok(file));
    }),
    ("the administrator turns programs off", |app| {
        app.managed = managed("version = 1\n[agents]\nallowed = false\n");
    }),
    ("the administrator's ceilings", |app| {
        // Between single quotes, where TOML takes a `\` as it is.
        let (shop, stock) = (file("shop"), file("stock"));
        app.managed = managed(&format!(
            "version = 1\n[[rules]]\nname = \"Shop\"\n\
             match = {{ driver = \"sqlite\", path = '{shop}' }}\n\
             access_max = \"published\"\nrows_max = 20\ntimeout_max_secs = 2\n\
             hidden = [\"staff\"]\nmasked = [\"orders.phone\"]\n\
             [[rules]]\nname = \"Stock\"\n\
             match = {{ driver = \"sqlite\", path = '{stock}' }}\n\
             read_only = true\nproposals = false\nrows_max = 7\n",
        ));
    }),
    ("the administrator's policy does not read", |app| {
        app.managed = Managed::parse(
            Path::new("/etc/tabletist/managed.toml"),
            "version = 9",
            true,
        );
    }),
    ("the record not read yet", |app| {
        app.approvals.loaded = false;
    }),
    ("the record approves nothing", |app| {
        app.approvals.record = crate::approvals::Record::empty();
    }),
    ("kept for the session alone", |app| {
        app.approvals.session_only = true;
    }),
];

#[test]
fn what_programs_get_is_as_recorded() {
    let mut said = String::new();
    for (name, change) in CASES {
        let dir = tempfile::tempdir().unwrap();
        let mut app = approved(dir.path());
        change(&mut app);
        app.check_agents();
        writeln!(said, "== {name}").unwrap();
        said.push_str(&told(&app));
    }
    let recorded = include_str!("golden.txt").replace("\r\n", "\n");
    if said != recorded {
        let at = said
            .lines()
            .zip(recorded.lines())
            .position(|(now, then)| now != then);
        panic!("what programs get changed, first at line {at:?}:\n{said}");
    }
}

#[test]
fn a_service_with_no_window_derives_the_same_from_the_same_files() {
    let mut compared = 0;
    for (name, change) in CASES {
        let dir = tempfile::tempdir().unwrap();
        let mut app = approved(dir.path());
        change(&mut app);
        app.check_agents();
        let mut anchor = app.backend.anchor.clone().unwrap();
        let loaded = crate::approvals::store::load(
            &mut anchor,
            &mut crate::approvals::store::DiskRecord {
                path: app.dirs.approvals_file(),
            },
        );
        // Not the cases that change what the window alone holds.
        if app.approvals.authority() != Authority::Anchored
            || loaded.record.as_ref() != Some(&app.approvals.record)
        {
            continue;
        }
        let files = app.programs_files();
        let standing = files.standing(loaded.record.as_ref());
        let headless = crate::programs::Inputs::new(
            files,
            crate::programs::Approvals::verified(&loaded),
            &standing,
        );
        assert_eq!(headless.server_on(), app.agents_on(), "{name}");
        assert_eq!(headless.keeps_values(), app.keeps_values(), "{name}");
        assert_eq!(headless.programs(), app.programs(), "{name}");
        assert_eq!(standing.held, app.agents_held, "{name}");
        compared += 1;
    }
    assert!(compared >= CASES.len() - 3, "{compared}");
}
