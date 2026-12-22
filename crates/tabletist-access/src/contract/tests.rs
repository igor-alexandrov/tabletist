use serde_json::json;

use super::*;
use tabletist_db::agent::Typed;

fn parameter(name: &str, kind: ParamType) -> Parameter {
    Parameter {
        name: name.into(),
        kind,
        description: String::new(),
        nullable: false,
        choices: None,
    }
}

fn text(value: &str) -> Given {
    Given::Text(value.into())
}

fn read(kind: ParamType, given: Given) -> Result<Bound, Problem> {
    read_value(&parameter("p", kind), &given)
}

#[test]
fn names_are_lowercase_words() {
    for good in ["month", "a", "customer_id", "q2_total", &"a".repeat(63)] {
        assert!(valid_name(good), "{good}");
    }
    for bad in [
        "",
        "Month",
        "2month",
        "_a",
        "a-b",
        "a b",
        "a;",
        "a.b",
        "ä",
        &"a".repeat(64),
    ] {
        assert!(!valid_name(bad), "{bad}");
    }
}

#[test]
fn integers_within_i64_as_text_or_json_integers() {
    assert_eq!(read(ParamType::Integer, text("42")), Ok(Bound::Int(42)));
    assert_eq!(read(ParamType::Integer, text("-7")), Ok(Bound::Int(-7)));
    assert_eq!(
        read(ParamType::Integer, text("9223372036854775807")),
        Ok(Bound::Int(i64::MAX))
    );
    assert_eq!(
        read(ParamType::Integer, text("-9223372036854775808")),
        Ok(Bound::Int(i64::MIN))
    );
    assert_eq!(
        read(ParamType::Integer, Given::Json(json!(12))),
        Ok(Bound::Int(12))
    );
    assert_eq!(
        read(ParamType::Integer, Given::Json(json!("12"))),
        Ok(Bound::Int(12))
    );
    for bad in [
        "9223372036854775808",
        "1.0",
        "+1",
        "1e3",
        "",
        " 1",
        "0x10",
        "-",
    ] {
        assert!(read(ParamType::Integer, text(bad)).is_err(), "{bad}");
    }
    for bad in [
        json!(9_223_372_036_854_775_808_u64),
        json!(1.5),
        json!(true),
        json!([1]),
    ] {
        assert!(
            read(ParamType::Integer, Given::Json(bad.clone())).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn decimals_keep_every_digit_and_only_come_as_text() {
    let canonical = |written: &str| match read(ParamType::Decimal, text(written)) {
        Ok(Bound::Decimal(value)) => Some(value),
        _ => None,
    };
    assert_eq!(canonical("176.25").as_deref(), Some("176.25"));
    assert_eq!(canonical("0073.720").as_deref(), Some("73.720"));
    assert_eq!(canonical("-0.00").as_deref(), Some("0.00"));
    assert_eq!(canonical("-12").as_deref(), Some("-12"));
    let widest = format!("{}.{}", "9".repeat(20), "1".repeat(18));
    assert_eq!(canonical(&widest).as_deref(), Some(widest.as_str()));
    assert_eq!(
        canonical(&format!("{}.{}", "9".repeat(20), "1".repeat(19))),
        None
    );
    for bad in [
        "", ".5", "5.", "1,5", "1e5", "+1", "--1", "1.2.3", "NaN", " 1",
    ] {
        assert_eq!(canonical(bad), None, "{bad}");
    }
    // A JSON number may have lost digits already.
    assert!(matches!(
        read(ParamType::Decimal, Given::Json(json!(176.25))),
        Err(Problem::NotOfType { .. })
    ));
    assert_eq!(
        read(ParamType::Decimal, Given::Json(json!("99999999.99"))),
        Ok(Bound::Decimal("99999999.99".into()))
    );
}

#[test]
fn dates_are_days_the_calendar_has() {
    assert_eq!(
        read(ParamType::Date, text("2026-12-01")),
        Ok(Bound::Date("2026-12-01".into()))
    );
    assert!(read(ParamType::Date, text("2024-02-29")).is_ok());
    assert!(read(ParamType::Date, text("2000-02-29")).is_ok());
    for bad in [
        "2026-02-30",
        "2025-02-29",
        "1900-02-29",
        "2026-13-01",
        "2026-00-10",
        "0000-01-01",
        "2026-1-01",
        "26-12-01",
        "2026/12/01",
        "2026-12-01T00:00",
        "",
        "２０２６-12-01",
    ] {
        assert!(read(ParamType::Date, text(bad)).is_err(), "{bad}");
    }
}

#[test]
fn timestamps_have_no_zone() {
    let canonical = |written: &str| match read(ParamType::Timestamp, text(written)) {
        Ok(Bound::Timestamp(value)) => Some(value),
        _ => None,
    };
    assert_eq!(
        canonical("2026-12-16 14:18").as_deref(),
        Some("2026-12-16 14:18:00")
    );
    assert_eq!(
        canonical("2026-12-16T14:18:05").as_deref(),
        Some("2026-12-16 14:18:05")
    );
    assert_eq!(
        canonical("2026-12-16 14:18:05.123456").as_deref(),
        Some("2026-12-16 14:18:05.123456")
    );
    for bad in [
        "2026-12-16 14:18:05Z",
        "2026-12-16T14:18:05+01:00",
        "2026-12-16 24:00",
        "2026-12-16 14:60",
        "2026-12-16 14:18:60",
        "2026-12-16 14:18:05.1234567",
        "2026-12-16 14:18:05.",
        "2026-12-16",
        "2026-02-30 10:00",
        "2026-12-16x14:18",
    ] {
        assert_eq!(canonical(bad), None, "{bad}");
    }
}

#[test]
fn text_and_booleans() {
    assert_eq!(
        read(ParamType::Text, text("O'Brien; -- $1 ?")),
        Ok(Bound::Text("O'Brien; -- $1 ?".into()))
    );
    assert!(read(ParamType::Text, text("a\0b")).is_err());
    assert!(read(ParamType::Text, text(&"x".repeat(MAX_TEXT_CHARS + 1))).is_err());
    assert!(read(ParamType::Text, Given::Json(json!(5))).is_err());
    assert_eq!(
        read(ParamType::Boolean, text("true")),
        Ok(Bound::Bool(true))
    );
    assert_eq!(
        read(ParamType::Boolean, Given::Json(json!(false))),
        Ok(Bound::Bool(false))
    );
    for bad in ["TRUE", "1", "yes", ""] {
        assert!(read(ParamType::Boolean, text(bad)).is_err(), "{bad}");
    }
    assert!(read(ParamType::Boolean, Given::Json(json!("true"))).is_err());
    let mut status = parameter("status", ParamType::Text);
    status.choices = Some(vec!["paid".into(), "new".into()]);
    assert_eq!(
        read_value(&status, &text("paid")),
        Ok(Bound::Text("paid".into()))
    );
    assert_eq!(
        read_value(&status, &text("lost")),
        Err(Problem::NotAChoice("status".into()))
    );
}

#[test]
fn null_only_from_json_and_only_where_it_may_be() {
    let mut email = parameter("email", ParamType::Text);
    assert_eq!(
        read_value(&email, &Given::Json(Json::Null)),
        Err(Problem::Null("email".into()))
    );
    email.nullable = true;
    assert_eq!(
        read_value(&email, &Given::Json(Json::Null)),
        Ok(Bound::Null(Typed::Text))
    );
    // A null keeps its parameter's type, which BigQuery is sent.
    let mut amount = parameter("amount", ParamType::Decimal);
    amount.nullable = true;
    assert_eq!(
        read_value(&amount, &Given::Json(Json::Null)).map(Bound::param),
        Ok(tabletist_db::agent::Param::NullOf(Typed::Decimal))
    );
    // A type this version cannot read takes no null either.
    let mut money = parameter("money", ParamType::Unknown("money".into()));
    money.nullable = true;
    assert_eq!(
        read_value(&money, &Given::Json(Json::Null)),
        Err(Problem::UnknownType("money".into()))
    );
    // The word is a word.
    assert_eq!(
        read_value(&email, &text("null")),
        Ok(Bound::Text("null".into()))
    );
    let unknown = parameter("p", ParamType::Unknown("money".into()));
    assert_eq!(
        read_value(&unknown, &text("1")),
        Err(Problem::UnknownType("p".into()))
    );
}

#[test]
fn bind_fills_the_slots_in_order_and_names_no_value() {
    let month = parameter("month", ParamType::Date);
    // PostgreSQL's `$1` twice is one slot; `?` twice is two that name it.
    for slots in [vec![0], vec![0, 0]] {
        let bound = bind(
            std::slice::from_ref(&month),
            &slots,
            &[("month".into(), text("2026-12-01"))],
        )
        .unwrap();
        assert_eq!(bound.len(), slots.len());
        assert!(
            bound
                .iter()
                .all(|value| *value == Bound::Date("2026-12-01".into()))
        );
    }
    let params = [
        parameter("customer_id", ParamType::Integer),
        Parameter {
            nullable: true,
            ..parameter("email", ParamType::Text)
        },
    ];
    let slots = [0, 1, 1];
    let given = |pairs: &[(&str, Given)]| -> Vec<(String, Given)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect()
    };
    assert_eq!(
        bind(
            &params,
            &slots,
            &given(&[
                ("customer_id", text("3")),
                ("email", Given::Json(Json::Null))
            ])
        ),
        Ok(vec![
            Bound::Int(3),
            Bound::Null(Typed::Text),
            Bound::Null(Typed::Text)
        ])
    );
    assert_eq!(
        bind(&params, &slots, &given(&[("customer_id", text("3"))])),
        Err(Problem::Missing("email".into()))
    );
    assert_eq!(
        bind(
            &params,
            &slots,
            &given(&[("customer_id", text("3")), ("customer_id", text("4"))])
        ),
        Err(Problem::Twice("customer_id".into()))
    );
    assert_eq!(
        bind(
            &params,
            &slots,
            &given(&[("customer_id", text("3")), ("sql", text("DROP TABLE x"))])
        ),
        Err(Problem::Unknown("sql".into()))
    );
    let wrong = bind(
        &params,
        &slots,
        &given(&[("customer_id", text("secret-value")), ("email", text("x"))]),
    )
    .unwrap_err();
    assert!(!wrong.to_string().contains("secret-value"), "{wrong}");
    assert!(wrong.to_string().contains("customer_id"), "{wrong}");
    let many: Vec<(String, Given)> = (0..=MAX_PARAMETERS)
        .map(|index| (format!("p{index}"), text("1")))
        .collect();
    assert_eq!(bind(&params, &slots, &many), Err(Problem::TooMany));
    let large = given(&[("email", text(&"x".repeat(MAX_VALUES_BYTES)))]);
    assert_eq!(bind(&params, &slots, &large), Err(Problem::TooLarge));
}

#[test]
fn a_contract_fits_its_statement() {
    let month = parameter("month", ParamType::Date);
    assert_eq!(
        check_contract(std::slice::from_ref(&month), &[0], 1),
        Ok(())
    );
    assert_eq!(
        check_contract(std::slice::from_ref(&month), &[0, 0], 2),
        Ok(())
    );
    assert_eq!(
        check_contract(std::slice::from_ref(&month), &[0], 2),
        Err(ContractFault::SlotCount {
            expected: 2,
            given: 1
        })
    );
    assert_eq!(
        check_contract(std::slice::from_ref(&month), &[1], 1),
        Err(ContractFault::NoSuchParameter(0))
    );
    let two = [month.clone(), parameter("day", ParamType::Date)];
    assert_eq!(
        check_contract(&two, &[0], 1),
        Err(ContractFault::Unused("day".into()))
    );
    assert_eq!(
        check_contract(&[month.clone(), month.clone()], &[0, 1], 2),
        Err(ContractFault::SameName("month".into()))
    );
    assert_eq!(
        check_contract(&[parameter("Month", ParamType::Date)], &[0], 1),
        Err(ContractFault::BadName(0))
    );
    let mut chosen = parameter("n", ParamType::Integer);
    chosen.choices = Some(vec!["1".into()]);
    assert_eq!(
        check_contract(&[chosen], &[0], 1),
        Err(ContractFault::Choices("n".into()))
    );
    let mut empty = parameter("s", ParamType::Text);
    empty.choices = Some(Vec::new());
    assert_eq!(
        check_contract(&[empty], &[0], 1),
        Err(ContractFault::Choices("s".into()))
    );
    let mut wordy = parameter("s", ParamType::Text);
    wordy.description = "x".repeat(MAX_PARAMETER_DESCRIPTION_CHARS + 1);
    assert_eq!(
        check_contract(&[wordy], &[0], 1),
        Err(ContractFault::TooLong("s".into()))
    );
}

#[test]
fn a_parameter_reads_its_type_as_a_word_and_keeps_an_unknown_one() {
    let read: Parameter =
        serde_json::from_str(r#"{"name":"m","type":"money","nullable":true}"#).unwrap();
    assert_eq!(read.kind, ParamType::Unknown("money".into()));
    assert!(!read.kind.is_known());
    assert_eq!(
        serde_json::to_value(&read).unwrap(),
        json!({"name":"m","type":"money","nullable":true})
    );
    assert!(serde_json::from_str::<Parameter>(r#"{"name":"m","type":"date","sql":"x"}"#).is_err());
}

#[test]
fn a_strict_object_refuses_a_key_twice_at_any_depth() {
    assert_eq!(
        strict_object(r#"{"month":"2026-12-01","n":1}"#),
        Ok(vec![
            ("month".to_owned(), json!("2026-12-01")),
            ("n".to_owned(), json!(1))
        ])
    );
    assert_eq!(
        strict_object(r#"{"month":"2026-12-01","month":"2026-11-01"}"#),
        Err(StrictError::DuplicateKey)
    );
    assert_eq!(
        strict_object(r#"{"a":{"b":1,"b":2}}"#),
        Err(StrictError::DuplicateKey)
    );
    assert_eq!(
        strict_object(r#"{"a":[{"b":1,"b":2}]}"#),
        Err(StrictError::DuplicateKey)
    );
    for bad in ["[1]", "1", "\"x\"", "{", "{} {}", "", "null"] {
        assert_eq!(strict_object(bad), Err(StrictError::NotAnObject), "{bad}");
    }
    let deep = format!("{{\"a\":{}1{}}}", "[".repeat(40), "]".repeat(40));
    assert_eq!(strict_object(&deep), Err(StrictError::TooDeep));
    let large = format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_VALUES_BYTES));
    assert_eq!(strict_object(&large), Err(StrictError::TooLarge));
}

#[test]
fn debug_output_leaves_values_out() {
    let shown = format!(
        "{:?} {:?}",
        Given::Text("hunter2".into()),
        Bound::Decimal("hunter2".into())
    );
    assert!(!shown.contains("hunter2"), "{shown}");
}
