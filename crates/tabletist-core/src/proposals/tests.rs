use super::*;

fn table(name: &str, operations: &[Operation]) -> AllowedTable {
    AllowedTable {
        table: name.parse().unwrap(),
        operations: operations.to_vec(),
    }
}

fn proposals(tables: Vec<AllowedTable>) -> Proposals {
    Proposals {
        tables,
        limits: Limits::default(),
    }
}

#[test]
fn a_grant_names_each_table_with_its_schema_once_with_ordered_operations() {
    let good = proposals(vec![
        table("public.orders", &[Operation::Update, Operation::Delete]),
        table("public.customers", &[Operation::Insert]),
    ]);
    assert_eq!(good.check(), Ok(()));
    for (bad, why) in [
        (proposals(Vec::new()), "no table"),
        (
            proposals(vec![table("orders", &[Operation::Update])]),
            "no schema",
        ),
        (proposals(vec![table("public.orders", &[])]), "no operation"),
        (
            proposals(vec![table(
                "public.orders",
                &[Operation::Delete, Operation::Update],
            )]),
            "in that order",
        ),
        (
            proposals(vec![table(
                "public.orders",
                &[Operation::Update, Operation::Update],
            )]),
            "in that order",
        ),
        (
            proposals(vec![
                table("public.orders", &[Operation::Update]),
                table("public.orders", &[Operation::Delete]),
            ]),
            "twice",
        ),
    ] {
        let said = bad.check().unwrap_err();
        assert!(said.contains(why), "{said}");
    }
    let many = proposals(
        (0..=MAX_TABLES)
            .map(|at| table(&format!("public.t{at}"), &[Operation::Update]))
            .collect(),
    );
    assert!(many.check().is_err());
}

#[test]
fn limits_are_in_their_ranges() {
    assert_eq!(Limits::default().check(), Ok(()));
    for bad in [
        Limits {
            rows: 0,
            ..Limits::default()
        },
        Limits {
            rows: MAX_ROWS + 1,
            ..Limits::default()
        },
        Limits {
            bytes: MAX_BYTES + 1,
            ..Limits::default()
        },
        Limits {
            pending: 0,
            ..Limits::default()
        },
        Limits {
            pending: MAX_PENDING + 1,
            ..Limits::default()
        },
        Limits {
            expiry_secs: MIN_EXPIRY_SECS - 1,
            ..Limits::default()
        },
        Limits {
            expiry_secs: MAX_EXPIRY_SECS + 1,
            ..Limits::default()
        },
    ] {
        assert!(bad.check().is_err(), "{bad:?}");
    }
}

#[test]
fn tables_are_compared_exactly() {
    let granted = proposals(vec![table("public.orders", &[Operation::Update])]);
    assert!(granted.allows(&"public.orders".parse().unwrap(), Operation::Update));
    assert!(!granted.allows(&"public.orders".parse().unwrap(), Operation::Delete));
    assert!(!granted.allows(&"public.Orders".parse().unwrap(), Operation::Update));
    assert!(!granted.allows(&"orders".parse().unwrap(), Operation::Update));
    assert!(!granted.allows(&"other.orders".parse().unwrap(), Operation::Update));
}

#[test]
fn what_is_asked_is_within_a_grant_only_where_the_grant_gives_all_of_it() {
    let granted = proposals(vec![
        table("public.orders", &[Operation::Update, Operation::Delete]),
        table("public.customers", &[Operation::Insert]),
    ]);
    let fewer = proposals(vec![table("public.orders", &[Operation::Update])]);
    assert!(fewer.within(&granted));
    let another = proposals(vec![table("public.books", &[Operation::Update])]);
    assert!(!another.within(&granted));
    let more = proposals(vec![table(
        "public.customers",
        &[Operation::Insert, Operation::Update],
    )]);
    assert!(!more.within(&granted));
    let larger = Proposals {
        limits: Limits {
            expiry_secs: MAX_EXPIRY_SECS,
            ..Limits::default()
        },
        ..fewer.clone()
    };
    assert!(!larger.within(&granted));
}

#[test]
fn narrowing_keeps_what_both_give() {
    let granted = Proposals {
        tables: vec![table("public.orders", &[Operation::Update])],
        limits: Limits {
            rows: 10,
            ..Limits::default()
        },
    };
    let asked = Proposals {
        tables: vec![
            table("public.orders", &[Operation::Update, Operation::Delete]),
            table("public.books", &[Operation::Update]),
        ],
        limits: Limits {
            expiry_secs: 120,
            ..Limits::default()
        },
    };
    let both = asked.narrowed_to(&granted).unwrap();
    assert_eq!(
        both.tables,
        vec![table("public.orders", &[Operation::Update])]
    );
    assert_eq!(both.limits.rows, 10);
    assert_eq!(both.limits.expiry_secs, 120);
    let none = proposals(vec![table("public.books", &[Operation::Update])]);
    assert_eq!(none.narrowed_to(&granted), None);
}

#[test]
fn a_table_reads_back_as_written_and_refuses_what_breaks_a_rule() {
    let allowed = table("public.orders", &[Operation::Insert, Operation::Delete]);
    let json = serde_json::to_string(&allowed).unwrap();
    assert_eq!(
        json,
        r#"{"table":"public.orders","operations":["insert","delete"]}"#
    );
    assert_eq!(
        serde_json::from_str::<AllowedTable>(&json).unwrap(),
        allowed
    );
    for bad in [
        r#"{"table":"orders","operations":["update"]}"#,
        r#"{"table":"public.orders","operations":[]}"#,
        r#"{"table":"public.orders","operations":["update","update"]}"#,
        r#"{"table":"public.orders","operations":["upsert"]}"#,
        r#"{"table":"public.orders","operations":["update"],"sql":"x"}"#,
    ] {
        assert!(serde_json::from_str::<AllowedTable>(bad).is_err(), "{bad}");
    }
}

#[test]
fn each_refusal_has_the_code_a_program_is_told() {
    assert_eq!(NotProposable::Unknown.code(), "unknown_connection");
    assert_eq!(NotProposable::OperationsOnly.code(), "operations_only");
    assert_eq!(NotProposable::NotSupported.code(), "not_supported");
    for off in [
        Off::NotAsked,
        Off::Unanchored,
        Off::NotGranted,
        Off::Environment,
        Off::ReadOnly,
        Off::Administrator,
    ] {
        assert_eq!(NotProposable::Off(off).code(), "proposals_off");
        assert!(!off.to_string().is_empty());
    }
}
