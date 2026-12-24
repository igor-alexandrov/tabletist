use tabletist_access::contract::{ParamType, Parameter};

use super::*;

const SHOP: &str = "conn-shop";

fn monthly() -> Query {
    let mut query = Query::new(
        SHOP,
        "monthly_revenue",
        "SELECT count(*) AS orders, sum(total) AS revenue FROM orders \
         WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'",
    );
    query.parameters = vec![Parameter {
        name: "month".into(),
        kind: ParamType::Date,
        description: "The month's first day".into(),
        nullable: false,
        choices: None,
    }];
    query.slots = vec![0];
    query
}

fn save(library: &mut Library, query: Query, base: Option<Query>) -> Result<Query, Refused> {
    library
        .apply(Change::save(query, base), 1_000, &Reserved::default())
        .map(|saved| saved.unwrap())
}

#[test]
fn a_library_reads_back_as_it_was_written() {
    let mut library = Library::default();
    let saved = save(&mut library, monthly(), None).unwrap();
    assert_eq!(saved.edition, 1);
    assert_eq!(saved.created_ms, 1_000);
    let bytes = library.write().unwrap();
    assert_eq!(Library::read(&bytes).unwrap(), library);
    // An empty file of the version reads as an empty library.
    assert_eq!(
        Library::read(br#"{"version":1}"#).unwrap(),
        Library::default()
    );
}

#[test]
fn a_save_over_an_entry_changed_elsewhere_is_refused() {
    let mut library = Library::default();
    let first = save(&mut library, monthly(), None).unwrap();
    // Edited elsewhere, without counting the edit: the count is the same,
    // the entry is not.
    let mut elsewhere = first.clone();
    elsewhere.sql = "SELECT 1".into();
    elsewhere.slots.clear();
    elsewhere.parameters.clear();
    library.queries[0] = elsewhere.clone();
    let mut mine = first.clone();
    mine.title = "Monthly revenue".into();
    assert_eq!(
        save(&mut library, mine.clone(), Some(first.clone())),
        Err(Refused::Conflict)
    );
    assert_eq!(library.queries[0], elsewhere);
    // From what is there, it saves, counted.
    let saved = save(&mut library, mine, Some(elsewhere)).unwrap();
    assert_eq!(saved.edition, 2);
    assert_eq!(saved.created_ms, first.created_ms);
}

#[test]
fn a_new_query_of_an_id_already_there_and_a_deleted_base_conflict() {
    let mut library = Library::default();
    let first = save(&mut library, monthly(), None).unwrap();
    assert_eq!(
        save(&mut library, first.clone(), None),
        Err(Refused::Conflict)
    );
    library
        .apply(Change::delete(first.clone()), 2_000, &Reserved::default())
        .unwrap();
    assert!(library.queries.is_empty());
    assert_eq!(
        save(&mut library, first.clone(), Some(first.clone())),
        Err(Refused::Conflict)
    );
    assert_eq!(
        library.apply(Change::delete(first), 3_000, &Reserved::default()),
        Err(Refused::Conflict)
    );
    // A base of another id is never the entry's.
    let other = monthly();
    let saved = save(&mut library, other.clone(), None).unwrap();
    let mut moved = saved.clone();
    moved.id = Query::new(SHOP, "x", "SELECT 1").id;
    assert_eq!(
        save(&mut library, moved, Some(saved)),
        Err(Refused::Conflict)
    );
}

#[test]
fn names_are_one_query_s_on_a_connection() {
    let mut library = Library::default();
    save(&mut library, monthly(), None).unwrap();
    assert_eq!(save(&mut library, monthly(), None), Err(Refused::NameTaken));
    // Another connection's may be called the same.
    let mut elsewhere = monthly();
    elsewhere.connection = "conn-other".into();
    assert!(save(&mut library, elsewhere, None).is_ok());
}

#[test]
fn a_published_name_is_kept_for_its_query() {
    let mut library = Library::default();
    let published = save(&mut library, monthly(), None).unwrap();
    let reserved = Reserved {
        names: vec![(
            SHOP.to_owned(),
            "monthly_revenue".to_owned(),
            published.id.clone(),
        )],
    };
    // Deleted from the library, its name is still held.
    library
        .apply(Change::delete(published.clone()), 2_000, &reserved)
        .unwrap();
    assert_eq!(
        library.apply(Change::save(monthly(), None), 3_000, &reserved),
        Err(Refused::NameReserved)
    );
    // Its own query takes it back.
    assert!(
        library
            .apply(Change::save(published.clone(), None), 3_000, &reserved)
            .is_ok()
    );
    // A draft renamed to it by a hand in the file is a clash, shown so.
    let mut forged = monthly();
    forged.name = "monthly_revenue".into();
    forged.connection = SHOP.into();
    library.queries.clear();
    library.queries.push(forged.clone());
    let clashes = library.clashes(&reserved);
    assert_eq!(clashes, vec![&forged]);
}

/// What a case is to be refused for.
type Expected = fn(&Unreadable) -> bool;

#[test]
fn malformed_files_are_refused_and_never_read_as_empty() {
    let good = {
        let mut library = Library::default();
        save(&mut library, monthly(), None).unwrap();
        String::from_utf8(library.write().unwrap()).unwrap()
    };
    let cases: Vec<(String, Expected)> = vec![
        ("not json".into(), |why| *why == Unreadable::NotRead),
        ("[]".into(), |why| *why == Unreadable::NotRead),
        (r#"{"version":2,"queries":[],"more":1}"#.into(), |why| {
            *why == Unreadable::Newer(2)
        }),
        (r#"{"version":0}"#.into(), |why| *why == Unreadable::NotRead),
        (r#"{"version":1,"extra":true}"#.into(), |why| {
            *why == Unreadable::NotRead
        }),
        (good.replace("\"sql\"", "\"sql\": \"x\", \"run\""), |why| {
            *why == Unreadable::NotRead
        }),
        (good.replace("monthly_revenue", "Monthly Revenue"), |why| {
            matches!(
                why,
                Unreadable::Query {
                    index: 0,
                    why: Invalid::Name
                }
            )
        }),
        (
            good.replace("\"slots\": [\n        0\n      ]", "\"slots\": [9]"),
            |why| {
                matches!(
                    why,
                    Unreadable::Query {
                        index: 0,
                        why: Invalid::Contract(_)
                    }
                )
            },
        ),
    ];
    for (text, expected) in cases {
        let why = Library::read(text.as_bytes()).unwrap_err();
        assert!(expected(&why), "{why:?} for {text}");
    }
    // Twice the same entry.
    let mut library = Library::default();
    let saved = save(&mut library, monthly(), None).unwrap();
    library.queries.push(saved);
    let twice = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "queries": library.queries,
    }))
    .unwrap();
    assert_eq!(Library::read(&twice), Err(Unreadable::SameId(1)));
    assert_eq!(
        Library::read(&vec![b' '; MAX_FILE_BYTES + 1]),
        Err(Unreadable::TooLarge)
    );
}

