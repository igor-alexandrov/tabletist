//! The strict reader of a proposal: each refusal by its code, and no
//! value, name or reason in any sentence.

use super::*;

fn read(json: &str) -> Result<Checked, Refused> {
    read_proposed(json.as_bytes())?.check()
}

fn update(table: &str, key: &str, set: &str) -> String {
    format!(r#"{{"op": "update", "table": "{table}", "key": {key}, "set": {set}}}"#)
}

fn proposal(changes: &[String]) -> String {
    format!(
        r#"{{"reason": "Phones of closed orders", "changes": [{}]}}"#,
        changes.join(", ")
    )
}

#[test]
fn a_proposal_of_keyed_updates_reads_as_its_request() {
    let checked = read(&proposal(&[
        update(
            "orders",
            r#"{"id": 12}"#,
            r#"{"phone": null, "email": "a@example.com"}"#,
        ),
        update("orders", r#"{"id": 11}"#, r#"{"customer_id": -3}"#),
    ]))
    .unwrap();
    let Checked {
        reason,
        proposal: Proposal::Changes(request),
    } = checked
    else {
        panic!("keyed changes");
    };
    assert_eq!(reason, "Phones of closed orders");
    assert_eq!(request.schema, None);
    assert_eq!(request.table, "orders");
    assert_eq!(request.changes.len(), 2);
    assert_eq!(
        request.changes[1],
        Change::Update {
            key: vec![("id".into(), Scalar::Int(11))],
            set: vec![("customer_id".into(), Scalar::Int(-3))],
        }
    );
}

#[test]
fn every_way_a_proposal_is_wrong_is_refused_by_its_code_and_never_repeats_it() {
    let long_reason = "r".repeat(501);
    let many: Vec<String> = (0..101)
        .map(|id| {
            update(
                "orders",
                &format!(r#"{{"id": {id}}}"#),
                r#"{"phone": null}"#,
            )
        })
        .collect();
    let cases: Vec<(String, &str)> = vec![
        ("not json".into(), code::INVALID_ARGUMENTS),
        ("[]".into(), code::INVALID_ARGUMENTS),
        (
            r#"{"reason": "x", "reason": "y", "changes": []}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            proposal(&[update("orders", r#"{"id": 1, "id": 2}"#, r#"{"phone": null}"#)]),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "changes": [], "extra": 1}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "changes": [{"op": "update", "table": "t", "key": {"id": 1}, "set": {"a": 1}, "where": "1=1"}]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "changes": [{"op": "upsert", "table": "t", "key": {"id": 1}, "set": {"a": 1}}]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (r#"{"reason": "x", "changes": []}"#.into(), code::INVALID_ARGUMENTS),
        (r#"{"reason": "x"}"#.into(), code::INVALID_ARGUMENTS),
        // A statement's values are JSON integers, strings or null.
        (
            r#"{"reason": "x", "sql": "UPDATE t SET a = ? WHERE id = ?", "params": [true, 1]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "sql": "UPDATE t SET a = ? WHERE id = ?", "params": [1.5, 1]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "sql": "UPDATE t SET a = ? WHERE id = ?", "params": [{"a": 1}, 1]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "sql": "   "}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "sql": "UPDATE t SET a = ? WHERE id = ?", "params": [1, 2], "types": []}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            format!(r#"{{"reason": "x", "sql": "{}"}}"#, "x".repeat(20_001)),
            code::TOO_LARGE,
        ),
        (
            format!(
                r#"{{"reason": "x", "sql": "DELETE FROM t WHERE id = ?", "params": [{}]}}"#,
                vec!["1"; 101].join(", ")
            ),
            code::TOO_LARGE,
        ),
        (
            r#"{"reason": "x", "changes": [{"op": "delete", "table": "t", "key": {}}]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "changes": [{"op": "insert", "table": "t", "values": {}}]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "changes": [{"op": "delete", "table": "t", "key": {"id": 1}, "set": {"a": 1}}]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            r#"{"reason": "x", "changes": [{"op": "insert", "table": "t", "values": {"id": 1}}, {"op": "delete", "table": "u", "key": {"id": 2}}]}"#.into(),
            code::INVALID_ARGUMENTS,
        ),
        (
            format!(
                r#"{{"reason": "x", "sql": "UPDATE t", "changes": [{}]}}"#,
                update("t", r#"{"id": 1}"#, r#"{"a": 1}"#)
            ),
            code::INVALID_ARGUMENTS,
        ),
        (
            format!(r#"{{"reason": "", "changes": [{}]}}"#, update("t", r#"{"id": 1}"#, r#"{"a": 1}"#)),
            code::INVALID_ARGUMENTS,
        ),
        (
            format!(
                r#"{{"reason": "{long_reason}", "changes": [{}]}}"#,
                update("t", r#"{"id": 1}"#, r#"{"a": 1}"#)
            ),
            code::INVALID_ARGUMENTS,
        ),
        (
            format!(
                r#"{{"reason": "tab\there", "changes": [{}]}}"#,
                update("t", r#"{"id": 1}"#, r#"{"a": 1}"#)
            ),
            code::INVALID_ARGUMENTS,
        ),
        (proposal(&many), code::TOO_MANY_ROWS),
        (
            proposal(&[
                update("orders", r#"{"id": 1}"#, r#"{"a": 1}"#),
                update("customers", r#"{"id": 1}"#, r#"{"a": 1}"#),
            ]),
            code::INVALID_ARGUMENTS,
        ),
        (proposal(&[update("orders", "{}", r#"{"a": 1}"#)]), code::INVALID_ARGUMENTS),
        (proposal(&[update("orders", r#"{"id": 1}"#, "{}")]), code::INVALID_ARGUMENTS),
        (proposal(&[update("", r#"{"id": 1}"#, r#"{"a": 1}"#)]), code::INVALID_ARGUMENTS),
        (
            proposal(&[update("orders", r#"{"id": 1.5}"#, r#"{"a": 1}"#)]),
            code::INVALID_ARGUMENTS,
        ),
        (
            proposal(&[update("orders", r#"{"id": 1}"#, r#"{"a": 18446744073709551615}"#)]),
            code::INVALID_ARGUMENTS,
        ),
        (
            proposal(&[update("orders", r#"{"id": 1}"#, r#"{"a": true}"#)]),
            code::INVALID_ARGUMENTS,
        ),
        (
            proposal(&[update("orders", r#"{"id": 1}"#, r#"{"a": [1]}"#)]),
            code::INVALID_ARGUMENTS,
        ),
        (
            proposal(&[update("orders", r#"{"id": 1}"#, r#"{"a": "zzsecret\u0000"}"#)]),
            code::INVALID_ARGUMENTS,
        ),
    ];
    for (json, expected) in cases {
        let refused = read(&json).unwrap_err();
        assert_eq!(refused.code, expected, "{json}");
        for never in [
            "orders",
            "customers",
            "phone",
            "Phones",
            "zzsecret",
            "18446744073709551615",
            "1.5",
            "rrrr",
        ] {
            assert!(
                !refused.message.contains(never),
                "{never}: {}",
                refused.message
            );
        }
    }
    let large = vec![b' '; MAX_PROPOSAL_BYTES + 1];
    assert_eq!(read_proposed(&large).unwrap_err().code, code::TOO_LARGE);
}

#[test]
fn a_proposal_shows_counts_and_nothing_it_holds() {
    let proposed = read_proposed(
        proposal(&[update(
            "orders",
            r#"{"id": 12}"#,
            r#"{"phone": "+1 555 0100"}"#,
        )])
        .as_bytes(),
    )
    .unwrap();
    let asked = ProposeAsked {
        connection: "Bookshop".into(),
        proposal: proposed,
    };
    let shown = format!("{asked:?}");
    for never in ["orders", "phone", "555", "Phones", "12"] {
        assert!(!shown.contains(never), "{never}: {shown}");
    }
}

#[test]
fn a_statement_reads_as_sent_with_its_typed_values() {
    let checked = read(
        r#"{"reason": "Drop phones", "sql": "UPDATE orders SET phone = $1 WHERE customer_id = $2 AND id < $3", "params": [null, 3, "7"]}"#,
    )
    .unwrap();
    let Checked {
        reason,
        proposal: Proposal::Sql(sql),
    } = checked
    else {
        panic!("a statement");
    };
    assert_eq!(reason, "Drop phones");
    assert_eq!(
        sql.text,
        "UPDATE orders SET phone = $1 WHERE customer_id = $2 AND id < $3"
    );
    assert_eq!(
        sql.params,
        [Scalar::Null, Scalar::Int(3), Scalar::Text("7".into())]
    );
    // No values at all is a statement of none.
    let checked = read(r#"{"reason": "x", "sql": "DELETE FROM t WHERE id IS NULL"}"#).unwrap();
    assert!(matches!(checked.proposal, Proposal::Sql(sql) if sql.params.is_empty()));
    // Counts only, never the statement or a value.
    let printed = format!(
        "{:?}",
        read_proposed(br#"{"reason": "zzreason", "sql": "DELETE FROM zztable WHERE id = ?", "params": ["zzvalue"]}"#)
            .unwrap()
    );
    assert!(!printed.contains("zz"), "{printed}");
    // And checked, the reason with them.
    for proposed in [
        r#"{"reason": "zzreason", "sql": "DELETE FROM zztable WHERE id = ?", "params": ["zzvalue"]}"#,
        r#"{"reason": "zzreason", "changes": [{"op": "update", "table": "zztable", "key": {"zzkey": 1}, "set": {"zzcolumn": "zzvalue"}}]}"#,
    ] {
        let printed = format!("{:?}", read(proposed).unwrap());
        assert!(!printed.contains("zz"), "{printed}");
    }
}

#[test]
fn inserts_and_deletes_read_with_updates_as_one_table_s_changes() {
    let checked = read(
        r#"{"reason": "x", "changes": [
            {"op": "insert", "schema": "public", "table": "customers", "values": {"id": 9, "name": "Nine", "phone": null}},
            {"op": "delete", "schema": "public", "table": "customers", "key": {"id": 3}},
            {"op": "update", "schema": "public", "table": "customers", "key": {"id": 2}, "set": {"phone": "1"}}
        ]}"#,
    )
    .unwrap();
    let Proposal::Changes(request) = checked.proposal else {
        panic!("keyed changes");
    };
    assert_eq!(request.schema.as_deref(), Some("public"));
    assert_eq!(
        request.changes[0],
        Change::Insert {
            values: vec![
                ("id".into(), Scalar::Int(9)),
                ("name".into(), Scalar::Text("Nine".into())),
                ("phone".into(), Scalar::Null),
            ],
        }
    );
    assert_eq!(
        request.changes[1],
        Change::Delete {
            key: vec![("id".into(), Scalar::Int(3))],
        }
    );
}
