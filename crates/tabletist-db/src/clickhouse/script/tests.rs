use super::*;

const OF_ALL: &[[&str; 5]] = &[
    ["database", "shop", "", "", ""],
    ["function", "sum", "System", "1", "1"],
    ["function", "lower", "System", "1", "0"],
    ["function", "arrayMap", "System", "0", "0"],
    ["combinator", "If", "", "", ""],
];

fn known_by(rows: &[[&str; 5]], wanted: &str, names: &[&str]) -> Result<()> {
    let rows: Vec<Vec<Value>> = rows
        .iter()
        .map(|row| row.iter().map(|cell| Value::Text((*cell).into())).collect())
        .collect();
    are_known(&rows, wanted, &names.iter().copied().collect())
}

#[test]
fn a_function_is_taken_only_on_the_servers_word() {
    let names = ["sum", "SUM", "sumIf", "SUMIf", "LOWER", "arrayMap"];
    assert_eq!(known_by(OF_ALL, "shop", &names), Ok(()));
    assert_eq!(known_by(OF_ALL, "", &[]), Ok(()));

    // Each row is needed by what it speaks for.
    for (gone, names) in [
        (0, &[][..]),
        (1, &["sum"]),
        (1, &["SUM"]),
        (1, &["sumIf"]),
        (2, &["Lower"]),
        (4, &["sumIf"]),
    ] {
        let mut rows = OF_ALL.to_vec();
        rows.remove(gone);
        known_by(&rows, "", names).unwrap_err();
    }
    // Read in one case, and so another's in any other.
    known_by(OF_ALL, "", &["ArrayMap"]).unwrap_err();
    // Not an aggregate there, for a combinator to make another of.
    let scalar = [
        OF_ALL[0],
        ["function", "sum", "System", "1", "0"],
        OF_ALL[4],
    ];
    known_by(&scalar, "", &["sumIf"]).unwrap_err();
    known_by(OF_ALL, "", &["sumDistinctIf"]).unwrap_err();
    // Not checked at all.
    known_by(OF_ALL, "", &["file"]).unwrap_err();

    for name in ["SUM", "sumIf", "Lower", "sum"] {
        for origin in [
            "SQLUserDefined",
            "ExecutableUserDefined",
            "WasmUserDefined",
            "",
        ] {
            let mut rows = OF_ALL.to_vec();
            rows.push(["function", name, origin, "0", "0"]);
            let error = known_by(&rows, "", &["sum", "lower"]).unwrap_err();
            assert!(error.to_string().contains("nothing was run"), "{error}");
        }
    }
}

#[test]
fn a_script_runs_in_the_connections_database_alone() {
    known_by(OF_ALL, "other", &[]).unwrap_err();
    let mut rows = OF_ALL.to_vec();
    rows.push(["PRIVATE", "", "", "", ""]);
    let error = known_by(&rows, "", &[]).unwrap_err();
    assert!(!error.to_string().contains("PRIVATE"), "{error}");
}

/// Names go as parameters, and a script with no call asks of none.
#[test]
fn the_question_holds_no_name() {
    let (sql, params) = question(&BTreeSet::new());
    assert!(!sql.contains("FROM") && params.is_empty(), "{sql}");
    let (sql, params) = question(&["SUMIf", "lower"].into());
    assert!(!sql.contains("SUM") && !sql.contains("lower"), "{sql}");
    assert!(sql.ends_with("name IN ({p4:String})"), "{sql}");
    assert_eq!(params, ["SUMIf", "lower", "sum", "If"]);
}

#[test]
fn a_syntax_errors_place_is_read_and_no_word_of_it_kept() {
    let said = |message: &str| super::super::read::server_error(Some("62"), message);
    let error = said("Code: 62. DB::Exception: Syntax error: failed at position 26 (.): PRIVATE");
    assert_eq!(position(&error), Some(26));
    assert!(!format!("{:?}", quiet(error, false)).contains("PRIVATE"));
    for message in [
        "PRIVATE: Syntax error: failed at position 26",
        "Code: 62. DB::Exception: Syntax error: failed at position x",
        "Code: 62. DB::Exception: Syntax error: failed at position 99999999999999999999999",
    ] {
        assert_eq!(position(&said(message)), None, "{message}");
    }
}

#[test]
fn every_error_is_said_in_our_words() {
    for code in [
        "46", "47", "60", "62", "158", "241", "497", "999", "1234567",
    ] {
        let error = super::super::read::server_error(Some(code), "PRIVATE");
        let said = format!("{:?}", quiet(error, false));
        assert!(!said.contains("PRIVATE"), "{said}");
    }
    assert_eq!(quiet(Error::Cancelled, false), Error::Cancelled);
    assert_eq!(quiet(Error::Timeout, false), Error::Timeout);
    // Ours stay, and say which of the two caps was met.
    assert_eq!(
        quiet(Error::query(TOO_LARGE), false),
        Error::query(TOO_LARGE)
    );
    assert_eq!(
        quiet(Error::query(TOO_LARGE), true),
        Error::query(SCRIPT_TOO_LARGE)
    );
    let bare = quiet(Error::query("PRIVATE"), false);
    assert!(!bare.to_string().contains("PRIVATE"), "{bare}");
}

#[tokio::test(start_paused = true)]
async fn a_stopped_statement_is_not_waited_for_without_end() {
    let stop = StopFlag::new();
    let never = until_stopped(std::future::pending::<Result<()>>(), &stop);
    let stopping = async {
        tokio::time::sleep(Duration::from_secs(60)).await;
        stop.stop();
    };
    let started = tokio::time::Instant::now();
    let (ended, ()) = tokio::join!(never, stopping);
    assert_eq!(ended, Err(Error::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(66));
    // One that answers is heard, stopped or not.
    assert_eq!(until_stopped(async { Ok(1) }, &stop).await, Ok(1));
}