#[test]
fn bounds_hold_on_a_save_as_on_a_read() {
    let mut library = Library::default();
    let mut long = monthly();
    long.sql = format!("SELECT '{}'", "x".repeat(MAX_SQL_BYTES));
    assert_eq!(
        save(&mut library, long, None),
        Err(Refused::Invalid(Invalid::TooLong))
    );
    let mut titled = monthly();
    titled.title = "x".repeat(MAX_TITLE_CHARS + 1);
    assert_eq!(
        save(&mut library, titled, None),
        Err(Refused::Invalid(Invalid::TooLong))
    );
    let mut unused = monthly();
    unused.slots = vec![];
    assert!(matches!(
        save(&mut library, unused, None),
        Err(Refused::Invalid(Invalid::Contract(_)))
    ));
    let mut empty = monthly();
    empty.sql = "  ".into();
    assert_eq!(
        save(&mut library, empty, None),
        Err(Refused::Invalid(Invalid::NoStatement))
    );
    let mut bad_id = monthly();
    bad_id.id = "../../etc".into();
    assert_eq!(
        save(&mut library, bad_id, None),
        Err(Refused::Invalid(Invalid::Id))
    );
    assert!(library.queries.is_empty());
}

#[test]
fn an_unknown_parameter_type_is_kept_and_not_usable() {
    let mut query = monthly();
    query.parameters[0].kind = ParamType::Unknown("money".into());
    let mut library = Library::default();
    let saved = save(&mut library, query, None).unwrap();
    assert!(!saved.usable());
    let read = Library::read(&library.write().unwrap()).unwrap();
    assert_eq!(
        read.queries[0].parameters[0].kind,
        ParamType::Unknown("money".into())
    );
}

#[test]
fn the_store_changes_the_file_under_its_lock_and_leaves_a_bad_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queries.json");
    assert_eq!(load(&path).unwrap(), Library::default());
    let (_, saved) = change(
        &path,
        Change::save(monthly(), None),
        5,
        &Reserved::default(),
    )
    .unwrap();
    let saved = saved.unwrap();
    assert_eq!(load(&path).unwrap().queries, vec![saved.clone()]);
    assert!(lock_of(&path).ends_with("queries.json.lock"));
    // A file broken by a hand is left as it is, and nothing is saved.
    std::fs::write(&path, b"{ broken").unwrap();
    let refused = change(
        &path,
        Change::save(saved.clone(), Some(saved)),
        6,
        &Reserved::default(),
    );
    assert!(matches!(
        refused,
        Err(StoreError::Unreadable(Unreadable::NotRead))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"{ broken");
}

#[test]
fn two_writers_take_turns_and_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queries.json");
    let writers: Vec<_> = (0..2)
        .map(|writer| {
            let path = path.clone();
            std::thread::spawn(move || {
                for each in 0..20 {
                    let query = Query::new(SHOP, &format!("q_{writer}_{each}"), "SELECT 1");
                    change(&path, Change::save(query, None), 1, &Reserved::default()).unwrap();
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    assert_eq!(load(&path).unwrap().queries.len(), 40);
}

#[test]
fn an_oversized_file_is_refused_unread_and_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queries.json");
    let file = std::fs::File::create(&path).unwrap();
    // Sparse: large on disk to a reader, without writing it.
    file.set_len(MAX_FILE_BYTES as u64 * 4).unwrap();
    drop(file);
    assert_eq!(
        load(&path),
        Err(StoreError::Unreadable(Unreadable::TooLarge))
    );
    let refused = change(
        &path,
        Change::save(monthly(), None),
        1,
        &Reserved::default(),
    );
    assert_eq!(refused, Err(StoreError::Unreadable(Unreadable::TooLarge)));
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        MAX_FILE_BYTES as u64 * 4
    );
    // At most one byte past the bound is read.
    let read = crate::util::read_bounded(&path, MAX_FILE_BYTES)
        .unwrap()
        .unwrap();
    assert_eq!(read.len(), MAX_FILE_BYTES + 1);
}

#[test]
fn a_query_is_checked_against_its_own_statement() {
    use tabletist_db::Dialect;
    // Named once: the checks below pass them along, and compare none.
    let (dollar, question_mark, mysql) = (Dialect::Postgres, Dialect::Sqlite, Dialect::MySql);
    // The fixture's statement in each dialect, with its slots.
    let mut postgres = monthly();
    assert_eq!(postgres.check_statement(dollar), Ok(()));
    let mut question = monthly();
    question.sql = "SELECT count(*) AS orders, sum(total) AS revenue FROM orders \
                    WHERE placed_at >= ? AND placed_at < date(?, '+1 month')"
        .into();
    question.slots = vec![0, 0];
    assert_eq!(question.check_statement(question_mark), Ok(()));
    assert_eq!(question.check_statement(mysql), Ok(()));
    // Slots that do not match the statement's count.
    postgres.slots = vec![0, 0];
    assert!(matches!(
        postgres.check_statement(dollar),
        Err(Invalid::Contract(_))
    ));
    question.slots = vec![0];
    assert!(matches!(
        question.check_statement(question_mark),
        Err(Invalid::Contract(_))
    ));
    // A placeholder count no statement may take, a write, an EXPLAIN.
    let mut huge = monthly();
    huge.sql = "SELECT $18446744073709551615".into();
    assert!(matches!(
        huge.check_statement(dollar),
        Err(Invalid::Statement(_))
    ));
    let mut write = monthly();
    write.sql = "DELETE FROM orders WHERE placed_at >= $1".into();
    assert!(matches!(
        write.check_statement(dollar),
        Err(Invalid::Statement(_))
    ));
    let mut plan = monthly();
    plan.sql = "EXPLAIN SELECT * FROM orders WHERE placed_at >= $1".into();
    assert_eq!(plan.check_statement(dollar), Err(Invalid::Explains));
}

#[test]
fn a_decimal_is_saved_only_where_its_engine_compares_it_exactly() {
    use tabletist_db::Dialect;
    let mut priced = monthly();
    priced.parameters[0].kind = ParamType::Decimal;
    priced.slots = vec![0];
    // MySQL and MariaDB: only cast to a DECIMAL of its precision and scale.
    priced.sql = "SELECT id FROM orders WHERE total = ?".into();
    let said = match priced.check_statement(Dialect::MySql) {
        Err(Invalid::Statement(said)) => said,
        other => panic!("{other:?}"),
    };
    assert!(said.contains("CAST(? AS DECIMAL(p,s))"), "{said}");
    priced.sql = "SELECT id FROM orders WHERE total = CAST(? AS DECIMAL(10,2))".into();
    assert_eq!(priced.check_statement(Dialect::MySql), Ok(()));
    // SQLite, PostgreSQL and BigQuery read it as a number of their own.
    priced.sql = "SELECT id FROM orders WHERE total = ?".into();
    assert_eq!(priced.check_statement(Dialect::Sqlite), Ok(()));
    // Files: never a decimal.
    let files = priced.check_statement(Dialect::DuckDb);
    assert!(matches!(files, Err(Invalid::Statement(_))), "{files:?}");
    // Another type there needs no cast.
    priced.parameters[0].kind = ParamType::Text;
    assert_eq!(priced.check_statement(Dialect::MySql), Ok(()));
}
