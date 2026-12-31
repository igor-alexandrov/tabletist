//! PostgreSQL through the public `Connection` API. Needs a server: run
//! `docker compose up -d postgres` and set TABLETIST_TEST_PG_URL (see
//! compose.yaml). Without it every test prints "skipped" and passes.

#![allow(clippy::unwrap_used)]

use tabletist_db::plan::{Plan, ResultPlan, read_result};
use tabletist_db::{
    Access, ConnectSpec, Connection, Driver, Error, HostKeys, ObjectKind, Secrets, TlsMode,
};
use tokio::sync::OnceCell;

static FIXTURE: OnceCell<()> = OnceCell::const_new();

fn url() -> Option<String> {
    std::env::var("TABLETIST_TEST_PG_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
}

/// The spec and secrets from the URL, with TLS turned off unless a test asks.
fn spec() -> Option<(ConnectSpec, Secrets)> {
    let (mut spec, secrets) = ConnectSpec::from_url(&url()?).unwrap();
    spec.tls = TlsMode::Disable;
    Some((spec, secrets))
}

async fn load_fixture() {
    FIXTURE
        .get_or_init(|| async {
            let mut config: tokio_postgres::Config = url().unwrap().parse().unwrap();
            config.ssl_mode(tokio_postgres::config::SslMode::Disable);
            let (client, connection) = config.connect(tokio_postgres::NoTls).await.unwrap();
            let task = tokio::spawn(connection);
            client
                .batch_execute(tabletist_db::fixtures::POSTGRES_SQL)
                .await
                .unwrap();
            drop(client);
            let _ = task.await;
        })
        .await;
}

/// A connection to the fixture with the given access, or `None` (test skipped).
async fn connect_as(access: Access) -> Option<Connection> {
    let Some((spec, secrets)) = spec() else {
        eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
        return None;
    };
    load_fixture().await;
    Some(
        Connection::connect_with(&spec, &secrets, &HostKeys::default(), access)
            .await
            .unwrap(),
    )
}

/// A read-only connection to the fixture, or `None` (test skipped).
async fn connect() -> Option<Connection> {
    connect_as(Access::ReadOnly).await
}

#[tokio::test]
async fn connections_report_postgres_and_list_databases() {
    let Some(connection) = connect().await else {
        return;
    };
    assert_eq!(connection.driver(), Driver::Postgres);
    let databases = connection.list_databases().await.unwrap();
    let (spec, _) = spec().unwrap();
    let configured = if spec.database.is_empty() {
        spec.user
    } else {
        spec.database
    };
    assert!(databases.contains(&configured), "{databases:?}");
    assert!(!databases.contains(&"template0".to_owned()));
}

#[tokio::test]
async fn schemas_include_public_and_billing() {
    let Some(connection) = connect().await else {
        return;
    };
    let schemas = connection.list_schemas().await.unwrap();
    for schema in ["public", "billing", "pg_catalog"] {
        assert!(
            schemas.contains(&schema.to_owned()),
            "{schema} in {schemas:?}"
        );
    }
}

#[tokio::test]
async fn objects_have_kinds_and_estimates() {
    let Some(connection) = connect().await else {
        return;
    };
    let objects = connection.list_objects("public").await.unwrap();
    let find = |name: &str| objects.iter().find(|object| object.name == name).unwrap();
    assert_eq!(find("users").kind, ObjectKind::Table);
    assert_eq!(find("active_users").kind, ObjectKind::View);
    assert_eq!(find("user_counts").kind, ObjectKind::MaterializedView);
    assert_eq!(find("weird \"name\"").kind, ObjectKind::Table);
    assert_eq!(find("big").estimated_rows, Some(100_000));
    let names: Vec<&str> = objects.iter().map(|object| object.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "objects are sorted by name");
}

#[tokio::test]
async fn a_wrong_password_is_an_auth_error() {
    let Some((spec, _)) = spec() else { return };
    let secrets = Secrets {
        password: Some("definitely wrong".into()),
        ..Secrets::default()
    };
    let result = Connection::connect(&spec, &secrets).await;
    assert!(matches!(result, Err(Error::Auth(_))), "{:?}", result.err());
}

#[tokio::test]
/// The server was reached and refused: its own code and words, not "could
/// not connect" (which would send the user checking the host and port).
async fn a_missing_database_is_the_servers_own_error() {
    let Some((mut spec, secrets)) = spec() else {
        return;
    };
    spec.database = "no_such_database".into();
    match Connection::connect(&spec, &secrets).await {
        Err(Error::Query { code, message, .. }) => {
            assert_eq!(code.as_deref(), Some("3D000"));
            assert!(message.contains("no_such_database"), "{message}");
        }
        other => panic!("{:?}", other.err()),
    }
}

#[tokio::test]
async fn required_channel_binding_connects_and_reopens_over_scram_plus() {
    let Some(url) = url() else {
        eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
        return;
    };
    let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
    spec.channel_binding = tabletist_db::ChannelBinding::Require;
    for mode in [TlsMode::Prefer, TlsMode::Require] {
        spec.tls = mode;
        let connection = Connection::connect(&spec, &secrets).await.unwrap();
        assert!(connection.is_encrypted());
        assert!(connection.list_schemas().await.is_ok());
    }
    spec.tls = TlsMode::Disable;
    assert!(matches!(
        Connection::connect(&spec, &secrets).await,
        Err(Error::InvalidSpec(_))
    ));
}

#[tokio::test]
async fn required_channel_binding_rejects_password_only_authentication_over_tls() {
    let Ok(url) = std::env::var("TABLETIST_TEST_PG_PASSWORD_URL") else {
        eprintln!("skipped: TABLETIST_TEST_PG_PASSWORD_URL is not set");
        return;
    };
    let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
    spec.tls = TlsMode::Require;
    let connection = Connection::connect(&spec, &secrets).await.unwrap();
    assert!(connection.is_encrypted());
    spec.channel_binding = tabletist_db::ChannelBinding::Require;
    let refused = Connection::connect(&spec, &secrets).await;
    assert!(matches!(refused, Err(Error::Auth(message)) if message.contains("SCRAM-SHA-256-PLUS")));
}

#[tokio::test]
async fn tls_modes_behave_like_libpq() {
    let Some((mut spec, secrets)) = spec() else {
        return;
    };
    // The compose server has a self-signed certificate.
    for mode in [TlsMode::Prefer, TlsMode::Require] {
        spec.tls = mode;
        let conn = Connection::connect(&spec, &secrets).await;
        assert!(conn.is_ok_and(|conn| conn.is_encrypted()), "{mode:?}");
    }
    spec.tls = TlsMode::Disable;
    let conn = Connection::connect(&spec, &secrets).await.unwrap();
    assert!(!conn.is_encrypted());
    spec.tls = TlsMode::VerifyFull;
    let result = Connection::connect(&spec, &secrets).await;
    assert!(matches!(result, Err(Error::Tls(_))), "{:?}", result.err());
    // Without a CA file, verify-ca would trust any public certificate for
    // any host, so it is refused before connecting.
    spec.tls = TlsMode::VerifyCa;
    spec.ca_file = None;
    let result = Connection::connect(&spec, &secrets).await;
    assert!(
        matches!(&result, Err(Error::Tls(message)) if message.contains("needs a CA file")),
        "{:?}",
        result.err()
    );
}

#[tokio::test]
async fn a_user_is_required() {
    let spec = ConnectSpec {
        driver: Driver::Postgres,
        user: String::new(),
        ..ConnectSpec::default()
    };
    assert!(matches!(
        Connection::connect(&spec, &Secrets::default()).await,
        Err(Error::InvalidSpec(_))
    ));
}

use tabletist_db::ObjectRef;

#[tokio::test]
async fn users_structure_has_types_defaults_comments_key_and_indexes() {
    let Some(connection) = connect().await else {
        return;
    };
    let structure = connection
        .describe(&ObjectRef::new("public", "users"))
        .await
        .unwrap();
    let column = |name: &str| structure.columns.iter().find(|c| c.name == name).unwrap();
    assert_eq!(structure.columns[0].name, "id");
    assert_eq!(column("id").type_name, "integer");
    assert!(!column("id").nullable);
    assert_eq!(column("created_at").type_name, "timestamp with time zone");
    assert!(
        column("created_at")
            .default
            .as_deref()
            .unwrap()
            .contains("2026-01-01")
    );
    assert_eq!(column("balance").type_name, "numeric(14,2)");
    assert_eq!(column("tags").type_name, "text[]");
    assert_eq!(column("mood").type_name, "mood");
    assert_eq!(column("email").comment.as_deref(), Some("Login address"));
    assert_eq!(structure.primary_key, vec!["id".to_owned()]);
    let pkey = structure
        .indexes
        .iter()
        .find(|i| i.name == "users_pkey")
        .unwrap();
    assert!(pkey.primary && pkey.unique);
    assert_eq!(pkey.method.as_deref(), Some("btree"));
    let email = structure
        .indexes
        .iter()
        .find(|i| i.name == "users_email_key")
        .unwrap();
    assert!(email.unique && !email.primary);
    assert_eq!(email.columns, vec!["email".to_owned()]);
}

#[tokio::test]
async fn a_table_and_a_view_say_their_own_comments() {
    let Some(connection) = connect().await else {
        return;
    };
    let comment = |name: &'static str| {
        let connection = &connection;
        async move {
            connection
                .describe(&ObjectRef::new("public", name))
                .await
                .unwrap()
                .comment
        }
    };
    assert_eq!(
        comment("users").await.as_deref(),
        Some("People who sign in")
    );
    assert_eq!(
        comment("active_users").await.as_deref(),
        Some("Users who can sign in")
    );
    assert_eq!(
        comment("user_counts").await.as_deref(),
        Some("Users by whether they are active")
    );
    assert_eq!(comment("orders").await, None);
}

#[tokio::test]
async fn enums_and_check_lists_describe_their_allowed_values() {
    let Some(connection) = connect().await else {
        return;
    };
    let structure = connection
        .describe(&ObjectRef::new("public", "tickets"))
        .await
        .unwrap();
    let allowed = |name: &str| {
        structure
            .columns
            .iter()
            .find(|c| c.name == name)
            .unwrap()
            .allowed_values
            .clone()
    };
    let list = |items: &[&str]| Some(items.iter().map(|item| (*item).to_owned()).collect());
    assert_eq!(
        allowed("size"),
        list(&["small", "medium", "large"]),
        "enum labels in their sort order"
    );
    assert_eq!(allowed("status"), list(&["open", "closed"]), "IN (...)");
    assert_eq!(
        allowed("channel"),
        list(&["web", "phone"]),
        "= ANY (ARRAY[...])"
    );
    assert_eq!(allowed("code"), None, "a CHECK that is no list");
    assert_eq!(allowed("kind"), None, "free text, however it repeats");
    assert_eq!(allowed("grade").map(|values| values.len()), Some(9));
    assert_eq!(allowed("done"), None, "booleans need no list");
    assert_eq!(allowed("id"), None);
}

#[tokio::test]
async fn foreign_keys_name_their_target_and_actions() {
    let Some(connection) = connect().await else {
        return;
    };
    let orders = connection
        .describe(&ObjectRef::new("public", "orders"))
        .await
        .unwrap();
    let key = &orders.foreign_keys[0];
    assert_eq!(key.name.as_deref(), Some("orders_user_id_fkey"));
    assert_eq!(key.columns, vec!["user_id".to_owned()]);
    assert_eq!(
        (key.ref_schema.as_str(), key.ref_table.as_str()),
        ("public", "users")
    );
    assert_eq!(key.ref_columns, vec!["id".to_owned()]);
    assert_eq!(key.on_delete, "CASCADE");
    assert_eq!(key.on_update, "NO ACTION");
    let composite = orders
        .indexes
        .iter()
        .find(|i| i.name == "orders_user_total_idx")
        .unwrap();
    assert_eq!(
        composite.columns,
        vec!["user_id".to_owned(), "total".to_owned()]
    );
    let invoices = connection
        .describe(&ObjectRef::new("billing", "invoices"))
        .await
        .unwrap();
    assert_eq!(invoices.foreign_keys[0].ref_schema, "public");
    assert_eq!(invoices.foreign_keys[0].on_update, "RESTRICT");
    assert_eq!(invoices.foreign_keys[0].on_delete, "SET NULL");
}

#[tokio::test]
async fn views_and_quoted_names_describe_and_missing_objects_fail() {
    let Some(connection) = connect().await else {
        return;
    };
    let view = connection
        .describe(&ObjectRef::new("public", "active_users"))
        .await
        .unwrap();
    assert_eq!(view.columns.len(), 2);
    assert!(view.primary_key.is_empty() && view.indexes.is_empty());
    let weird = connection
        .describe(&ObjectRef::new("public", "weird \"name\""))
        .await
        .unwrap();
    assert_eq!(weird.columns[1].name, "select");
    assert!(matches!(
        connection.describe(&ObjectRef::new("public", "nope")).await,
        Err(Error::Query { .. })
    ));
}

#[tokio::test]
async fn generated_and_always_identity_columns_say_so() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP TABLE IF EXISTS catalog_generated;
             CREATE TABLE catalog_generated (
                 id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                 seq bigint GENERATED BY DEFAULT AS IDENTITY,
                 title text NOT NULL,
                 slug text GENERATED ALWAYS AS (lower(title)) STORED
             )",
        )
        .await
        .unwrap();
    let structure = connection
        .describe(&ObjectRef::new("public", "catalog_generated"))
        .await;
    admin
        .batch_execute("DROP TABLE catalog_generated")
        .await
        .unwrap();
    let generated: Vec<(String, bool)> = structure
        .unwrap()
        .columns
        .into_iter()
        .map(|column| (column.name, column.generated))
        .collect();
    assert_eq!(
        generated,
        [
            ("id".to_owned(), true),
            // By default: the database takes a value when given one.
            ("seq".to_owned(), false),
            ("title".to_owned(), false),
            ("slug".to_owned(), true),
        ]
    );
}

#[tokio::test]
async fn identity_and_serial_columns_say_so() {
    let Some(connection) = connect_as(Access::ReadOnly).await else {
        return;
    };
    // A sequence of the test's own: the fixture's are dropped without
    // CASCADE when it loads, and a table left behind that leaned on one
    // would fail every later load.
    on_its_own_tables(
        "DROP TABLE IF EXISTS identity_cols; DROP SEQUENCE IF EXISTS identity_tick",
        "CREATE SEQUENCE identity_tick;
         CREATE TABLE identity_cols (
             id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
             seq bigint GENERATED BY DEFAULT AS IDENTITY,
             n serial,
             ticked bigint NOT NULL DEFAULT nextval('identity_tick'),
             title text NOT NULL DEFAULT 'none',
             fixed serial,
             bare serial
         );
         ALTER TABLE identity_cols ALTER COLUMN fixed SET DEFAULT 42;
         ALTER TABLE identity_cols ALTER COLUMN bare DROP DEFAULT",
        async move {
            let structure = connection
                .describe(&ObjectRef::new("public", "identity_cols"))
                .await
                .unwrap();
            let identity: Vec<(&str, bool)> = structure
                .columns
                .iter()
                .map(|column| (column.name.as_str(), column.identity))
                .collect();
            // `ticked` draws on a sequence that is not its own: that is a
            // default like any other, and the user may want to see it.
            assert_eq!(
                identity,
                [
                    ("id", true),
                    ("seq", true),
                    ("n", true),
                    ("ticked", false),
                    ("title", false),
                    // Each still owns its sequence, and no longer draws
                    // on it: one gets 42, the other nothing.
                    ("fixed", false),
                    ("bare", false),
                ]
            );
        },
    )
    .await;
}

#[tokio::test]
async fn a_partial_index_says_so_and_is_not_the_row_key() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP TABLE IF EXISTS catalog_partial;
             CREATE TABLE catalog_partial (a integer NOT NULL, b integer NOT NULL);
             CREATE UNIQUE INDEX catalog_partial_whole ON catalog_partial (a);
             CREATE UNIQUE INDEX catalog_partial_part ON catalog_partial (b) WHERE b > 0",
        )
        .await
        .unwrap();
    let structure = connection
        .describe(&ObjectRef::new("public", "catalog_partial"))
        .await;
    admin
        .batch_execute("DROP TABLE catalog_partial")
        .await
        .unwrap();
    let structure = structure.unwrap();
    let partial: Vec<(&str, bool)> = structure
        .indexes
        .iter()
        .map(|index| (index.name.as_str(), index.partial))
        .collect();
    assert_eq!(
        partial,
        [
            ("catalog_partial_part", true),
            ("catalog_partial_whole", false)
        ]
    );
    // `catalog_partial_part` comes first by name and its column cannot be
    // NULL: only its condition keeps it from being the key.
    assert_eq!(structure.row_key(), Some(vec!["a".to_owned()]));
}

/// An index shows `a` for a column under another collation or operator
/// class, and an expression as its text, which a column may be called too.
/// Only an index over whole columns, compared as they compare, is a key.
#[tokio::test]
async fn only_an_index_over_whole_columns_as_they_compare_is_the_row_key() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            r#"DROP TABLE IF EXISTS catalog_keys;
               DROP COLLATION IF EXISTS catalog_keys_nocase;
               CREATE COLLATION catalog_keys_nocase
                   (provider = icu, locale = 'und-u-ks-level2', deterministic = false);
               CREATE TABLE catalog_keys (
                   a text COLLATE catalog_keys_nocase NOT NULL,
                   b text NOT NULL,
                   "lower(b)" text NOT NULL,
                   c integer NOT NULL,
                   d text NOT NULL,
                   "Odd name" text NOT NULL,
                   e integer
               );
               CREATE UNIQUE INDEX catalog_keys_1_collated ON catalog_keys (a COLLATE "C");
               CREATE UNIQUE INDEX catalog_keys_2_expression ON catalog_keys (lower(b));
               CREATE UNIQUE INDEX catalog_keys_3_pattern ON catalog_keys (d text_pattern_ops);
               CREATE UNIQUE INDEX catalog_keys_4_mixed ON catalog_keys (c, lower(b));
               CREATE UNIQUE INDEX catalog_keys_5_plain
                   ON catalog_keys (c, "Odd name" DESC) INCLUDE (e);
               INSERT INTO catalog_keys VALUES
                   ('x', 'p', 'q', 1, 'r', 's', NULL), ('X', 't', 'u', 2, 'v', 'w', NULL)"#,
        )
        .await
        .unwrap();
    let structure = connection
        .describe(&ObjectRef::new("public", "catalog_keys"))
        .await;
    let twins = admin
        .query_one("SELECT count(*) FROM catalog_keys WHERE a = 'x'", &[])
        .await;
    admin
        .batch_execute("DROP TABLE catalog_keys; DROP COLLATION catalog_keys_nocase")
        .await
        .unwrap();
    // Why the first index is no key: unique byte for byte, and the column
    // compares without case.
    assert_eq!(twins.unwrap().get::<_, i64>(0), 2);
    let structure = structure.unwrap();
    let list =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() };
    let indexes: Vec<_> = structure
        .indexes
        .iter()
        .map(|index| {
            (
                index.name.as_str(),
                index.columns.clone(),
                index.key_columns.clone(),
            )
        })
        .collect();
    assert_eq!(
        indexes,
        [
            ("catalog_keys_1_collated", list(&["a"]), None),
            ("catalog_keys_2_expression", list(&["lower(b)"]), None),
            ("catalog_keys_3_pattern", list(&["d"]), None),
            ("catalog_keys_4_mixed", list(&["c", "lower(b)"]), None),
            (
                "catalog_keys_5_plain",
                list(&["c", "\"Odd name\""]),
                Some(list(&["c", "Odd name"]))
            ),
        ]
    );
    assert_eq!(structure.row_key(), Some(list(&["c", "Odd name"])));
}

/// The columns a primary key only carries along (`INCLUDE`) are in its index
/// and are no part of the key: they may repeat, and may be NULL.
#[tokio::test]
async fn a_primary_keys_included_columns_are_not_key_columns() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP TABLE IF EXISTS catalog_included;
             CREATE TABLE catalog_included (
                 id integer, payload text, PRIMARY KEY (id) INCLUDE (payload)
             )",
        )
        .await
        .unwrap();
    let structure = connection
        .describe(&ObjectRef::new("public", "catalog_included"))
        .await;
    admin
        .batch_execute("DROP TABLE catalog_included")
        .await
        .unwrap();
    let structure = structure.unwrap();
    assert_eq!(structure.primary_key, vec!["id".to_owned()]);
    assert_eq!(structure.row_key(), Some(vec!["id".to_owned()]));
}

/// A `CREATE UNIQUE INDEX CONCURRENTLY` that failed leaves its index behind,
/// still called unique, over rows that are not.
#[tokio::test]
async fn an_index_left_invalid_does_not_count_as_unique() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP TABLE IF EXISTS catalog_invalid;
             CREATE TABLE catalog_invalid (a integer NOT NULL);
             INSERT INTO catalog_invalid VALUES (1), (1)",
        )
        .await
        .unwrap();
    // On its own: it cannot run in the transaction a batch is.
    let built = admin
        .batch_execute(
            "CREATE UNIQUE INDEX CONCURRENTLY catalog_invalid_broken ON catalog_invalid (a)",
        )
        .await;
    let structure = connection
        .describe(&ObjectRef::new("public", "catalog_invalid"))
        .await;
    admin
        .batch_execute("DROP TABLE catalog_invalid")
        .await
        .unwrap();
    assert!(built.is_err(), "the duplicates must fail the build");
    let structure = structure.unwrap();
    let unique: Vec<(&str, bool)> = structure
        .indexes
        .iter()
        .map(|index| (index.name.as_str(), index.unique))
        .collect();
    assert_eq!(unique, [("catalog_invalid_broken", false)]);
    assert_eq!(structure.row_key(), None);
}

use std::time::Duration;

use tabletist_db::{Filter, FilterOp, RowPage, RowQuery, Sort, SortDir, Value, ValueKind};

fn users(limit: u32) -> RowQuery {
    RowQuery::new(ObjectRef::new("public", "users"), limit)
}

fn ids(page: &RowPage) -> Vec<i64> {
    page.rows
        .iter()
        .map(|row| match row[0] {
            Value::Int(id) => id,
            ref other => panic!("id is {other:?}"),
        })
        .collect()
}

fn filtered(column: &str, op: FilterOp, value: &str) -> RowQuery {
    let mut query = users(50);
    query.filters = vec![Filter {
        column: column.into(),
        op,
        value: value.into(),
    }];
    query
}

#[tokio::test]
async fn pages_have_typed_values_and_kinds() {
    let Some(connection) = connect().await else {
        return;
    };
    let page = connection.fetch_rows(&users(2)).await.unwrap();
    assert_eq!(ids(&page), vec![1, 2]);
    assert!(page.has_more && page.ordered_by_key);
    let kind = |name: &str| page.columns.iter().find(|c| c.name == name).unwrap().kind;
    assert_eq!(kind("id"), ValueKind::Numeric);
    assert_eq!(kind("active"), ValueKind::Bool);
    assert_eq!(kind("meta"), ValueKind::Json);
    assert_eq!(kind("created_at"), ValueKind::Temporal);
    assert_eq!(kind("avatar"), ValueKind::Binary);
    assert_eq!(kind("tags"), ValueKind::Other);
    let ada = &page.rows[0];
    assert_eq!(ada[4], Value::Bool(true));
    assert_eq!(ada[6], Value::Bytes(vec![0x89, 0x50, 0x4e, 0x47].into()));
    assert_eq!(ada[7], Value::Float(99.5));
    assert_eq!(ada[8], Value::Text("123456789012.34".into()));
    assert_eq!(ada[9], Value::Text("{math,engines}".into()));
    assert_eq!(ada[10], Value::Text("happy".into()));
    assert_eq!(page.rows[1][5], Value::Null);
}

#[tokio::test]
async fn sorting_paging_and_counting_work() {
    let Some(connection) = connect().await else {
        return;
    };
    let mut query = users(5);
    query.sort = vec![Sort {
        column: "email".into(),
        dir: SortDir::Desc,
    }];
    assert_eq!(
        ids(&connection.fetch_rows(&query).await.unwrap()),
        vec![3, 5, 4, 2, 1]
    );
    let mut deep = RowQuery::new(ObjectRef::new("public", "big"), 300);
    deep.offset = 99_900;
    let page = connection.fetch_rows(&deep).await.unwrap();
    assert_eq!(page.rows.len(), 100);
    assert!(!page.has_more);
    assert_eq!(
        connection
            .count_rows(&RowQuery::new(ObjectRef::new("public", "big"), 1))
            .await
            .unwrap(),
        100_000
    );
    let events = connection
        .fetch_rows(&RowQuery::new(ObjectRef::new("public", "events"), 50))
        .await
        .unwrap();
    assert!(!events.ordered_by_key);
}

#[tokio::test]
async fn filters_work_on_every_type() {
    let Some(connection) = connect().await else {
        return;
    };
    let rows = |query: RowQuery| {
        let connection = &connection;
        async move { ids(&connection.fetch_rows(&query).await.unwrap()) }
    };
    assert_eq!(rows(filtered("id", FilterOp::Ge, "4")).await, vec![4, 5]);
    assert_eq!(rows(filtered("id", FilterOp::In, "1, 3")).await, vec![1, 3]);
    assert_eq!(
        rows(filtered("name", FilterOp::IsNull, "")).await,
        Vec::<i64>::new()
    );
    assert_eq!(
        rows(filtered("meta", FilterOp::IsNull, "")).await,
        vec![2, 4, 5]
    );
    assert_eq!(
        rows(filtered("active", FilterOp::Eq, "false")).await,
        vec![2]
    );
    assert_eq!(
        rows(filtered("name", FilterOp::Contains, "ZO")).await,
        vec![3]
    );
    assert_eq!(
        rows(filtered("name", FilterOp::Contains, "50%")).await,
        vec![4]
    );
    assert_eq!(
        rows(filtered("tags", FilterOp::Contains, "math")).await,
        vec![1]
    );
    assert_eq!(
        connection
            .count_rows(&filtered("id", FilterOp::Lt, "3"))
            .await
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn quotes_and_backslashes_in_filter_values_are_just_text() {
    let Some(connection) = connect().await else {
        return;
    };
    let rows = connection
        .fetch_rows(&filtered("name", FilterOp::Eq, r"O'Brien C:\temp"))
        .await
        .unwrap();
    assert_eq!(ids(&rows), vec![5]);
    let rows = connection
        .fetch_rows(&filtered("name", FilterOp::Eq, "x' OR '1'='1"))
        .await
        .unwrap();
    assert!(rows.rows.is_empty());
    // Values are E'' literals, so the result does not hang on the session's
    // standard_conforming_strings.
    for (op, value, expected) in [
        (FilterOp::In, r"Bob, O'Brien C:\temp", vec![2, 5]),
        (FilterOp::In, r"x\', 1) OR (1=1", vec![]),
        (FilterOp::Contains, r"'brien c:\t", vec![5]),
        (FilterOp::Contains, r"\", vec![5]),
        (FilterOp::StartsWith, r"O'Brien C:\", vec![5]),
        (FilterOp::Contains, r"x\' OR 1=1 --", vec![]),
    ] {
        let rows = connection
            .fetch_rows(&filtered("name", op, value))
            .await
            .unwrap_or_else(|error| panic!("{op:?} {value}: {error}"));
        assert_eq!(ids(&rows), expected, "{op:?} {value}");
    }
}

#[tokio::test]
async fn a_raw_where_cannot_write_or_leave_read_only_mode() {
    for access in [Access::ReadOnly, Access::Writable] {
        let Some(connection) = connect_as(access).await else {
            return;
        };
        for raw in [
            "1 = 1; DELETE FROM users",
            "1=1) ; COMMIT; DELETE FROM users; SELECT (1",
            "nextval('tick') > 0",
        ] {
            let mut query = users(50);
            query.raw_where = Some(raw.into());
            assert!(connection.fetch_rows(&query).await.is_err(), "{raw}");
        }
        // Turning the session default off does not open a writable transaction.
        let mut query = users(50);
        query.raw_where =
            Some("set_config('default_transaction_read_only', 'off', false) IS NOT NULL".into());
        let _ = connection.fetch_rows(&query).await;
        query.raw_where = Some("nextval('tick') > 0".into());
        assert!(connection.fetch_rows(&query).await.is_err());
        assert_eq!(connection.count_rows(&users(1)).await.unwrap(), 5);
    }
}

#[tokio::test]
async fn a_bad_raw_where_is_a_query_error_with_a_code() {
    let Some(connection) = connect().await else {
        return;
    };
    let mut query = users(50);
    query.raw_where = Some("no_such_column = 1".into());
    match connection.fetch_rows(&query).await {
        Err(Error::Query { code, .. }) => assert_eq!(code.as_deref(), Some("42703")),
        other => panic!("{other:?}"),
    }
    // The session is still usable after a failed statement.
    assert!(connection.fetch_rows(&users(1)).await.is_ok());
}

#[tokio::test]
async fn quoted_names_and_views_browse() {
    let Some(connection) = connect().await else {
        return;
    };
    let mut query = RowQuery::new(ObjectRef::new("public", "weird \"name\""), 5);
    query.sort = vec![Sort {
        column: "select".into(),
        dir: SortDir::Asc,
    }];
    let page = connection.fetch_rows(&query).await.unwrap();
    assert_eq!(page.columns[0].name, "col with space");
    let view = connection
        .fetch_rows(&RowQuery::new(ObjectRef::new("public", "user_counts"), 5))
        .await
        .unwrap();
    assert_eq!(view.rows.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_query_can_be_cancelled() {
    let Some(connection) = connect().await else {
        return;
    };
    let cancel = connection.cancel_handle();
    let connection = std::sync::Arc::new(connection);
    let running = {
        let connection = std::sync::Arc::clone(&connection);
        tokio::spawn(async move {
            let mut query = users(5);
            query.raw_where = Some("pg_sleep(30) IS NOT NULL".into());
            connection.count_rows(&query).await
        })
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !running.is_finished() {
        assert!(
            std::time::Instant::now() < deadline,
            "cancel must stop the query"
        );
        cancel.cancel().await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(running.await.unwrap(), Err(Error::Cancelled));
    assert!(connection.fetch_rows(&users(1)).await.is_ok());
}

/// A local port in front of the test server that holds back what every
/// connection but the first sends by `delay`, each piece as it comes, as
/// a slow network would. The first is the session; a cancel opens one of
/// its own, so the server acts on it only that long after it was sent.
async fn holding_back_cancels(delay: Duration) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (spec, _) = spec().unwrap();
    let server = (spec.host.clone(), spec.port);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut first = true;
        while let Ok((mut client, _)) = listener.accept().await {
            let mut upstream = tokio::net::TcpStream::connect(server.clone())
                .await
                .unwrap();
            if std::mem::take(&mut first) {
                tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                });
                continue;
            }
            let (mut from_client, mut to_client) = client.into_split();
            let (mut from_server, mut to_server) = upstream.into_split();
            // Each piece, or the end (empty), with the time it may go on.
            let (pieces, mut held) = tokio::sync::mpsc::unbounded_channel();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                loop {
                    let read = from_client.read(&mut buf).await.unwrap_or(0);
                    let due = tokio::time::Instant::now() + delay;
                    let _ = pieces.send((due, buf[..read].to_vec()));
                    if read == 0 {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                while let Some((due, piece)) = held.recv().await {
                    tokio::time::sleep_until(due).await;
                    if piece.is_empty() || to_server.write_all(&piece).await.is_err() {
                        let _ = to_server.shutdown().await;
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut from_server, &mut to_client).await;
                let _ = to_client.shutdown().await;
            });
        }
    });
    port
}

/// A cancel is over only once the server has acted on it: one that came
/// later would stop whatever the session runs next. The session waits for
/// its cancels before its next command for just that reason.
async fn a_cancel_lands_before_it_returns(tls: TlsMode) {
    let Some((mut spec, secrets)) = spec() else {
        eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
        return;
    };
    load_fixture().await;
    let hold = Duration::from_millis(500);
    spec.port = holding_back_cancels(hold).await;
    spec.host = "127.0.0.1".into();
    spec.tls = tls;
    let connection =
        Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
            .await
            .unwrap();
    // Nothing runs: the cancel is for a command that has ended already,
    // and the server finds the session idle when it gets it.
    let sent = std::time::Instant::now();
    connection.cancel_handle().cancel().await.unwrap();
    assert!(sent.elapsed() >= hold, "{:?}", sent.elapsed());
    // The next command runs for longer than the cancel is held back.
    let mut query = users(5);
    query.raw_where = Some("(SELECT pg_sleep(1)) IS NOT NULL".into());
    assert_eq!(connection.count_rows(&query).await, Ok(5));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_lands_before_it_returns_in_plain_text() {
    a_cancel_lands_before_it_returns(TlsMode::Disable).await;
}

/// Under TLS the driver ends the cancel's connection with a close_notify
/// the server does not read before it closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_lands_before_it_returns_over_tls() {
    a_cancel_lands_before_it_returns(TlsMode::Require).await;
}

use tabletist_db::{
    ColumnOrigin, Dialect, ResultTable, ScriptEnd, ScriptMode, ScriptOutcome, StatementOutcome,
    StopFlag, TableOrigin,
};

/// A writable session for arranging and probing, outside the adapter.
async fn admin() -> tokio_postgres::Client {
    let mut config: tokio_postgres::Config = url().unwrap().parse().unwrap();
    config.ssl_mode(tokio_postgres::config::SslMode::Disable);
    let (client, connection) = config.connect(tokio_postgres::NoTls).await.unwrap();
    tokio::spawn(connection);
    client
}

/// The first column of each row of `object` the filter keeps, in key
/// order, after checking the count agrees.
async fn kept(
    connection: &Connection,
    object: &str,
    column: &str,
    op: FilterOp,
    value: &str,
) -> Vec<i64> {
    let mut query = RowQuery::new(ObjectRef::new("public", object), 50);
    query.filters = vec![Filter {
        column: column.into(),
        op,
        value: value.into(),
    }];
    let page = connection.fetch_rows(&query).await.unwrap();
    assert_eq!(
        connection.count_rows(&query).await.unwrap(),
        page.rows.len() as u64,
        "{column} {op:?} {value}"
    );
    ids(&page)
}

/// A `bytea` key of sixteen bytes shows as a UUID, and other binary as `0x`
/// hex: neither text is `bytea` input, so the filter has to write the bytes.
/// A `uuid` column takes the text as it is.
#[tokio::test]
async fn a_uuid_or_hex_filter_matches_a_bytea_key_and_its_foreign_key() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            r"DROP TABLE IF EXISTS uuid_memberships, uuid_accounts;
              CREATE TABLE uuid_accounts (n int NOT NULL, id bytea PRIMARY KEY, ref uuid, slug text);
              INSERT INTO uuid_accounts VALUES
                  (1, '\x0199a3f27c1e7abc8def0123456789ab',
                   '0199a3f2-7c1e-7abc-8def-0123456789ab', '0199a3f2-7c1e-7abc-8def-0123456789ab'),
                  (2, '\x0199a3f27c1e7abc8def0123456789ac',
                   '0199a3f2-7c1e-7abc-8def-0123456789ac', '0199a3f27c1e7abc8def0123456789ac'),
                  (3, convert_to('0199a3f2-7c1e-7abc-8def-0123456789ad', 'UTF8'), NULL, '0xcafe');
              CREATE TABLE uuid_memberships (
                  id int PRIMARY KEY, account_id bytea NOT NULL REFERENCES uuid_accounts (id)
              );
              INSERT INTO uuid_memberships VALUES
                  (1, '\x0199a3f27c1e7abc8def0123456789ab'),
                  (2, '\x0199a3f27c1e7abc8def0123456789ac'),
                  (3, '\x0199a3f27c1e7abc8def0123456789ab');",
        )
        .await
        .unwrap();
    let ab = "0199a3f2-7c1e-7abc-8def-0123456789ab";
    for (column, op, value, expected) in [
        ("id", FilterOp::Eq, ab, vec![1]),
        (
            "id",
            FilterOp::Eq,
            " 0199A3F2-7C1E-7ABC-8DEF-0123456789AB ",
            vec![1],
        ),
        (
            "id",
            FilterOp::Eq,
            "0199a3f27c1e7abc8def0123456789ac",
            vec![2],
        ),
        (
            "id",
            FilterOp::Eq,
            "0x0199a3f27c1e7abc8def0123456789ab",
            vec![1],
        ),
        ("id", FilterOp::Ne, ab, vec![2, 3]),
        (
            "id",
            FilterOp::In,
            "0199a3f2-7c1e-7abc-8def-0123456789ab, 0x0199a3f27c1e7abc8def0123456789ac, nothing",
            vec![1, 2],
        ),
        // A UUID kept as text in a bytea column still matches as text.
        (
            "id",
            FilterOp::Eq,
            "0199a3f2-7c1e-7abc-8def-0123456789ad",
            vec![3],
        ),
        // uuid and text columns take the text as it is.
        ("ref", FilterOp::Eq, ab, vec![1]),
        (
            "ref",
            FilterOp::Eq,
            "0199a3f27c1e7abc8def0123456789ac",
            vec![2],
        ),
        (
            "ref",
            FilterOp::In,
            "0199a3f2-7c1e-7abc-8def-0123456789ab, 0199a3f27c1e7abc8def0123456789ac",
            vec![1, 2],
        ),
        ("slug", FilterOp::Eq, ab, vec![1]),
        ("slug", FilterOp::Eq, "0xcafe", vec![3]),
    ] {
        assert_eq!(
            kept(&connection, "uuid_accounts", column, op, value).await,
            expected,
            "{column} {op:?} {value}"
        );
    }

    // Following the foreign key: the value is what the app shows for it.
    let memberships = ObjectRef::new("public", "uuid_memberships");
    let structure = connection.describe(&memberships).await.unwrap();
    let foreign = &structure.foreign_keys[0];
    assert_eq!(foreign.columns, ["account_id"]);
    assert_eq!(foreign.ref_table, "uuid_accounts");
    let page = connection
        .fetch_rows(&RowQuery::new(memberships, 50))
        .await
        .unwrap();
    assert_eq!(page.columns[1].kind, ValueKind::Binary);
    let Value::Bytes(key) = &page.rows[1][1] else {
        panic!("account_id is {:?}", page.rows[1][1]);
    };
    let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
    let uuid = format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    assert_eq!(
        kept(
            &connection,
            "uuid_accounts",
            &foreign.ref_columns[0],
            FilterOp::Eq,
            &uuid
        )
        .await,
        vec![2]
    );
    assert_eq!(
        kept(
            &connection,
            "uuid_memberships",
            "account_id",
            FilterOp::Eq,
            ab
        )
        .await,
        vec![1, 3]
    );
    admin
        .batch_execute("DROP TABLE uuid_memberships, uuid_accounts")
        .await
        .unwrap();
}

fn script(text: &str) -> Vec<tabletist_db::sql::Statement> {
    tabletist_db::sql::statements(Dialect::Postgres, text)
}

/// Awaits `future`, failing the test instead of hanging it.
async fn within<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), future)
        .await
        .expect("the run hung")
}

/// Runs `text` with a fresh stop flag.
async fn run(
    connection: &Connection,
    text: &str,
    limit: u32,
) -> tabletist_db::Result<ScriptOutcome> {
    within(connection.run_script(&script(text), limit, ScriptMode::ReadOnly, &StopFlag::new()))
        .await
}

#[tokio::test]
async fn a_writable_session_keeps_the_servers_default_and_a_script_still_runs_read_only() {
    for (access, default) in [(Access::ReadOnly, "on"), (Access::Writable, "off")] {
        let Some(connection) = connect_as(access).await else {
            return;
        };
        let outcome = run(
            &connection,
            "SHOW default_transaction_read_only; SHOW transaction_read_only",
            10,
        )
        .await
        .unwrap();
        let shown = |index: usize| match &outcome.results[index].outcome {
            StatementOutcome::Rows { rows, .. } => rows[0][0].clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(0), Value::Text(default.into()), "{access:?}");
        // The script's own transaction is read-only whatever the session.
        assert_eq!(shown(1), Value::Text("on".into()), "{access:?}");
    }
}

#[tokio::test]
async fn a_typed_explain_reads_as_a_plan_in_text_and_in_json() {
    let Some(connection) = connect().await else {
        return;
    };
    let query = "SELECT bucket, count(*) FROM big GROUP BY bucket ORDER BY 2 DESC";
    for (options, analyzed) in [
        ("", false),
        ("(ANALYZE, BUFFERS) ", true),
        ("(ANALYZE, BUFFERS, FORMAT JSON) ", true),
        ("(ANALYZE, COSTS OFF, TIMING OFF) ", true),
    ] {
        let text = format!("EXPLAIN {options}{query}");
        let plan = explained(&connection, &text).await;
        assert_eq!(plan.analyzed(), analyzed, "{text}");
        assert_eq!(plan.nodes[0].parent, None, "{text}");
        assert!(plan.nodes.len() >= 2, "{text}: {:?}", plan.nodes);
        if analyzed {
            assert!(plan.execution_ms.is_some(), "{text}");
        }
        if options.contains("BUFFERS") {
            assert!(
                plan.nodes.iter().any(|node| node.buffers.is_some()),
                "{text}"
            );
        }
    }
}

/// Runs `text` (setup statements, then an EXPLAIN last) and reads the last
/// statement's rows as a plan.
async fn explained(connection: &Connection, text: &str) -> Plan {
    let outcome = run(connection, text, 1000).await.unwrap();
    let last = outcome.results.last().unwrap();
    let StatementOutcome::Rows {
        columns,
        rows,
        truncated,
        ..
    } = &last.outcome
    else {
        panic!("{text}: {:?}", last.outcome);
    };
    match read_result(
        Some(tabletist_db::plan::Engine::Postgres),
        columns,
        rows,
        *truncated,
    ) {
        ResultPlan::Plan { plan, .. } => plan,
        _ => panic!("{text}: no plan in {rows:?}"),
    }
}

/// Every node's operation, target and depth, in order.
fn shape(plan: &Plan) -> Vec<(&str, &str, usize)> {
    plan.nodes
        .iter()
        .map(|node| (&*node.operation, &*node.target, node.depth))
        .collect()
}

#[tokio::test]
async fn text_and_json_plans_read_alike() {
    let Some(connection) = connect().await else {
        return;
    };
    // A fixed planner, so the two runs of a query choose the same plan:
    // no workers, and for the bitmap scan no other way in. Each run is its
    // own transaction, so a SET LOCAL ends with it.
    let fixed = "SET LOCAL max_parallel_workers_per_gather = 0; ";
    let bitmap = "SET LOCAL enable_seqscan = off; SET LOCAL enable_indexscan = off; ";
    let shapes: [(&str, &str, &str, &str, &[&str]); 11] = [
        (
            "bitmap",
            "SELECT * FROM big WHERE id < 50",
            bitmap,
            "",
            &["Bitmap Index Scan"],
        ),
        (
            "join",
            "SELECT u.name, o.total FROM users u JOIN orders o ON o.user_id = u.id",
            "",
            "",
            &["Join", "Nested Loop"],
        ),
        (
            "left join",
            "SELECT u.name, o.total FROM users u LEFT JOIN orders o ON o.user_id = u.id",
            "",
            "",
            // Or the planner hashes the users and joins the other way.
            &["Left Join", "Right Join"],
        ),
        (
            "exists",
            "SELECT * FROM users u WHERE EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id)",
            "",
            "",
            // Or the planner makes the orders unique and joins them plainly.
            &["Semi Join", "Aggregate", "Unique"],
        ),
        (
            "values",
            "SELECT * FROM (VALUES (1, 'a'), (2, 'b')) AS v (n, s)",
            "",
            "",
            &["Values Scan"],
        ),
        (
            "union all",
            "SELECT id FROM users UNION ALL SELECT id FROM orders",
            "",
            "",
            &["Append"],
        ),
        (
            "cte",
            "WITH c AS MATERIALIZED (SELECT bucket, count(*) AS n FROM big GROUP BY bucket) \
             SELECT * FROM c WHERE n > 0",
            "",
            "",
            &["CTE Scan"],
        ),
        (
            "aggregate",
            "SELECT bucket, count(*) FROM big GROUP BY bucket",
            "",
            "",
            &["HashAggregate", "GroupAggregate"],
        ),
        (
            "except",
            "SELECT id FROM users EXCEPT SELECT user_id FROM orders",
            "",
            "",
            &["SetOp Except"],
        ),
        (
            "keyword aliases",
            "SELECT \"user\".name FROM users AS \"user\" \
             JOIN orders AS \"order\" ON \"order\".user_id = \"user\".id",
            "",
            "",
            &["Join", "Nested Loop"],
        ),
        (
            "verbose join",
            "SELECT i.amount, u.name FROM billing.invoices i JOIN users u ON u.id = i.user_id",
            "",
            ", VERBOSE",
            &["Join", "Nested Loop"],
        ),
    ];
    for (name, query, setup, verbose, wanted) in shapes {
        let text = format!("{fixed}{setup}EXPLAIN (ANALYZE, BUFFERS{verbose}) {query}");
        let json =
            format!("{fixed}{setup}EXPLAIN (ANALYZE, BUFFERS{verbose}, FORMAT JSON) {query}");
        let (from_text, from_json) = (
            explained(&connection, &text).await,
            explained(&connection, &json).await,
        );
        assert_eq!(shape(&from_text), shape(&from_json), "{name}");
        // The query got the plan it is named for.
        assert!(
            from_text.nodes.iter().any(|node| wanted
                .iter()
                .any(|operation| node.operation.contains(operation))),
            "{name}: {:?}",
            shape(&from_text)
        );
        if verbose.is_empty() {
            continue;
        }
        // VERBOSE writes the schema in front of every relation.
        assert!(
            from_text
                .nodes
                .iter()
                .any(|node| node.target.contains("public.users")),
            "{name}: {:?}",
            shape(&from_text)
        );
        assert!(
            from_json
                .nodes
                .iter()
                .any(|node| node.target.contains("billing.invoices")),
            "{name}: {:?}",
            shape(&from_json)
        );
    }
}

#[tokio::test]
async fn a_script_has_typed_columns_and_truncates_at_the_limit() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(&connection, "SELECT id, active FROM users ORDER BY id", 2)
        .await
        .unwrap();
    let StatementOutcome::Rows {
        columns,
        rows,
        truncated,
        ..
    } = &outcome.results[0].outcome
    else {
        panic!("rows");
    };
    assert_eq!(columns[1].kind, ValueKind::Bool);
    assert_eq!(rows.len(), 2);
    assert!(*truncated);
}

#[tokio::test]
async fn truncates_at_the_limit() {
    let Some(connection) = connect().await else {
        return;
    };
    let started = std::time::Instant::now();
    // In the select list, generate_series streams (in FROM it would
    // materialise every row first).
    let outcome = run(&connection, "SELECT generate_series(1, 50000000) AS g", 10)
        .await
        .unwrap();
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Rows {
            truncated: true,
            ..
        }
    ));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn unions_in_parentheses_and_trailing_comments_use_the_cursor() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(
        &connection,
        "(SELECT 1 AS n) UNION ALL (SELECT 2) -- note",
        1,
    )
    .await
    .unwrap();
    assert!(matches!(
        &outcome.results[0].outcome,
        StatementOutcome::Rows { rows, truncated: true, .. } if rows.len() == 1
    ));
}

#[tokio::test]
async fn show_and_statements_without_rows() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(
        &connection,
        "SHOW search_path; SET LOCAL work_mem = '8MB'",
        10,
    )
    .await
    .unwrap();
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Rows { .. }
    ));
    // SET has no row count; the driver's 0 for its command tag is not one.
    assert_eq!(
        outcome.results[1].outcome,
        StatementOutcome::Done {
            affected: None,
            warnings: 0,
        }
    );
}

#[tokio::test]
async fn a_statement_error_keeps_the_session() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(
        &connection,
        "SELECT 1;\nSELECT a,\n  bogus FROM users; SELECT 3",
        10,
    )
    .await
    .unwrap();
    assert_eq!(outcome.results.len(), 2);
    let StatementOutcome::Error { error, position } = &outcome.results[1].outcome else {
        panic!("error");
    };
    assert!(matches!(error, Error::Query { code: Some(code), .. } if code == "42703"));
    // Points at "a" (1-based, into the statement's own text).
    assert_eq!(*position, Some(8));
    // Not closed: the next run works.
    run(&connection, "SELECT 1", 1).await.unwrap();
}

#[tokio::test]
async fn a_declare_error_points_into_the_users_text() {
    let Some(connection) = connect().await else {
        return;
    };
    // Prepares (it is a valid WITH) but DECLARE refuses a data-modifying WITH.
    let outcome = run(
        &connection,
        "WITH gone AS (DELETE FROM users RETURNING id) SELECT * FROM gone",
        10,
    )
    .await
    .unwrap();
    // The server names no position for this one.
    assert!(matches!(
        &outcome.results[0].outcome,
        StatementOutcome::Error {
            error: Error::Query { code: Some(code), .. },
            position: None,
        } if code == "0A000"
    ));
    // A parameter prepares, but DECLARE has no value for it. The server's
    // position counts the cursor prefix; the outcome's does not.
    let outcome = run(&connection, "SELECT\n  $1::int AS n", 10)
        .await
        .unwrap();
    let StatementOutcome::Error { error, position } = &outcome.results[0].outcome else {
        panic!("error");
    };
    assert!(matches!(error, Error::Query { code: Some(code), .. } if code == "42P02"));
    assert_eq!(*position, Some(10));
}

/// The count of rows in the bypass tests' `probe` table.
async fn probe_rows(admin: &tokio_postgres::Client) -> i64 {
    admin
        .query_one("SELECT count(*) FROM probe", &[])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn bypasses_cannot_write() {
    for access in [Access::ReadOnly, Access::Writable] {
        let Some(connection) = connect_as(access).await else {
            return;
        };
        let admin = admin().await;
        admin
            .batch_execute("CREATE TABLE IF NOT EXISTS probe (n int); TRUNCATE probe;")
            .await
            .unwrap();
        // The refusal stops these before anything runs. What the driver does
        // with them past the refusal is tested next to it (`pg/script.rs`).
        for attempt in [
            "SET TRANSACTION READ WRITE; INSERT INTO probe VALUES (1)",
            "ROLLBACK; SET default_transaction_read_only = off; INSERT INTO probe VALUES (1)",
            "SET \"default_transaction_read_only\" = off; INSERT INTO probe VALUES (1)",
            "SELECT set_config('default_transaction_read_only', 'off', false); INSERT INTO probe VALUES (1)",
            "COPY probe FROM STDIN",
            "PREPARE s AS INSERT INTO probe VALUES (1); EXECUTE s",
        ] {
            let ran = run(&connection, attempt, 10).await;
            assert!(
                matches!(ran, Err(Error::Refused { .. })),
                "{attempt}: {ran:?}"
            );
            assert_eq!(probe_rows(&admin).await, 0, "{attempt}");
        }
        // These reach the server, which refuses the write.
        for attempt in [
            "INSERT INTO probe VALUES (1)",
            "DO $$ BEGIN INSERT INTO probe VALUES (1); END $$",
        ] {
            let outcome = run(&connection, attempt, 10).await.unwrap();
            assert_eq!(outcome.results.len(), 1, "{attempt}");
            assert!(
                matches!(
                    &outcome.results[0].outcome,
                    StatementOutcome::Error { error: Error::Query { code: Some(code), .. }, .. }
                        if code == "25006"
                ),
                "{attempt}: {outcome:?}"
            );
            assert_eq!(probe_rows(&admin).await, 0, "{attempt}");
        }
        // And browsing still reads, read-only.
        assert!(connection.fetch_rows(&users(1)).await.is_ok());
    }
}

/// Waits until a statement holding `marker` runs on the server.
async fn runs_on_the_server(admin: &tokio_postgres::Client, marker: &str) {
    within(async {
        loop {
            let running: i64 = admin
                .query_one(
                    "SELECT count(*) FROM pg_stat_activity \
                     WHERE state = 'active' AND pid <> pg_backend_pid() \
                       AND position($1 in query) > 0",
                    &[&marker],
                )
                .await
                .unwrap()
                .get(0);
            if running > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
}

/// Stops and cancels a script once its statement holding `marker` runs.
async fn cancelled_while_running(
    text: &'static str,
    limit: u32,
    marker: &str,
) -> Option<ScriptOutcome> {
    let connection = std::sync::Arc::new(connect().await?);
    let admin = admin().await;
    let cancel = connection.cancel_handle();
    let stop = StopFlag::new();
    let running = {
        let connection = std::sync::Arc::clone(&connection);
        let stop = stop.clone();
        tokio::spawn(async move {
            connection
                .run_script(&script(text), limit, ScriptMode::ReadOnly, &stop)
                .await
        })
    };
    runs_on_the_server(&admin, marker).await;
    stop.stop();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    // As the backend does: repeat the cancel until the cleanup begins.
    while !stop.is_finishing() && !running.is_finished() {
        assert!(
            std::time::Instant::now() < deadline,
            "cancel must stop the script"
        );
        cancel.cancel().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let outcome = within(running).await.unwrap().unwrap();
    assert!(outcome.stopped);
    assert!(stop.is_finishing());
    // The session survives.
    let next = run(&connection, "SELECT 1", 1).await.unwrap();
    assert!(matches!(
        next.results[0].outcome,
        StatementOutcome::Rows { .. }
    ));
    Some(outcome)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_stops_a_statement_that_streams_its_rows() {
    let Some(outcome) = cancelled_while_running(
        "SELECT 1; EXPLAIN ANALYZE SELECT /* tabletist streams */ pg_sleep(30)",
        10,
        "/* tabletist streams */",
    )
    .await
    else {
        return;
    };
    assert_eq!(outcome.results.len(), 2);
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Rows { .. }
    ));
    assert_eq!(outcome.results[1].outcome, StatementOutcome::Cancelled);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_stops_a_statement_without_rows() {
    let Some(outcome) = cancelled_while_running(
        "SELECT 1; DO $$ BEGIN /* tabletist blocks */ PERFORM pg_sleep(30); END $$",
        10,
        "/* tabletist blocks */",
    )
    .await
    else {
        return;
    };
    assert_eq!(outcome.results.len(), 2);
    assert_eq!(outcome.results[1].outcome, StatementOutcome::Cancelled);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_between_statements_lets_the_running_one_finish() {
    let Some(connection) = connect().await else {
        return;
    };
    let connection = std::sync::Arc::new(connection);
    let admin = admin().await;
    let stop = StopFlag::new();
    let running = {
        let connection = std::sync::Arc::clone(&connection);
        let stop = stop.clone();
        tokio::spawn(async move {
            let text = "DO $$ BEGIN /* tabletist between */ PERFORM pg_sleep(1); END $$; SELECT 2";
            connection
                .run_script(&script(text), 10, ScriptMode::ReadOnly, &stop)
                .await
        })
    };
    // A stop without a cancel: the first statement runs to its end, the
    // second never starts.
    runs_on_the_server(&admin, "/* tabletist between */").await;
    stop.stop();
    let outcome = within(running).await.unwrap().unwrap();
    assert_eq!(outcome.results.len(), 2);
    assert_eq!(
        outcome.results[0].outcome,
        StatementOutcome::Done {
            affected: None,
            warnings: 0,
        }
    );
    assert_eq!(outcome.results[1].outcome, StatementOutcome::Cancelled);
    assert!(outcome.stopped);
    assert!(stop.is_finishing());
    let next = run(&connection, "SELECT 1", 1).await.unwrap();
    assert!(!next.was_cancelled());
}

#[tokio::test]
async fn a_long_script_runs_every_statement() {
    let Some(connection) = connect().await else {
        return;
    };
    let text = (1..=300)
        .map(|n| format!("SELECT {n}"))
        .collect::<Vec<_>>()
        .join(";\n");
    let outcome = run(&connection, &text, 10).await.unwrap();
    assert_eq!(outcome.results.len(), 300);
    assert!(outcome.results.iter().all(|result| matches!(
        &result.outcome,
        StatementOutcome::Rows { rows, .. } if rows.len() == 1
    )));
    assert!(matches!(
        &outcome.results[299].outcome,
        StatementOutcome::Rows { rows, truncated: false, .. } if rows[0] == [Value::Int(300)]
    ));
}

#[tokio::test]
async fn a_nul_character_is_the_statements_error() {
    let Some(connection) = connect().await else {
        return;
    };
    // The driver cannot send a NUL. That is the statement's error: earlier
    // results stay, and the transaction is still rolled back.
    let outcome = run(&connection, "SELECT 1; SELECT '\0' AS n; SELECT 3", 10)
        .await
        .unwrap();
    assert_eq!(outcome.results.len(), 2);
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Rows { .. }
    ));
    assert_eq!(
        outcome.results[1].outcome,
        StatementOutcome::Error {
            error: Error::query("SQL text cannot contain a NUL character"),
            position: Some(9),
        }
    );
    let next = run(&connection, "SELECT 1", 1).await.unwrap();
    assert!(matches!(
        next.results[0].outcome,
        StatementOutcome::Rows { .. }
    ));
}

#[tokio::test]
async fn a_script_keeps_no_advisory_lock() {
    let Some(connection) = connect().await else {
        return;
    };
    // A session lock outlives the ROLLBACK; the run releases it.
    let outcome = run(&connection, "SELECT pg_advisory_lock(424242)", 10)
        .await
        .unwrap();
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Rows { .. }
    ));
    let other = admin().await;
    let taken: bool = other
        .query_one("SELECT pg_try_advisory_lock(424242)", &[])
        .await
        .unwrap()
        .get(0);
    assert!(taken, "the script's session still holds the lock");
    other
        .batch_execute("SELECT pg_advisory_unlock(424242)")
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_script_keeps_earlier_results_and_the_session() {
    // A row query sleeps in its FETCH, which is sent in one message with
    // its DECLARE. A limit no other test uses makes the FETCH this test's
    // own.
    let Some(outcome) = cancelled_while_running(
        "SELECT 1; SELECT pg_sleep(30)",
        7,
        "FETCH 8 FROM tabletist_sql",
    )
    .await
    else {
        return;
    };
    assert_eq!(outcome.results.len(), 2);
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Rows { .. }
    ));
    assert_eq!(outcome.results[1].outcome, StatementOutcome::Cancelled);
}

#[tokio::test]
async fn a_script_stopped_before_it_starts_runs_nothing() {
    let Some(connection) = connect().await else {
        return;
    };
    let stop = StopFlag::new();
    stop.stop();
    let outcome = within(connection.run_script(
        &script("SELECT 1; SELECT 2"),
        10,
        ScriptMode::ReadOnly,
        &stop,
    ))
    .await
    .unwrap();
    assert_eq!(outcome.results.len(), 1);
    assert_eq!(outcome.results[0].outcome, StatementOutcome::Cancelled);
    assert!(outcome.stopped && outcome.was_cancelled());
    assert!(stop.is_finishing());
    // The transaction was rolled back: the next run starts its own.
    let next = run(&connection, "SELECT 1", 1).await.unwrap();
    assert!(!next.was_cancelled());
}

#[tokio::test]
async fn rows_outside_a_cursor_are_cut_at_the_limit_too() {
    let Some(connection) = connect().await else {
        return;
    };
    // EXPLAIN cannot be a cursor; its plan here has several lines.
    let outcome = run(
        &connection,
        "EXPLAIN SELECT * FROM users a JOIN users b ON a.id = b.id; SELECT 1",
        1,
    )
    .await
    .unwrap();
    assert!(matches!(
        &outcome.results[0].outcome,
        StatementOutcome::Rows { rows, truncated: true, .. } if rows.len() == 1
    ));
    // The rest of the plan was read off the wire: the next statement runs.
    assert!(matches!(
        &outcome.results[1].outcome,
        StatementOutcome::Rows { rows, truncated: false, .. } if rows.len() == 1
    ));
}

#[tokio::test]
async fn one_piece_cannot_hold_two_statements() {
    let Some(connection) = connect().await else {
        return;
    };
    // The splitter would never hand over such a piece; the prepare refuses
    // it anyway, and the text does not run another way.
    let mut statements = script("SELECT 1");
    statements[0].text = "SELECT 1; SELECT 2".into();
    let outcome =
        within(connection.run_script(&statements, 10, ScriptMode::ReadOnly, &StopFlag::new()))
            .await
            .unwrap();
    assert_eq!(outcome.results.len(), 1);
    assert!(matches!(
        &outcome.results[0].outcome,
        StatementOutcome::Error { error: Error::Query { code: Some(code), .. }, .. } if code == "42601"
    ));
}

#[tokio::test]
async fn postgres_sends_its_moments_with_their_offsets_and_names_no_zone() {
    let Some(connection) = connect().await else {
        return;
    };
    assert_eq!(within(connection.session_zone()).await.unwrap(), None);
}

/// A role given another `search_path` on the server has another context,
/// though nothing of its connection changed.
#[tokio::test]
async fn the_schema_context_follows_the_role_s_search_path() {
    const ROLE: &str = "tabletist_schema_context";
    let Some(first) = connect().await else {
        return;
    };
    let context = within(first.schema_context()).await.unwrap().unwrap();
    let names: Vec<String> = serde_json::from_str(&context).unwrap();
    assert!(names.contains(&"public".to_owned()), "{names:?}");
    let mut config: tokio_postgres::Config = url().unwrap().parse().unwrap();
    config.ssl_mode(tokio_postgres::config::SslMode::Disable);
    let (admin, task) = config.connect(tokio_postgres::NoTls).await.unwrap();
    let task = tokio::spawn(task);
    admin
        .batch_execute(&format!(
            "DROP ROLE IF EXISTS {ROLE}; CREATE ROLE {ROLE} LOGIN PASSWORD 'context'"
        ))
        .await
        .unwrap();
    let (mut spec, mut secrets) = spec().unwrap();
    spec.user = ROLE.into();
    secrets.password = Some("context".into());
    let mut contexts = Vec::new();
    for path in ["public", "pg_catalog, public", "nowhere"] {
        admin
            .batch_execute(&format!("ALTER ROLE {ROLE} SET search_path = {path}"))
            .await
            .unwrap();
        let session =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
                .await
                .unwrap();
        contexts.push(within(session.schema_context()).await.unwrap().unwrap());
    }
    admin
        .batch_execute(&format!("DROP ROLE {ROLE}"))
        .await
        .unwrap();
    drop(admin);
    let _ = task.await;
    assert_eq!(
        contexts,
        [r#"["public"]"#, r#"["pg_catalog","public"]"#, "[]"]
    );
}

#[tokio::test]
async fn the_server_version_has_no_distribution_suffix() {
    let Some(connection) = connect().await else {
        return;
    };
    let version = within(connection.server_version()).await.unwrap();
    assert!(version.starts_with("PostgreSQL "), "{version}");
    assert!(!version.contains('('), "{version}");
}

/// Runs `text` as a script that writes, with a fresh stop flag.
async fn write(
    connection: &Connection,
    text: &str,
    limit: u32,
) -> tabletist_db::Result<ScriptOutcome> {
    within(connection.run_script(&script(text), limit, ScriptMode::Write, &StopFlag::new())).await
}

/// An empty table of this name with one column `n`, made from outside the
/// session under test. Each test has a table of its own: they run at once.
async fn scratch(admin: &tokio_postgres::Client, table: &str) {
    admin
        .batch_execute(&format!(
            "DROP TABLE IF EXISTS {table} CASCADE; CREATE TABLE {table} (n int)"
        ))
        .await
        .unwrap();
}

/// A count, asked from outside the session under test.
async fn counted(admin: &tokio_postgres::Client, sql: &str) -> i64 {
    admin.query_one(sql, &[]).await.unwrap().get(0)
}

/// What each statement of a run did, as its row count, or `None` for one
/// that has none or did not end well.
fn affected(outcome: &ScriptOutcome) -> Vec<Option<u64>> {
    outcome
        .results
        .iter()
        .map(|result| match result.outcome {
            StatementOutcome::Done { affected, .. } => affected,
            _ => None,
        })
        .collect()
}

/// The first cell of a query's only row, read in a read-only run.
async fn shown(connection: &Connection, sql: &str) -> Value {
    let outcome = run(connection, sql, 1).await.unwrap();
    match &outcome.results[0].outcome {
        StatementOutcome::Rows { rows, .. } => rows[0][0].clone(),
        other => panic!("{sql}: {other:?}"),
    }
}

/// Whether the session refuses a write in a read-only run, as it must
/// after every run that writes.
async fn is_fenced(connection: &Connection, table: &str) -> bool {
    let outcome = run(connection, &format!("DELETE FROM {table}"), 1)
        .await
        .unwrap();
    matches!(
        &outcome.results[0].outcome,
        StatementOutcome::Error {
            error: Error::Query { code: Some(code), .. },
            ..
        } if code == "25006"
    )
}

#[tokio::test]
async fn a_run_that_writes_is_refused_on_a_read_only_connection() {
    let Some(connection) = connect_as(Access::ReadOnly).await else {
        return;
    };
    for text in ["DELETE FROM users", "SELECT 1", "COMMIT"] {
        assert_eq!(
            write(&connection, text, 10).await,
            Err(Error::ReadOnly),
            "{text}"
        );
    }
}

#[tokio::test]
async fn a_run_that_writes_is_committed_and_counts_its_rows() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "script_counts").await;
    admin
        .batch_execute("DROP TABLE IF EXISTS script_counts_made")
        .await
        .unwrap();
    let outcome = write(
        &connection,
        "INSERT INTO script_counts SELECT generate_series(1, 5);
         UPDATE script_counts SET n = n + 10 WHERE n > 2;
         DELETE FROM script_counts WHERE n = 1;
         CREATE TABLE script_counts_made (id int)",
        10,
    )
    .await
    .unwrap();
    assert_eq!(outcome.end, ScriptEnd::Committed);
    assert!(!outcome.was_cancelled());
    assert_eq!(outcome.broken, None);
    assert_eq!(affected(&outcome), [Some(5), Some(3), Some(1), None]);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_counts").await,
        4
    );
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_counts_made").await,
        0
    );
    assert!(is_fenced(&connection, "script_counts").await);
    admin
        .batch_execute("DROP TABLE script_counts, script_counts_made")
        .await
        .unwrap();
}

#[tokio::test]
async fn a_statement_that_fails_rolls_the_whole_run_back() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "script_fails").await;
    let outcome = write(
        &connection,
        "INSERT INTO script_fails VALUES (1);
         CREATE TABLE script_fails_made (id int);
         INSERT INTO script_fails_missing VALUES (1);
         INSERT INTO script_fails VALUES (2)",
        10,
    )
    .await
    .unwrap();
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    // The statement after the error never ran.
    assert_eq!(outcome.results.len(), 3);
    assert!(matches!(
        outcome.results[2].outcome,
        StatementOutcome::Error { .. }
    ));
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_fails").await,
        0
    );
    let made = "SELECT count(*) FROM pg_class WHERE relname = 'script_fails_made'";
    assert_eq!(counted(&admin, made).await, 0);
    assert!(is_fenced(&connection, "script_fails").await);
    admin
        .batch_execute("DROP TABLE script_fails")
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_writes_and_is_cancelled_is_rolled_back() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let connection = std::sync::Arc::new(connection);
    let admin = admin().await;
    scratch(&admin, "script_cancelled").await;
    let cancel = connection.cancel_handle();
    let stop = StopFlag::new();
    let running = {
        let connection = std::sync::Arc::clone(&connection);
        let stop = stop.clone();
        tokio::spawn(async move {
            let text = "INSERT INTO script_cancelled VALUES (1); \
                        SELECT pg_sleep(30) /* tabletist script cancelled */";
            connection
                .run_script(&script(text), 10, ScriptMode::Write, &stop)
                .await
        })
    };
    runs_on_the_server(&admin, "/* tabletist script cancelled */").await;
    stop.stop();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    // As the backend does: repeat the cancel until the cleanup begins.
    while !stop.is_finishing() && !running.is_finished() {
        assert!(
            std::time::Instant::now() < deadline,
            "cancel must stop the script"
        );
        cancel.cancel().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let outcome = within(running).await.unwrap().unwrap();
    assert!(outcome.was_cancelled());
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    assert_eq!(affected(&outcome), [Some(1), None]);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_cancelled").await,
        0
    );
    // The session survives, and is fenced.
    assert!(is_fenced(&connection, "script_cancelled").await);
    admin
        .batch_execute("DROP TABLE script_cancelled")
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_between_the_statements_of_a_run_that_writes_rolls_it_back() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let connection = std::sync::Arc::new(connection);
    let admin = admin().await;
    scratch(&admin, "script_stopped").await;
    let stop = StopFlag::new();
    let running = {
        let connection = std::sync::Arc::clone(&connection);
        let stop = stop.clone();
        tokio::spawn(async move {
            let text = "INSERT INTO script_stopped VALUES (1); \
                        DO $$ BEGIN /* tabletist script stopped */ PERFORM pg_sleep(1); END $$; \
                        INSERT INTO script_stopped VALUES (2)";
            connection
                .run_script(&script(text), 10, ScriptMode::Write, &stop)
                .await
        })
    };
    // A stop without a cancel: the statement that runs ends by itself, the
    // one after it never starts, and nothing is committed.
    runs_on_the_server(&admin, "/* tabletist script stopped */").await;
    stop.stop();
    let outcome = within(running).await.unwrap().unwrap();
    assert_eq!(outcome.results.len(), 3);
    assert_eq!(outcome.results[2].outcome, StatementOutcome::Cancelled);
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_stopped").await,
        0
    );
    admin
        .batch_execute("DROP TABLE script_stopped")
        .await
        .unwrap();
}

#[tokio::test]
async fn every_row_is_written_whatever_the_limit_keeps() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "script_limit").await;
    admin
        .batch_execute("DROP SEQUENCE IF EXISTS script_limit_seq; CREATE SEQUENCE script_limit_seq")
        .await
        .unwrap();
    let cut = |outcome: &ScriptOutcome, index: usize| {
        matches!(
            &outcome.results[index].outcome,
            StatementOutcome::Rows { rows, truncated: true, .. } if rows.len() == 10
        )
    };
    let outcome = write(
        &connection,
        "INSERT INTO script_limit SELECT generate_series(1, 50) RETURNING n;
         SELECT nextval('script_limit_seq') FROM generate_series(1, 50)",
        10,
    )
    .await
    .unwrap();
    assert_eq!(outcome.end, ScriptEnd::Committed);
    assert!(cut(&outcome, 0), "{:?}", outcome.results[0].outcome);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_limit").await,
        50
    );
    // A row query runs to its end too: no cursor stops it at the limit.
    assert!(cut(&outcome, 1), "{:?}", outcome.results[1].outcome);
    assert_eq!(
        counted(&admin, "SELECT last_value FROM script_limit_seq").await,
        50
    );
    // A data-modifying WITH returns rows, and DECLARE would refuse it.
    let outcome = write(
        &connection,
        "WITH gone AS (DELETE FROM script_limit WHERE n <= 20 RETURNING n) \
         SELECT count(*) FROM gone",
        10,
    )
    .await
    .unwrap();
    assert_eq!(outcome.end, ScriptEnd::Committed);
    assert!(matches!(
        &outcome.results[0].outcome,
        StatementOutcome::Rows { rows, .. } if rows == &[vec![Value::Int(20)]]
    ));
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_limit").await,
        30
    );
    admin
        .batch_execute("DROP TABLE script_limit; DROP SEQUENCE script_limit_seq")
        .await
        .unwrap();
}

/// A deferred trigger runs inside the COMMIT, which makes the commit long
/// enough for a cancel to land on it. The server then fails the commit and
/// rolls the transaction back: the run was stopped, and nothing of it is
/// written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_that_lands_on_the_commit_rolls_the_run_back() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let connection = std::sync::Arc::new(connection);
    let admin = admin().await;
    scratch(&admin, "script_commit_cancelled").await;
    admin
        .batch_execute(
            "CREATE OR REPLACE FUNCTION script_commit_cancelled_waits() RETURNS trigger
                 LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(30); RETURN NULL; END $$;
             CREATE CONSTRAINT TRIGGER script_commit_cancelled_slow
                 AFTER INSERT ON script_commit_cancelled
                 DEFERRABLE INITIALLY DEFERRED
                 FOR EACH ROW EXECUTE FUNCTION script_commit_cancelled_waits()",
        )
        .await
        .unwrap();
    let cancel = connection.cancel_handle();
    let running = {
        let connection = std::sync::Arc::clone(&connection);
        tokio::spawn(async move {
            let text = "INSERT INTO script_commit_cancelled VALUES (1)";
            connection
                .run_script(&script(text), 10, ScriptMode::Write, &StopFlag::new())
                .await
        })
    };
    // No other test sleeps inside a COMMIT.
    within(async {
        loop {
            let committing = counted(
                &admin,
                "SELECT count(*) FROM pg_stat_activity \
                 WHERE state = 'active' AND query = 'COMMIT' AND wait_event = 'PgSleep'",
            )
            .await;
            if committing > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    // No stop: the run had chosen to commit. This is the cancel that was
    // already on its way.
    cancel.cancel().await.unwrap();
    let outcome = within(running).await.unwrap().unwrap();
    assert!(outcome.stopped);
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    assert_eq!(outcome.broken, None);
    assert_eq!(affected(&outcome), [Some(1)]);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_commit_cancelled").await,
        0
    );
    // The session survives, and is fenced.
    assert!(is_fenced(&connection, "script_commit_cancelled").await);
    admin
        .batch_execute(
            "DROP TABLE script_commit_cancelled; DROP FUNCTION script_commit_cancelled_waits()",
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_commit_that_fails_writes_nothing_and_the_next_run_can_begin() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP TABLE IF EXISTS script_slots, script_shelves;
             CREATE TABLE script_shelves (id int PRIMARY KEY);
             CREATE TABLE script_slots (
                 id int PRIMARY KEY,
                 shelf_id int REFERENCES script_shelves (id) DEFERRABLE INITIALLY DEFERRED
             )",
        )
        .await
        .unwrap();
    // The statement succeeds; the commit finds the shelf missing.
    let outcome = write(&connection, "INSERT INTO script_slots VALUES (1, 99)", 10)
        .await
        .unwrap();
    assert_eq!(affected(&outcome), [Some(1)]);
    assert!(
        matches!(
            &outcome.end,
            ScriptEnd::CommitFailed {
                error: Error::Query { code: Some(code), .. },
                committed: 0,
            } if code == "23503"
        ),
        "{:?}",
        outcome.end
    );
    assert_eq!(outcome.broken, None);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_slots").await,
        0
    );
    let outcome = write(
        &connection,
        "INSERT INTO script_shelves VALUES (99); INSERT INTO script_slots VALUES (1, 99)",
        10,
    )
    .await
    .unwrap();
    assert_eq!(outcome.end, ScriptEnd::Committed);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_slots").await,
        1
    );
    admin
        .batch_execute("DROP TABLE script_slots, script_shelves")
        .await
        .unwrap();
}

/// What a script can leave in a session, read back in read-only runs: the
/// search path, the role, the open cursors, the advisory locks and the
/// channels listened on.
async fn session_state(connection: &Connection) -> [Value; 5] {
    [
        shown(connection, "SHOW search_path").await,
        shown(connection, "SHOW role").await,
        shown(connection, "SELECT count(*) FROM pg_cursors").await,
        shown(
            connection,
            "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND pid = pg_backend_pid()",
        )
        .await,
        shown(connection, "SELECT count(*) FROM pg_listening_channels()").await,
    ]
}

#[tokio::test]
async fn a_run_that_writes_leaves_the_session_as_it_connected() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "script_session").await;
    let connected = session_state(&connection).await;
    let Value::Text(user) = shown(&connection, "SELECT current_user").await else {
        panic!("the user's name is text");
    };
    // What a committed transaction keeps, and a rolled back one does not.
    let leaves = format!(
        "SET search_path = pg_catalog;
         SET ROLE \"{user}\";
         DECLARE held CURSOR WITH HOLD FOR SELECT 1;
         SELECT pg_advisory_lock(4242);
         LISTEN tabletist_write_session;
         INSERT INTO public.script_session VALUES (1)"
    );
    let outcome = write(&connection, &leaves, 10).await.unwrap();
    assert_eq!(outcome.end, ScriptEnd::Committed);
    assert_eq!(outcome.broken, None);
    assert_eq!(session_state(&connection).await, connected, "committed");
    assert!(is_fenced(&connection, "script_session").await);
    // After a run that failed, and so was rolled back.
    let outcome = write(&connection, &format!("{leaves}; SELECT 1 / 0"), 10)
        .await
        .unwrap();
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    assert_eq!(session_state(&connection).await, connected, "rolled back");
    assert!(is_fenced(&connection, "script_session").await);
    // After a run that is always rolled back: every statement succeeds,
    // and still nothing is committed and the session is put back.
    let outcome = rolled_back(&connection, &leaves).await.unwrap();
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    assert_eq!(outcome.broken, None);
    assert_eq!(
        session_state(&connection).await,
        connected,
        "always rolled back"
    );
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM script_session").await,
        1
    );
    admin
        .batch_execute("DROP TABLE script_session")
        .await
        .unwrap();
}

/// Runs `text` as a write that is always rolled back, with a fresh stop
/// flag.
async fn rolled_back(connection: &Connection, text: &str) -> tabletist_db::Result<ScriptOutcome> {
    within(connection.run_script(
        &script(text),
        u32::MAX,
        ScriptMode::WriteRolledBack,
        &StopFlag::new(),
    ))
    .await
}

#[tokio::test]
async fn explain_analyze_of_a_write_is_refused_read_only_and_measured_rolled_back() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "explain_rolled_back").await;
    admin
        .batch_execute("INSERT INTO explain_rolled_back SELECT generate_series(1, 20)")
        .await
        .unwrap();
    let text = "EXPLAIN (ANALYZE, BUFFERS) UPDATE explain_rolled_back SET n = n + 100";
    // In the read-only transaction PostgreSQL refuses it as a write.
    let refused = run(&connection, text, u32::MAX).await.unwrap();
    assert!(
        matches!(
            &refused.results[0].outcome,
            StatementOutcome::Error { error: Error::Query { code: Some(code), .. }, .. }
                if code == "25006"
        ),
        "{refused:?}"
    );
    // Rolled back, it runs and its plan reads as measured.
    let measured = rolled_back(&connection, text).await.unwrap();
    assert_eq!(measured.end, ScriptEnd::RolledBack);
    assert_eq!(measured.broken, None);
    let StatementOutcome::Rows {
        columns,
        rows,
        truncated,
        ..
    } = &measured.results[0].outcome
    else {
        panic!("{measured:?}");
    };
    let ResultPlan::Plan { plan, .. } = read_result(
        Some(tabletist_db::plan::Engine::Postgres),
        columns,
        rows,
        *truncated,
    ) else {
        panic!("no plan in {rows:?}");
    };
    assert!(plan.analyzed());
    assert!(plan.execution_ms.is_some());
    // Nothing of it stayed.
    assert_eq!(
        counted(
            &admin,
            "SELECT count(*) FROM explain_rolled_back WHERE n > 100"
        )
        .await,
        0
    );
    // The session is put back: its next read-only run still refuses a write.
    assert!(is_fenced(&connection, "explain_rolled_back").await);
    admin
        .batch_execute("DROP TABLE explain_rolled_back")
        .await
        .unwrap();
}

#[tokio::test]
async fn plain_explain_of_a_write_runs_in_the_read_only_transaction() {
    let Some(connection) = connect().await else {
        return;
    };
    let plan = explained(&connection, "EXPLAIN UPDATE big SET bucket = 0").await;
    assert!(!plan.analyzed());
    assert!(!plan.nodes.is_empty());
}

#[tokio::test]
async fn a_rolled_back_write_run_is_refused_on_a_read_only_postgres_session() {
    let Some(connection) = connect().await else {
        return;
    };
    assert_eq!(
        rolled_back(&connection, "EXPLAIN (ANALYZE) UPDATE big SET bucket = 0").await,
        Err(Error::ReadOnly)
    );
}

#[tokio::test]
async fn a_rolled_back_run_that_fails_ends_rolled_back_with_its_error() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let outcome = rolled_back(
        &connection,
        "EXPLAIN (ANALYZE) UPDATE no_such_table SET n = 1",
    )
    .await
    .unwrap();
    assert_eq!(outcome.end, ScriptEnd::RolledBack);
    assert!(matches!(
        outcome.results[0].outcome,
        StatementOutcome::Error { .. }
    ));
}

use std::future::Future;
use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;
use tabletist_db::{
    CellChange, ChangeSet, Conflict, InsertValue, NewValue, RowChange, RowInsert, WriteOutcome,
};

/// Runs `test` on tables of its own. The fixture is loaded once and shared
/// by every test of this suite, so a test that writes never touches it, nor
/// its types (the fixture drops those without CASCADE when it loads, and a
/// table left using one would fail every test from then on). `create` makes
/// what the test writes to, under names no other test uses, and `drop`
/// removes it however the test ends, a failed assertion included, and
/// before anything else, for what a run that was killed left behind.
async fn on_its_own_tables<T>(drop: &str, create: &str, test: impl Future<Output = T>) -> T {
    let admin = admin().await;
    admin.batch_execute(drop).await.unwrap();
    let outcome = AssertUnwindSafe(async {
        admin.batch_execute(create).await.unwrap();
        test.await
    })
    .catch_unwind()
    .await;
    // A save that left its transaction open would hold the table, and the
    // drop would wait for it for good: it gives up, and the test fails.
    let dropped = admin
        .batch_execute(&format!("SET lock_timeout = '10s'; {drop}"))
        .await;
    let value = outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    dropped.unwrap();
    value
}

/// A table of three people named `table`, for a test to write to.
fn people(table: &str) -> String {
    format!(
        "CREATE TABLE {table} (
             id integer PRIMARY KEY,
             email text NOT NULL UNIQUE,
             name text,
             score double precision
         );
         INSERT INTO {table} VALUES
             (1, 'a@x', 'Ada', 0.1), (2, 'b@x', 'Bea', NULL), (3, 'c@x', 'Cy', 3)"
    )
}

fn drop_table(table: &str) -> String {
    format!("DROP TABLE IF EXISTS {table}")
}

/// The rows of `table` as a page gives them, in key order, and the names
/// of their columns.
async fn page_of(connection: &Connection, table: &str) -> (Vec<String>, Vec<Vec<Value>>) {
    let query = RowQuery::new(ObjectRef::new("public", table), 50);
    let page = connection.fetch_rows(&query).await.unwrap();
    (
        page.columns.into_iter().map(|column| column.name).collect(),
        page.rows,
    )
}

/// The row of `table` with this id, as a page gives it, and the names of
/// its columns.
async fn row_of(connection: &Connection, table: &str, id: i64) -> (Vec<String>, Vec<Value>) {
    let (columns, rows) = page_of(connection, table).await;
    let row = rows
        .into_iter()
        .find(|row| row[0] == Value::Int(id))
        .unwrap_or_else(|| panic!("{table} has no row {id}"));
    (columns, row)
}

/// One cell's change: `column`, of the type `describe` names, becomes
/// `new`, from what `row` holds.
fn cell(
    columns: &[String],
    row: &[Value],
    column: &str,
    type_name: &str,
    new: NewValue,
) -> CellChange {
    let index = columns.iter().position(|name| name == column).unwrap();
    CellChange {
        column: column.into(),
        type_name: type_name.into(),
        loaded: row[index].clone(),
        new,
    }
}

/// The changes to the row of this id.
fn by_id(id: i64, set: Vec<CellChange>) -> RowChange {
    RowChange {
        key: vec![("id".into(), Value::Int(id))],
        set,
    }
}

fn changes_to(table: &str, rows: Vec<RowChange>) -> ChangeSet {
    ChangeSet {
        object: ObjectRef::new("public", table),
        inserts: Vec::new(),
        rows,
        deletes: Vec::new(),
    }
}

/// A save of one row of `table`: each (column, type, new value), with what
/// the page holds now as the loaded value.
async fn save(
    connection: &Connection,
    table: &str,
    id: i64,
    cells: &[(&str, &str, NewValue)],
) -> tabletist_db::Result<WriteOutcome> {
    let (columns, row) = row_of(connection, table, id).await;
    let set = cells
        .iter()
        .map(|(column, type_name, new)| cell(&columns, &row, column, type_name, new.clone()))
        .collect();
    within(connection.write(&changes_to(table, vec![by_id(id, set)]), &StopFlag::new())).await
}

fn to(text: &str) -> NewValue {
    NewValue::Text(text.into())
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

/// The server process of `connection`'s session.
async fn backend_pid(connection: &Connection) -> i32 {
    let outcome = run(connection, "SELECT pg_backend_pid()", 1).await.unwrap();
    match &outcome.results[0].outcome {
        StatementOutcome::Rows { rows, .. } => match rows[0][0] {
            Value::Int(pid) => i32::try_from(pid).unwrap(),
            ref other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// What the server says the session of `pid` is doing: `idle` when no
/// transaction is open on it.
async fn state_of(admin: &tokio_postgres::Client, pid: i32) -> String {
    admin
        .query_one("SELECT state FROM pg_stat_activity WHERE pid = $1", &[&pid])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn a_save_writes_every_kind_of_value_and_reads_the_row_back() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_types; DROP TYPE IF EXISTS write_mood",
        "CREATE TYPE write_mood AS ENUM ('happy', 'sad');
         CREATE TABLE write_types (
             id integer PRIMARY KEY,
             email text NOT NULL UNIQUE,
             name text,
             created_at timestamptz NOT NULL DEFAULT '2026-01-01 00:00:00+00',
             active boolean NOT NULL DEFAULT true,
             meta jsonb,
             score double precision,
             balance numeric(14, 2),
             tags text[],
             mood write_mood,
             uid uuid
         );
         INSERT INTO write_types VALUES
             (1, 'a@x', 'Ada', '2026-01-01 00:00:00+00', true, '{\"a\": 1}', 0.1, 12.50,
              '{x,y}', 'happy', '0199a3f2-7c1e-7abc-8def-0123456789ab'),
             (2, 'b@x', 'Bea', '2026-01-02 00:00:00+00', false, NULL, NULL, NULL, NULL, NULL,
              NULL)",
        async move {
            let (columns, untouched) = row_of(&connection, "write_types", 2).await;
            let outcome = save(
                &connection,
                "write_types",
                1,
                &[
                    ("email", "text", to("new@example.com")),
                    ("name", "text", NewValue::Null),
                    (
                        "created_at",
                        "timestamp with time zone",
                        to("2027-02-03 04:05:06+00"),
                    ),
                    ("active", "boolean", to("false")),
                    ("meta", "jsonb", to(r#"{"plan": "pro"}"#)),
                    ("score", "double precision", to("12.5")),
                    ("balance", "numeric(14,2)", to("99.95")),
                    ("tags", "text[]", to("{a,b,c}")),
                    ("mood", "write_mood", to("sad")),
                    ("uid", "uuid", to("11111111-2222-3333-4444-555555555555")),
                ],
            )
            .await;
            let WriteOutcome::Written { rows, .. } = outcome.unwrap() else {
                panic!("not written");
            };
            // What came back is what a page now shows.
            let (_, after) = row_of(&connection, "write_types", 1).await;
            assert_eq!(rows, std::slice::from_ref(&after));
            let at = |name: &str| {
                after[columns.iter().position(|column| column == name).unwrap()].clone()
            };
            assert_eq!(at("id"), Value::Int(1));
            assert_eq!(at("email"), text("new@example.com"));
            assert_eq!(at("name"), Value::Null);
            assert_eq!(at("created_at"), text("2027-02-03 04:05:06+00"));
            assert_eq!(at("active"), Value::Bool(false));
            assert_eq!(at("meta"), text(r#"{"plan": "pro"}"#));
            assert_eq!(at("score"), Value::Float(12.5));
            assert_eq!(at("balance"), text("99.95"));
            assert_eq!(at("tags"), text("{a,b,c}"));
            assert_eq!(at("mood"), text("sad"));
            assert_eq!(at("uid"), text("11111111-2222-3333-4444-555555555555"));
            // The other row is as it was.
            assert_eq!(row_of(&connection, "write_types", 2).await.1, untouched);
            // And the row never conflicts with itself: every one of those
            // columns written again, from what the page holds now. That is
            // what proves each type's loaded value equals itself read again.
            let again = save(
                &connection,
                "write_types",
                1,
                &[
                    ("email", "text", to("back@example.com")),
                    ("name", "text", to("Ada")),
                    (
                        "created_at",
                        "timestamp with time zone",
                        to("2026-01-01 00:00:00+00"),
                    ),
                    ("active", "boolean", to("true")),
                    ("meta", "jsonb", NewValue::Null),
                    ("score", "double precision", to("0.1")),
                    ("balance", "numeric(14,2)", to("12.50")),
                    ("tags", "text[]", to("{}")),
                    ("mood", "write_mood", to("happy")),
                    ("uid", "uuid", NewValue::Null),
                ],
            )
            .await;
            assert!(
                matches!(again, Ok(WriteOutcome::Written { .. })),
                "{again:?}"
            );
        },
    )
    .await;
}

/// What the app's check of a typed value says of a numeric before it is
/// sent (`decimal` in tabletist-core's `src/edit.rs`, whose tests name the
/// same values), held to the server: a value it lets pass is stored as typed,
/// one it refuses for its rounding is stored as the check says it would be,
/// and one it refuses for its size the server refuses too.
#[tokio::test]
async fn a_numeric_is_rounded_and_held_as_the_check_before_a_save_says() {
    /// What the server does with a typed value.
    enum Does {
        Stores(&'static str),
        Refuses,
    }
    use Does::{Refuses, Stores};
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let version: String = admin()
        .await
        .query_one("SHOW server_version_num", &[])
        .await
        .unwrap()
        .get(0);
    // A scale below zero, and one past the digits, came with PostgreSQL 15.
    let wide = version.parse::<u32>().unwrap() >= 150_000;
    if !wide {
        eprintln!("skipped: numeric(5,-2) and numeric(3,5) need PostgreSQL 15 (this is {version})");
    }
    let (hundreds, small) = if wide {
        ("numeric(5,-2)", "numeric(3,5)")
    } else {
        ("numeric", "numeric")
    };
    let create = format!(
        "CREATE TABLE write_numeric (
             id integer PRIMARY KEY,
             plain numeric(10,2),
             hundreds {hundreds},
             small {small}
         );
         INSERT INTO write_numeric VALUES (1, 0, 0, 0)"
    );
    let mut cases = vec![
        ("plain", "numeric(10,2)", "12.5", Stores("12.50")),
        ("plain", "numeric(10,2)", "12.505", Stores("12.51")),
        ("plain", "numeric(10,2)", "-9.999", Stores("-10.00")),
        (
            "plain",
            "numeric(10,2)",
            "99999999.99",
            Stores("99999999.99"),
        ),
        ("plain", "numeric(10,2)", "100000000", Refuses),
    ];
    if wide {
        cases.extend([
            ("hundreds", "numeric(5,-2)", "12300", Stores("12300")),
            ("hundreds", "numeric(5,-2)", "12345", Stores("12300")),
            ("hundreds", "numeric(5,-2)", "12350", Stores("12400")),
            ("hundreds", "numeric(5,-2)", "-12345", Stores("-12300")),
            ("hundreds", "numeric(5,-2)", "49", Stores("0")),
            ("hundreds", "numeric(5,-2)", "50", Stores("100")),
            ("hundreds", "numeric(5,-2)", "9999900", Stores("9999900")),
            // The check refuses these two for their rounding, with what
            // they round to: the server rounds them to it as well, and
            // then has no room for it.
            ("hundreds", "numeric(5,-2)", "9999999", Refuses),
            ("hundreds", "numeric(5,-2)", "99999950", Refuses),
            ("hundreds", "numeric(5,-2)", "10000000", Refuses),
            ("small", "numeric(3,5)", "0.00999", Stores("0.00999")),
            ("small", "numeric(3,5)", "-0.00999", Stores("-0.00999")),
            ("small", "numeric(3,5)", "0.001234", Stores("0.00123")),
            ("small", "numeric(3,5)", "0.01234", Refuses),
            ("small", "numeric(3,5)", "0.01000", Refuses),
            // Rounded to 0.01000 first, as the check says, and refused.
            ("small", "numeric(3,5)", "0.009995", Refuses),
        ]);
    }
    on_its_own_tables(&drop_table("write_numeric"), &create, async move {
        for (column, type_name, typed, does) in cases {
            let (columns, before) = row_of(&connection, "write_numeric", 1).await;
            let place = columns.iter().position(|name| name == column).unwrap();
            let outcome = save(&connection, "write_numeric", 1, &[(column, type_name, to(typed))]).await;
            let (_, after) = row_of(&connection, "write_numeric", 1).await;
            match does {
                Stores(stored) => {
                    assert!(
                        matches!(outcome, Ok(WriteOutcome::Written { .. })),
                        "{type_name} {typed}: {outcome:?}"
                    );
                    assert_eq!(after[place], text(stored), "{type_name} {typed}");
                }
                Refuses => {
                    // Numeric value out of range: the row's own failure,
                    // and nothing is written.
                    let Ok(WriteOutcome::Failed { row: 0, error }) = &outcome else {
                        panic!("{type_name} {typed}: {outcome:?}");
                    };
                    assert!(
                        matches!(error, Error::Query { code, .. } if code.as_deref() == Some("22003")),
                        "{type_name} {typed}: {error:?}"
                    );
                    assert_eq!(after, before, "{type_name} {typed}");
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_row_changed_by_someone_else_is_a_conflict_and_nothing_is_written() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_conflict"),
        &people("write_conflict"),
        async move {
            // Loaded, then changed behind the page's back.
            let (columns, first) = row_of(&connection, "write_conflict", 1).await;
            let (_, second) = row_of(&connection, "write_conflict", 2).await;
            let changes = changes_to(
                "write_conflict",
                vec![
                    by_id(
                        2,
                        vec![cell(&columns, &second, "name", "text", to("Second"))],
                    ),
                    by_id(1, vec![cell(&columns, &first, "name", "text", to("Mine"))]),
                ],
            );
            admin()
                .await
                .batch_execute("UPDATE write_conflict SET name = 'Theirs' WHERE id = 1")
                .await
                .unwrap();
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            let theirs = row_of(&connection, "write_conflict", 1).await.1;
            assert_eq!(theirs[2], text("Theirs"));
            // The row's place in the set, and the row as the server holds it.
            assert_eq!(
                outcome,
                WriteOutcome::Conflicts(vec![Conflict {
                    row: 1,
                    server: Some(theirs),
                }])
            );
            // The other row of the set was not written either.
            assert_eq!(row_of(&connection, "write_conflict", 2).await.1, second);
        },
    )
    .await;
}

#[tokio::test]
async fn a_change_to_a_column_the_save_leaves_alone_is_no_conflict() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_elsewhere"),
        &people("write_elsewhere"),
        async move {
            let (columns, row) = row_of(&connection, "write_elsewhere", 1).await;
            let changes = changes_to(
                "write_elsewhere",
                vec![by_id(
                    1,
                    vec![cell(&columns, &row, "name", "text", to("Mine"))],
                )],
            );
            admin()
                .await
                .batch_execute("UPDATE write_elsewhere SET score = 99 WHERE id = 1")
                .await
                .unwrap();
            let outcome = within(connection.write(&changes, &StopFlag::new())).await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
            // Their change stands beside this one.
            assert_eq!(
                row_of(&connection, "write_elsewhere", 1).await.1[2..],
                [text("Mine"), Value::Float(99.0)]
            );
        },
    )
    .await;
}

#[tokio::test]
async fn a_row_that_is_gone_is_a_conflict_without_a_row() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_gone"),
        &people("write_gone"),
        async move {
            let (columns, row) = row_of(&connection, "write_gone", 3).await;
            let changes = changes_to(
                "write_gone",
                vec![by_id(
                    3,
                    vec![cell(&columns, &row, "name", "text", to("Late"))],
                )],
            );
            admin()
                .await
                .batch_execute("DELETE FROM write_gone WHERE id = 3")
                .await
                .unwrap();
            assert_eq!(
                within(connection.write(&changes, &StopFlag::new())).await,
                Ok(WriteOutcome::Conflicts(vec![Conflict {
                    row: 0,
                    server: None
                }]))
            );
        },
    )
    .await;
}

#[tokio::test]
async fn a_statement_that_fails_undoes_the_rows_before_it() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_undone"),
        &people("write_undone"),
        async move {
            let (columns, first) = row_of(&connection, "write_undone", 1).await;
            let (_, second) = row_of(&connection, "write_undone", 2).await;
            let changes = changes_to(
                "write_undone",
                vec![
                    by_id(
                        1,
                        vec![cell(&columns, &first, "name", "text", to("Written first"))],
                    ),
                    // NOT NULL: the database refuses it.
                    by_id(
                        2,
                        vec![cell(&columns, &second, "email", "text", NewValue::Null)],
                    ),
                ],
            );
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            assert!(
                matches!(
                    &outcome,
                    WriteOutcome::Failed { row: 1, error: Error::Query { code, .. } }
                        if code.as_deref() == Some("23502")
                ),
                "{outcome:?}"
            );
            assert_eq!(row_of(&connection, "write_undone", 1).await.1, first);
            assert_eq!(row_of(&connection, "write_undone", 2).await.1, second);
        },
    )
    .await;
}

/// Bookshop's covers, as the design's new row needs them: an identity key,
/// a required column, a unique one, and two defaults.
fn covers(table: &str) -> String {
    format!(
        "CREATE TABLE {table} (
             id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
             publisher_id bigint NOT NULL,
             kind varchar NOT NULL DEFAULT 'print',
             isbn text UNIQUE,
             created_at timestamp NOT NULL DEFAULT '2026-10-07 10:42:09'
         );
         INSERT INTO {table} (publisher_id, kind, isbn) VALUES
             (9100000000000000001, 'print', '978-1-4028-9462-6'),
             (9100000000000000001, 'ebook', NULL)"
    )
}

fn sets(column: &str, type_name: &str, new: &str) -> InsertValue {
    InsertValue {
        column: column.into(),
        type_name: type_name.into(),
        new: to(new),
    }
}

#[tokio::test]
async fn default_and_now_are_stored_as_the_database_makes_them() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_words",
        "CREATE TABLE write_words (
             id integer PRIMARY KEY,
             kind varchar(20) NOT NULL DEFAULT 'print',
             made_at timestamptz NOT NULL DEFAULT '2026-01-01 00:00:00+00',
             made_on date,
             opens_at time
         );
         INSERT INTO write_words VALUES (1, 'ebook', '2020-02-02 00:00:00+00', NULL, NULL)",
        async move {
            let outcome = save(
                &connection,
                "write_words",
                1,
                &[
                    (
                        "kind",
                        "character varying(20)",
                        NewValue::Default { expression: None },
                    ),
                    ("made_at", "timestamp with time zone", NewValue::Now),
                    ("made_on", "date", NewValue::Now),
                    ("opens_at", "time without time zone", NewValue::Now),
                ],
            )
            .await
            .unwrap();
            assert!(
                matches!(outcome, WriteOutcome::Written { .. }),
                "{outcome:?}"
            );
            let (columns, row) = row_of(&connection, "write_words", 1).await;
            let at = |name: &str| &row[columns.iter().position(|column| column == name).unwrap()];
            // The default's value, and the clock's own: not what was
            // there, and not the words.
            assert_eq!(*at("kind"), text("print"));
            let made = format!("{:?}", at("made_at"));
            assert!(
                !made.contains("2020-02-02") && !made.contains("now"),
                "{made}"
            );
            assert!(!at("made_at").is_null() && !at("made_on").is_null());
            assert!(!at("opens_at").is_null());
            // And in a new row.
            let value = |column: &str, type_name: &str, new: NewValue| InsertValue {
                column: column.into(),
                type_name: type_name.into(),
                new,
            };
            let mut changes = changes_to("write_words", Vec::new());
            changes.inserts = vec![RowInsert {
                set: vec![
                    value("id", "integer", to("2")),
                    value(
                        "kind",
                        "character varying(20)",
                        NewValue::Default { expression: None },
                    ),
                    value("made_at", "timestamp with time zone", NewValue::Now),
                ],
            }];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            assert!(
                matches!(outcome, WriteOutcome::Written { .. }),
                "{outcome:?}"
            );
            let (columns, row) = row_of(&connection, "write_words", 2).await;
            let at = |name: &str| &row[columns.iter().position(|column| column == name).unwrap()];
            assert_eq!(*at("kind"), text("print"));
            assert!(!format!("{:?}", at("made_at")).contains("2026-01-01"));
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_row_comes_back_as_the_database_stored_it() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("covers_new"),
        &covers("covers_new"),
        async move {
            let mut changes = changes_to("covers_new", Vec::new());
            changes.inserts = vec![RowInsert {
                set: vec![sets("publisher_id", "bigint", "9100000000000000004")],
            }];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            let WriteOutcome::Written { inserted, rows, .. } = outcome else {
                panic!("the save wrote");
            };
            assert!(rows.is_empty());
            // Two covers were there: the identity gives 3.
            let (columns, stored) = row_of(&connection, "covers_new", 3).await;
            assert_eq!(inserted, [Some(stored.clone())]);
            let at =
                |name: &str| &stored[columns.iter().position(|column| column == name).unwrap()];
            assert_eq!(*at("id"), Value::Int(3));
            assert_eq!(*at("publisher_id"), Value::Int(9_100_000_000_000_000_004));
            assert_eq!(*at("kind"), Value::Text("print".into()));
            assert_eq!(*at("isbn"), Value::Null);
        },
    )
    .await;
}

#[tokio::test]
async fn a_new_row_that_fails_undoes_the_rows_before_it() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("covers_undone"),
        &covers("covers_undone"),
        async move {
            let (columns, second) = row_of(&connection, "covers_undone", 2).await;
            let mut changes = changes_to(
                "covers_undone",
                vec![by_id(
                    2,
                    vec![cell(
                        &columns,
                        &second,
                        "kind",
                        "character varying",
                        to("audio"),
                    )],
                )],
            );
            changes.inserts = vec![
                RowInsert {
                    set: vec![sets("publisher_id", "bigint", "9100000000000000004")],
                },
                // UNIQUE: the first cover has it.
                RowInsert {
                    set: vec![
                        sets("publisher_id", "bigint", "9100000000000000004"),
                        sets("isbn", "text", "978-1-4028-9462-6"),
                    ],
                },
            ];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            assert!(
                matches!(
                    &outcome,
                    WriteOutcome::FailedInsert { insert: 1, error: Error::Query { code, .. } }
                        if code.as_deref() == Some("23505")
                ),
                "{outcome:?}"
            );
            // Neither the first new row nor the change is there.
            assert_eq!(page_of(&connection, "covers_undone").await.1.len(), 2);
            assert_eq!(row_of(&connection, "covers_undone", 2).await.1, second);
        },
    )
    .await;
}

#[tokio::test]
async fn a_table_without_a_key_takes_a_new_row() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("cover_stamps"),
        "CREATE TABLE cover_stamps (line text DEFAULT 'none', n integer DEFAULT 7)",
        async move {
            let mut changes = changes_to("cover_stamps", Vec::new());
            // Nothing set: DEFAULT VALUES.
            changes.inserts = vec![RowInsert { set: Vec::new() }];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            let WriteOutcome::Written { inserted, .. } = outcome else {
                panic!("the save wrote");
            };
            // No key is needed: the row is what its INSERT returned.
            assert_eq!(
                inserted,
                [Some(vec![Value::Text("none".into()), Value::Int(7)])]
            );
        },
    )
    .await;
}

/// A foreign key that acts on an update does a trigger's work without one:
/// a row changed after the inserts carries the new row that refers to it.
/// What the new row's `INSERT` returned is then not the row.
#[tokio::test]
async fn a_new_row_a_later_change_can_carry_with_it_is_not_known() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("chapters_carried"),
        "CREATE TABLE chapters_carried (
             id integer PRIMARY KEY,
             code text UNIQUE,
             part text REFERENCES chapters_carried (code) ON UPDATE CASCADE
         );
         INSERT INTO chapters_carried VALUES (1, 'a', NULL)",
        async move {
            let chapter = |id: &str, code: &str| RowInsert {
                set: vec![
                    sets("id", "integer", id),
                    sets("code", "text", code),
                    sets("part", "text", "a"),
                ],
            };
            let text = |text: &str| Value::Text(text.into());
            // Alone, the new row is what its INSERT returned.
            let mut changes = changes_to("chapters_carried", Vec::new());
            changes.inserts = vec![chapter("2", "b")];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            let WriteOutcome::Written { inserted, .. } = outcome else {
                panic!("the save wrote: {outcome:?}");
            };
            assert_eq!(inserted, [Some(vec![Value::Int(2), text("b"), text("a")])]);
            // Beside a change of the row it refers to, it is not: the
            // change carries the new row's `part` with it.
            let (columns, first) = row_of(&connection, "chapters_carried", 1).await;
            let mut changes = changes_to(
                "chapters_carried",
                vec![by_id(
                    1,
                    vec![cell(&columns, &first, "code", "text", to("z"))],
                )],
            );
            changes.inserts = vec![chapter("3", "c")];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            let WriteOutcome::Written { inserted, .. } = outcome else {
                panic!("the save wrote: {outcome:?}");
            };
            assert_eq!(inserted, [None]);
            assert_eq!(
                row_of(&connection, "chapters_carried", 3).await.1,
                [Value::Int(3), text("c"), text("z")]
            );
        },
    )
    .await;
}

/// A BEFORE trigger can take a new row for itself, to store it elsewhere or
/// nowhere: the statement goes through and returns no row. That is no
/// failure of the save, and what became of the row is not known.
#[tokio::test]
async fn a_new_row_a_trigger_takes_for_itself_does_not_fail_the_save() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS covers_taken, covers_kept; \
         DROP FUNCTION IF EXISTS covers_taken_keep()",
        "CREATE TABLE covers_taken (id integer PRIMARY KEY, kind text);
         INSERT INTO covers_taken VALUES (1, 'print');
         CREATE TABLE covers_kept (id integer, kind text);
         CREATE FUNCTION covers_taken_keep() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             INSERT INTO covers_kept VALUES (NEW.id, NEW.kind);
             RETURN NULL;
         END $$;
         CREATE TRIGGER covers_taken_before BEFORE INSERT ON covers_taken
             FOR EACH ROW EXECUTE FUNCTION covers_taken_keep()",
        async move {
            let (columns, first) = row_of(&connection, "covers_taken", 1).await;
            let mut changes = changes_to(
                "covers_taken",
                vec![by_id(
                    1,
                    vec![cell(&columns, &first, "kind", "text", to("audio"))],
                )],
            );
            changes.inserts = vec![RowInsert {
                set: vec![sets("id", "integer", "2"), sets("kind", "text", "ebook")],
            }];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            let WriteOutcome::Written { inserted, rows, .. } = outcome else {
                panic!("the save wrote: {outcome:?}");
            };
            assert_eq!(inserted, [None]);
            // The rest of the save is written, and the row is where the
            // trigger put it.
            assert_eq!(rows, [row_of(&connection, "covers_taken", 1).await.1]);
            assert_eq!(page_of(&connection, "covers_taken").await.1.len(), 1);
            assert_eq!(
                page_of(&connection, "covers_kept").await.1,
                [vec![Value::Int(2), Value::Text("ebook".into())]]
            );
        },
    )
    .await;
}

/// `RETURNING` gives a row as its `INSERT` left it, before an AFTER trigger
/// ran, and a trigger can move the row's key, so no read finds it again
/// for sure. On a table with a trigger a new row is written and handed
/// back as not known.
#[tokio::test]
async fn a_new_row_of_a_table_with_a_trigger_is_written_and_not_known() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS covers_seen; DROP FUNCTION IF EXISTS covers_seen_mark()",
        "CREATE TABLE covers_seen (
             id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
             kind text,
             seen text
         );
         CREATE FUNCTION covers_seen_mark() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             UPDATE covers_seen SET seen = 'yes' WHERE id = NEW.id;
             RETURN NULL;
         END $$;
         CREATE TRIGGER covers_seen_after AFTER INSERT ON covers_seen
             FOR EACH ROW EXECUTE FUNCTION covers_seen_mark()",
        async move {
            let mut changes = changes_to("covers_seen", Vec::new());
            changes.inserts = vec![RowInsert {
                set: vec![sets("kind", "text", "print")],
            }];
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            let WriteOutcome::Written { inserted, .. } = outcome else {
                panic!("the save wrote");
            };
            // What `RETURNING` gave is no longer the row.
            assert_eq!(inserted, [None]);
            assert_eq!(
                page_of(&connection, "covers_seen").await.1,
                [vec![
                    Value::Int(1),
                    Value::Text("print".into()),
                    Value::Text("yes".into())
                ]]
            );
        },
    )
    .await;
}

#[tokio::test]
async fn a_value_the_column_cannot_take_is_the_databases_error() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_refused"),
        &people("write_refused"),
        async move {
            let before = row_of(&connection, "write_refused", 1).await.1;
            let outcome = save(
                &connection,
                "write_refused",
                1,
                &[("score", "double precision", to("high"))],
            )
            .await
            .unwrap();
            assert!(
                matches!(
                    &outcome,
                    WriteOutcome::Failed { row: 0, error: Error::Query { code, .. } }
                        if code.as_deref() == Some("22P02")
                ),
                "{outcome:?}"
            );
            assert_eq!(row_of(&connection, "write_refused", 1).await.1, before);
        },
    )
    .await;
}

#[tokio::test]
async fn a_save_on_a_read_only_connection_is_refused() {
    let Some(connection) = connect().await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_read_only"),
        &people("write_read_only"),
        async move {
            let before = row_of(&connection, "write_read_only", 1).await.1;
            let outcome = save(
                &connection,
                "write_read_only",
                1,
                &[("name", "text", to("Grace"))],
            )
            .await;
            assert_eq!(outcome, Err(Error::ReadOnly));
            assert_eq!(row_of(&connection, "write_read_only", 1).await.1, before);
        },
    )
    .await;
}

/// However a save ends, its transaction ends with it: the session is in
/// none, holds no row, and is what a script and a page expect.
#[tokio::test]
async fn a_save_leaves_no_transaction_open_however_it_ends() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_session, write_session_twins",
        &format!(
            "{};
             CREATE TABLE write_session_twins (id integer, name text);
             INSERT INTO write_session_twins VALUES (1, 'a'), (1, 'b')",
            people("write_session")
        ),
        async move {
            let admin = admin().await;
            admin
                .batch_execute("SET lock_timeout = '5s'")
                .await
                .unwrap();
            let pid = backend_pid(&connection).await;
            let (columns, row) = row_of(&connection, "write_session", 1).await;
            let mut stale = row.clone();
            stale[2] = text("What the page never held");
            type Ended = fn(&tabletist_db::Result<WriteOutcome>) -> bool;
            let exits: [(&str, ChangeSet, Ended); 8] = [
                (
                    "a conflict",
                    changes_to(
                        "write_session",
                        vec![by_id(
                            1,
                            vec![cell(&columns, &stale, "name", "text", to("Mine"))],
                        )],
                    ),
                    |ended| matches!(ended, Ok(WriteOutcome::Conflicts(_))),
                ),
                (
                    "a row that is gone",
                    changes_to(
                        "write_session",
                        vec![by_id(
                            99,
                            vec![cell(&columns, &row, "name", "text", to("Mine"))],
                        )],
                    ),
                    |ended| matches!(ended, Ok(WriteOutcome::Conflicts(_))),
                ),
                (
                    "a statement the database refuses",
                    changes_to(
                        "write_session",
                        vec![by_id(
                            1,
                            vec![cell(&columns, &row, "email", "text", NewValue::Null)],
                        )],
                    ),
                    |ended| matches!(ended, Ok(WriteOutcome::Failed { row: 0, .. })),
                ),
                (
                    "a statement that cannot be sent",
                    changes_to(
                        "write_session",
                        vec![by_id(
                            1,
                            vec![cell(&columns, &row, "name", "text", to("a\0b"))],
                        )],
                    ),
                    |ended| matches!(ended, Ok(WriteOutcome::Failed { row: 0, .. })),
                ),
                (
                    "a column the table does not have",
                    changes_to(
                        "write_session",
                        vec![by_id(
                            1,
                            vec![CellChange {
                                column: "nick".into(),
                                type_name: "text".into(),
                                loaded: Value::Null,
                                new: to("Mine"),
                            }],
                        )],
                    ),
                    |ended| matches!(ended, Err(Error::Query { .. })),
                ),
                (
                    "a table that is not there",
                    changes_to(
                        "write_session_nowhere",
                        vec![by_id(
                            1,
                            vec![cell(&columns, &row, "name", "text", to("Mine"))],
                        )],
                    ),
                    |ended| matches!(ended, Err(Error::Query { .. })),
                ),
                (
                    "a key that matches two rows",
                    changes_to(
                        "write_session_twins",
                        vec![by_id(
                            1,
                            vec![CellChange {
                                column: "name".into(),
                                type_name: "text".into(),
                                loaded: text("a"),
                                new: to("Mine"),
                            }],
                        )],
                    ),
                    |ended| matches!(ended, Err(Error::Query { .. })),
                ),
                (
                    "a save that is written",
                    changes_to(
                        "write_session",
                        vec![by_id(
                            1,
                            vec![cell(&columns, &row, "name", "text", to("Grace"))],
                        )],
                    ),
                    |ended| matches!(ended, Ok(WriteOutcome::Written { .. })),
                ),
            ];
            for (exit, changes, ended_so) in exits {
                let ended = within(connection.write(&changes, &StopFlag::new())).await;
                assert!(ended_so(&ended), "{exit}: {ended:?}");
                assert_eq!(state_of(&admin, pid).await, "idle", "{exit}");
                // No row is still held: someone else changes them at once.
                let free = admin
                    .batch_execute(
                        "UPDATE write_session SET score = score;
                         UPDATE write_session_twins SET name = name",
                    )
                    .await;
                assert!(free.is_ok(), "{exit}: {free:?}");
            }
            // Only the last of them wrote.
            assert_eq!(
                row_of(&connection, "write_session", 1).await.1[1..3],
                [text("a@x"), text("Grace")]
            );
            // A script is fenced as before, and the session's own default
            // is the one it connected with.
            let outcome = run(
                &connection,
                "SHOW default_transaction_read_only; SHOW transaction_read_only; \
                 INSERT INTO write_session VALUES (9, 'z@x', 'Z', 1)",
                10,
            )
            .await
            .unwrap();
            let shown = |index: usize| match &outcome.results[index].outcome {
                StatementOutcome::Rows { rows, .. } => rows[0][0].clone(),
                other => panic!("{other:?}"),
            };
            assert_eq!(shown(0), text("off"));
            assert_eq!(shown(1), text("on"));
            assert!(
                matches!(
                    &outcome.results[2].outcome,
                    StatementOutcome::Error { error: Error::Query { code: Some(code), .. }, .. }
                        if code == "25006"
                ),
                "{outcome:?}"
            );
            assert_eq!(state_of(&admin, pid).await, "idle");
        },
    )
    .await;
}

#[tokio::test]
async fn a_composite_and_a_binary_key_find_their_row() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_composite"),
        "CREATE TABLE write_composite (a integer, b bytea, note text, PRIMARY KEY (a, b));
         INSERT INTO write_composite VALUES
             (1, '\\x00ff10', 'first'), (1, '\\x00ff11', 'second'), (2, '\\x00ff10', 'third')",
        async move {
            let (_, before) = page_of(&connection, "write_composite").await;
            let bytes = Value::Bytes(vec![0x00, 0xff, 0x10].into());
            assert_eq!(before[0][1], bytes);
            let changes = changes_to(
                "write_composite",
                vec![RowChange {
                    key: vec![("a".into(), Value::Int(1)), ("b".into(), bytes.clone())],
                    set: vec![CellChange {
                        column: "note".into(),
                        type_name: "text".into(),
                        loaded: text("first"),
                        new: to("changed"),
                    }],
                }],
            );
            let outcome = within(connection.write(&changes, &StopFlag::new())).await.unwrap();
            let changed = vec![Value::Int(1), bytes, text("changed")];
            assert!(
                matches!(&outcome, WriteOutcome::Written { rows, .. } if *rows == [changed.clone()]),
                "{outcome:?}"
            );
            // Its neighbours, which share half the key each, are as they were.
            let (_, after) = page_of(&connection, "write_composite").await;
            assert_eq!(after, [changed, before[1].clone(), before[2].clone()]);
        },
    )
    .await;
}

/// A key is a row's only when one row has it. Where two do (nothing holds
/// the column unique), the save cannot say which it means.
#[tokio::test]
async fn a_key_that_matches_two_rows_is_an_error_and_nothing_is_written() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_twins"),
        "CREATE TABLE write_twins (id integer, name text);
         INSERT INTO write_twins VALUES (1, 'same'), (1, 'same'), (2, 'other')",
        async move {
            let changes = changes_to(
                "write_twins",
                vec![by_id(
                    1,
                    vec![CellChange {
                        column: "name".into(),
                        type_name: "text".into(),
                        loaded: text("same"),
                        new: to("Mine"),
                    }],
                )],
            );
            let outcome = within(connection.write(&changes, &StopFlag::new())).await;
            assert!(
                matches!(&outcome, Err(Error::Query { message, .. }) if message.contains("more than one row")),
                "{outcome:?}"
            );
            let admin = admin().await;
            let names: Vec<String> = admin
                .query("SELECT name FROM write_twins ORDER BY id", &[])
                .await
                .unwrap()
                .iter()
                .map(|row| row.get(0))
                .collect();
            assert_eq!(names, ["same", "same", "other"]);
        },
    )
    .await;
}

/// The changes to the row `column` finds by `key`.
fn keyed(column: &str, key: Value, set: Vec<CellChange>) -> RowChange {
    RowChange {
        key: vec![(column.into(), key)],
        set,
    }
}

fn names_the_same_row(outcome: &tabletist_db::Result<WriteOutcome>) -> bool {
    matches!(outcome, Err(Error::Query { message, .. }) if message.contains("name the same row"))
}

/// The database decides which row a key finds. `'1'` is an untyped literal,
/// and finds the row of the integer 1; a row has two unique columns; `0.0`
/// and `-0.0` are one float. Each pair passes `check`, which compares the
/// keys as values, and each would read the row as it was twice and write
/// the second change over the first.
#[tokio::test]
async fn changes_that_read_the_same_row_are_refused_and_nothing_is_written() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_same_row, write_same_zero",
        &format!(
            "{};
             CREATE TABLE write_same_zero (k float8 PRIMARY KEY, name text, note text);
             INSERT INTO write_same_zero VALUES (0, 'zero', 'old'), (1.5, 'more', 'old')",
            people("write_same_row")
        ),
        async move {
            let (columns, people) = page_of(&connection, "write_same_row").await;
            let change = |row: usize, column: &str, new: &str| {
                vec![cell(&columns, &people[row], column, "text", to(new))]
            };
            for (column, key) in [("id", text("1")), ("email", text("a@x"))] {
                let changes = changes_to(
                    "write_same_row",
                    vec![
                        by_id(1, change(0, "name", "Mine")),
                        keyed(column, key.clone(), change(0, "score", "9")),
                    ],
                );
                assert_eq!(changes.check(), Ok(()));
                let outcome = within(connection.write(&changes, &StopFlag::new())).await;
                assert!(
                    names_the_same_row(&outcome),
                    "{column} {key:?}: {outcome:?}"
                );
                assert_eq!(page_of(&connection, "write_same_row").await.1, people);
            }

            let (_, zeros) = page_of(&connection, "write_same_zero").await;
            assert_eq!(zeros[0][0], Value::Float(0.0));
            let note = |new: &str, column: &str, loaded: &str| CellChange {
                column: column.into(),
                type_name: "text".into(),
                loaded: text(loaded),
                new: to(new),
            };
            let changes = changes_to(
                "write_same_zero",
                vec![
                    keyed("k", Value::Float(0.0), vec![note("Mine", "name", "zero")]),
                    keyed("k", Value::Float(-0.0), vec![note("mine", "note", "old")]),
                ],
            );
            assert_eq!(changes.check(), Ok(()));
            let outcome = within(connection.write(&changes, &StopFlag::new())).await;
            assert!(names_the_same_row(&outcome), "{outcome:?}");
            assert_eq!(page_of(&connection, "write_same_zero").await.1, zeros);

            // Two rows are two rows, however their keys are spelled.
            let changes = changes_to(
                "write_same_row",
                vec![
                    by_id(1, change(0, "name", "Mine")),
                    keyed("id", text("2"), change(1, "name", "Theirs")),
                    keyed("email", text("c@x"), change(2, "name", "Third")),
                ],
            );
            let outcome = within(connection.write(&changes, &StopFlag::new())).await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
            let names: Vec<Value> = page_of(&connection, "write_same_row")
                .await
                .1
                .into_iter()
                .map(|row| row[2].clone())
                .collect();
            assert_eq!(names, [text("Mine"), text("Theirs"), text("Third")]);
        },
    )
    .await;
}

/// An `UPDATE` that changes no row (here a trigger drops it) is not a save:
/// the row before it is put back.
#[tokio::test]
async fn an_update_that_does_not_change_one_row_fails_and_is_undone() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_skipped; DROP FUNCTION IF EXISTS write_skipped_skip()",
        &format!(
            "{};
             CREATE FUNCTION write_skipped_skip() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
                 IF NEW.name = 'Skip' THEN RETURN NULL; END IF;
                 RETURN NEW;
             END $$;
             CREATE TRIGGER skip BEFORE UPDATE ON write_skipped
                 FOR EACH ROW EXECUTE FUNCTION write_skipped_skip()",
            people("write_skipped")
        ),
        async move {
            let (columns, first) = row_of(&connection, "write_skipped", 1).await;
            let (_, second) = row_of(&connection, "write_skipped", 2).await;
            let changes = changes_to(
                "write_skipped",
                vec![
                    by_id(
                        1,
                        vec![cell(&columns, &first, "name", "text", to("Written first"))],
                    ),
                    by_id(2, vec![cell(&columns, &second, "name", "text", to("Skip"))]),
                ],
            );
            let outcome = within(connection.write(&changes, &StopFlag::new()))
                .await
                .unwrap();
            assert!(
                matches!(
                    &outcome,
                    WriteOutcome::Failed { row: 1, error: Error::Query { message, .. } }
                        if message.contains("0 rows")
                ),
                "{outcome:?}"
            );
            assert_eq!(row_of(&connection, "write_skipped", 1).await.1, first);
            assert_eq!(row_of(&connection, "write_skipped", 2).await.1, second);
        },
    )
    .await;
}

/// The text a save stores, and the key it finds its row by, is the text it
/// was given, character for character.
const AWKWARD: [&str; 12] = [
    "O'Brien",
    r"C:\temp\new",
    r"a backslash before a quote \' and after '\",
    r"two of each '' \\",
    "naïve café, 漢字, 🙂",
    r#"both "double" and 'single' and \ and é"#,
    "'",
    r"\",
    "$1 $$ ; -- /* not a comment */",
    "a line\nand a\ttab",
    "E'x'",
    r"\x00ff",
];

/// A script cannot change how the server reads a save's text: what it set
/// goes with its transaction.
#[tokio::test]
async fn text_is_stored_exactly_also_after_a_script_set_how_strings_are_read() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_text"),
        "CREATE TABLE write_text (id text PRIMARY KEY, body text)",
        async move {
            let admin = admin().await;
            for text in AWKWARD {
                admin
                    .execute("INSERT INTO write_text VALUES ($1, 'before')", &[&text])
                    .await
                    .unwrap();
            }
            // The refusal stops a plain SET of the first two, so they are
            // set where it does not read: inside a block.
            let outcome = run(
                &connection,
                "DO $$ BEGIN
                     SET standard_conforming_strings = off;
                     SET client_encoding = 'LATIN1';
                 END $$;
                 SET backslash_quote = on;
                 SET search_path = pg_catalog;
                 SET DateStyle = 'German, DMY';
                 SHOW standard_conforming_strings",
                10,
            )
            .await
            .unwrap();
            assert!(
                matches!(
                    &outcome.results[4].outcome,
                    StatementOutcome::Rows { rows, .. } if rows[0][0] == text("off")
                ),
                "{outcome:?}"
            );
            let rows = AWKWARD
                .iter()
                .map(|awkward| RowChange {
                    key: vec![("id".into(), text(awkward))],
                    set: vec![CellChange {
                        column: "body".into(),
                        type_name: "text".into(),
                        loaded: text("before"),
                        new: to(awkward),
                    }],
                })
                .collect();
            let outcome =
                within(connection.write(&changes_to("write_text", rows), &StopFlag::new())).await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
            // Read by another session, through the protocol that carries
            // values as they are.
            let stored = admin
                .query("SELECT id, body FROM write_text", &[])
                .await
                .unwrap();
            let mut ids: Vec<String> = Vec::new();
            for row in &stored {
                let (id, body): (String, String) = (row.get(0), row.get(1));
                assert_eq!(body, id);
                ids.push(id);
            }
            let mut awkward = AWKWARD.map(str::to_owned).to_vec();
            awkward.sort();
            ids.sort();
            assert_eq!(ids, awkward);
        },
    )
    .await;
}

/// PostgreSQL text cannot hold a NUL, and the driver cannot send one: it
/// fails in a way that reads as a lost session. So such a save is the
/// row's failure before anything is sent, and the session lives.
#[tokio::test]
async fn text_holding_a_nul_is_refused_before_anything_is_sent() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(&drop_table("write_nul"), &people("write_nul"), async move {
        let (columns, first) = row_of(&connection, "write_nul", 1).await;
        let (_, second) = row_of(&connection, "write_nul", 2).await;
        let changes = changes_to(
            "write_nul",
            vec![
                by_id(1, vec![cell(&columns, &first, "name", "text", to("Fine"))]),
                by_id(2, vec![cell(&columns, &second, "name", "text", to("a\0b"))]),
            ],
        );
        let outcome = within(connection.write(&changes, &StopFlag::new())).await;
        assert!(
            matches!(
                &outcome,
                Ok(WriteOutcome::Failed { row: 1, error: Error::Query { message, .. } })
                    if message.contains("NUL")
            ),
            "{outcome:?}"
        );
        assert_eq!(row_of(&connection, "write_nul", 1).await.1, first);
    })
    .await;
}

/// The row is read locked. While someone else's change to it is not yet
/// committed the save waits, and then compares what they committed: read
/// without the lock, it would see the row as it was, find no conflict, and
/// write over their change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_waits_for_a_change_in_flight_and_then_sees_it() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_locked"),
        &people("write_locked"),
        async move {
            let (columns, row) = row_of(&connection, "write_locked", 1).await;
            let changes = changes_to(
                "write_locked",
                vec![by_id(
                    1,
                    vec![cell(&columns, &row, "name", "text", to("Mine"))],
                )],
            );
            let theirs = admin().await;
            theirs
                .batch_execute("BEGIN; UPDATE write_locked SET name = 'Theirs' WHERE id = 1")
                .await
                .unwrap();
            let connection = std::sync::Arc::new(connection);
            let saving = {
                let connection = std::sync::Arc::clone(&connection);
                tokio::spawn(async move { connection.write(&changes, &StopFlag::new()).await })
            };
            // Until the save waits for their lock.
            let admin = admin().await;
            within(async {
                loop {
                    let waiting: i64 = admin
                        .query_one(
                            "SELECT count(*) FROM pg_stat_activity \
                             WHERE wait_event_type = 'Lock' AND pid <> pg_backend_pid() \
                               AND position('write_locked' in query) > 0",
                            &[],
                        )
                        .await
                        .unwrap()
                        .get(0);
                    if waiting > 0 {
                        break;
                    }
                    assert!(!saving.is_finished(), "the save did not wait");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await;
            theirs.batch_execute("COMMIT").await.unwrap();
            let outcome = within(saving).await.unwrap().unwrap();
            let now = row_of(&connection, "write_locked", 1).await.1;
            assert_eq!(now[2], text("Theirs"));
            assert_eq!(
                outcome,
                WriteOutcome::Conflicts(vec![Conflict {
                    row: 0,
                    server: Some(now),
                }])
            );
        },
    )
    .await;
}

/// A `COMMIT` the database refuses (a constraint checked only then) wrote
/// nothing: it is the save's error, on a session that lives.
#[tokio::test]
async fn a_commit_the_database_refuses_is_the_saves_error_and_nothing_is_written() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_deferred"),
        "CREATE TABLE write_deferred (
             id integer PRIMARY KEY,
             email text NOT NULL,
             CONSTRAINT write_deferred_email UNIQUE (email) DEFERRABLE INITIALLY DEFERRED
         );
         INSERT INTO write_deferred VALUES (1, 'a@x'), (2, 'b@x')",
        async move {
            let admin = admin().await;
            let pid = backend_pid(&connection).await;
            let before = page_of(&connection, "write_deferred").await.1;
            let outcome = save(&connection, "write_deferred", 1, &[("email", "text", to("b@x"))]).await;
            assert!(
                matches!(&outcome, Err(Error::Query { code, .. }) if code.as_deref() == Some("23505")),
                "{outcome:?}"
            );
            assert_eq!(page_of(&connection, "write_deferred").await.1, before);
            assert_eq!(state_of(&admin, pid).await, "idle");
            // And the session saves as before.
            let outcome = save(&connection, "write_deferred", 1, &[("email", "text", to("c@x"))]).await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_during_a_save_undoes_it() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_cancel; DROP FUNCTION IF EXISTS write_cancel_slow()",
        // For one name only, the UPDATE runs far longer than the test waits.
        &format!(
            "{};
             CREATE FUNCTION write_cancel_slow() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
                 IF NEW.name = 'Slow' THEN PERFORM pg_sleep(20); END IF;
                 RETURN NEW;
             END $$;
             CREATE TRIGGER slow BEFORE UPDATE ON write_cancel
                 FOR EACH ROW EXECUTE FUNCTION write_cancel_slow()",
            people("write_cancel")
        ),
        async move {
            let admin = admin().await;
            let pid = backend_pid(&connection).await;
            let (columns, first) = row_of(&connection, "write_cancel", 1).await;
            let (_, second) = row_of(&connection, "write_cancel", 2).await;
            let changes = changes_to(
                "write_cancel",
                vec![
                    by_id(
                        1,
                        vec![cell(&columns, &first, "name", "text", to("Written first"))],
                    ),
                    by_id(2, vec![cell(&columns, &second, "name", "text", to("Slow"))]),
                ],
            );
            let cancel = connection.cancel_handle();
            let connection = std::sync::Arc::new(connection);
            let saving = {
                let connection = std::sync::Arc::clone(&connection);
                tokio::spawn(async move { connection.write(&changes, &StopFlag::new()).await })
            };
            runs_on_the_server(&admin, "SET \"name\" = 'Slow'").await;
            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            while !saving.is_finished() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "cancel must stop the save"
                );
                cancel.cancel().await.unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            // The save's own end, not a row's failure.
            assert_eq!(saving.await.unwrap(), Err(Error::Cancelled));
            // Nothing was written, the row before the cancelled one included.
            assert_eq!(row_of(&connection, "write_cancel", 1).await.1, first);
            assert_eq!(row_of(&connection, "write_cancel", 2).await.1, second);
            assert_eq!(state_of(&admin, pid).await, "idle");
            // And the session saves as before.
            let outcome = save(
                &connection,
                "write_cancel",
                1,
                &[("name", "text", to("Quick"))],
            )
            .await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
        },
    )
    .await;
}

/// Waits until a statement of another session holding `marker` waits for a
/// lock on the server.
async fn waits_for_a_lock(admin: &tokio_postgres::Client, marker: &str) {
    within(async {
        loop {
            let waiting: i64 = admin
                .query_one(
                    "SELECT count(*) FROM pg_stat_activity \
                     WHERE wait_event_type = 'Lock' AND pid <> pg_backend_pid() \
                       AND position($1 in query) > 0",
                    &[&marker],
                )
                .await
                .unwrap()
                .get(0);
            if waiting > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
}

/// The names of `table`'s people, in key order, read by another session.
async fn names_of(table: &str) -> Vec<String> {
    admin()
        .await
        .query(&format!("SELECT name FROM {table} ORDER BY id"), &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

/// A save told to stop before it began sends nothing, and ends as a
/// cancelled one does.
#[tokio::test]
async fn a_save_stopped_before_it_starts_writes_nothing() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_stopped_early"),
        &people("write_stopped_early"),
        async move {
            let admin = admin().await;
            let pid = backend_pid(&connection).await;
            let (columns, first) = row_of(&connection, "write_stopped_early", 1).await;
            let changes = changes_to(
                "write_stopped_early",
                vec![by_id(
                    1,
                    vec![cell(&columns, &first, "name", "text", to("Mine"))],
                )],
            );
            let stop = StopFlag::new();
            stop.stop();
            let outcome = within(connection.write(&changes, &stop)).await;
            assert_eq!(outcome, Err(Error::Cancelled));
            assert_eq!(names_of("write_stopped_early").await, ["Ada", "Bea", "Cy"]);
            assert_eq!(state_of(&admin, pid).await, "idle");
            // And the session saves as before.
            let outcome = within(connection.write(&changes, &StopFlag::new())).await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
            assert_eq!(names_of("write_stopped_early").await, ["Mine", "Bea", "Cy"]);
        },
    )
    .await;
}

/// A cancel request stops a statement that is running, and does nothing
/// between two. Here the save is told to stop while its second read waits
/// for a row someone else holds, and nothing is cancelled: they let go, the
/// read comes back with the row as the page loaded it, and the save ends
/// there, before its first `UPDATE`, as a cancelled one does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_between_two_statements_of_a_save_undoes_it() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        &drop_table("write_stopped"),
        &people("write_stopped"),
        async move {
            let admin = admin().await;
            let pid = backend_pid(&connection).await;
            let (columns, rows) = page_of(&connection, "write_stopped").await;
            let name =
                |row: usize, new: &str| vec![cell(&columns, &rows[row], "name", "text", to(new))];
            // The second row first: its read is over when the first row's
            // waits.
            let changes = changes_to(
                "write_stopped",
                vec![by_id(2, name(1, "Second")), by_id(1, name(0, "First"))],
            );
            let theirs = self::admin().await;
            theirs
                .batch_execute("BEGIN; SELECT 1 FROM write_stopped WHERE id = 1 FOR UPDATE")
                .await
                .unwrap();
            let stop = StopFlag::new();
            let connection = std::sync::Arc::new(connection);
            let saving = {
                let connection = std::sync::Arc::clone(&connection);
                let changes = changes.clone();
                let stop = stop.clone();
                tokio::spawn(async move { connection.write(&changes, &stop).await })
            };
            waits_for_a_lock(&admin, "write_stopped").await;
            stop.stop();
            theirs.batch_execute("ROLLBACK").await.unwrap();
            // The save's own end, though no statement of it was cancelled.
            assert_eq!(within(saving).await.unwrap(), Err(Error::Cancelled));
            assert_eq!(names_of("write_stopped").await, ["Ada", "Bea", "Cy"]);
            assert_eq!(state_of(&admin, pid).await, "idle");
            // And the session saves as before.
            let outcome = within(connection.write(&changes, &StopFlag::new())).await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
            assert_eq!(names_of("write_stopped").await, ["First", "Second", "Cy"]);
        },
    )
    .await;
}

/// A cancel can land on the `COMMIT` itself: here a constraint checked only
/// then takes far longer than the test waits. A `COMMIT` that was cancelled
/// committed nothing, and that is the save's end, on a session that lives.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancel_that_lands_on_the_commit_undoes_the_save() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_commit; DROP FUNCTION IF EXISTS write_commit_slow()",
        // For one name only: the next save commits at once.
        &format!(
            "{};
             CREATE FUNCTION write_commit_slow() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
                 IF NEW.name = 'Slow' THEN PERFORM pg_sleep(20); END IF;
                 RETURN NULL;
             END $$;
             CREATE CONSTRAINT TRIGGER slow AFTER UPDATE ON write_commit
                 DEFERRABLE INITIALLY DEFERRED
                 FOR EACH ROW EXECUTE FUNCTION write_commit_slow()",
            people("write_commit")
        ),
        async move {
            let admin = admin().await;
            let pid = backend_pid(&connection).await;
            let (columns, first) = row_of(&connection, "write_commit", 1).await;
            let changes = changes_to(
                "write_commit",
                vec![by_id(
                    1,
                    vec![cell(&columns, &first, "name", "text", to("Slow"))],
                )],
            );
            let cancel = connection.cancel_handle();
            let connection = std::sync::Arc::new(connection);
            let saving = {
                let connection = std::sync::Arc::clone(&connection);
                tokio::spawn(async move { connection.write(&changes, &StopFlag::new()).await })
            };
            // Until the save's session, and no other test's, runs its COMMIT.
            within(async {
                loop {
                    let committing: bool = admin
                        .query_one(
                            "SELECT count(*) > 0 FROM pg_stat_activity \
                             WHERE pid = $1 AND state = 'active' AND query = 'COMMIT'",
                            &[&pid],
                        )
                        .await
                        .unwrap()
                        .get(0);
                    if committing {
                        break;
                    }
                    assert!(!saving.is_finished(), "the commit did not wait");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await;
            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            while !saving.is_finished() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "cancel must stop the commit"
                );
                cancel.cancel().await.unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert_eq!(saving.await.unwrap(), Err(Error::Cancelled));
            // No transaction is left open: asked before the session runs
            // anything else, since a page's own rollback would end one.
            assert_eq!(state_of(&admin, pid).await, "idle");
            // And nothing was written.
            assert_eq!(row_of(&connection, "write_commit", 1).await.1, first);
            // And the session saves as before.
            let outcome = save(
                &connection,
                "write_commit",
                1,
                &[("name", "text", to("Quick"))],
            )
            .await;
            assert!(
                matches!(outcome, Ok(WriteOutcome::Written { .. })),
                "{outcome:?}"
            );
        },
    )
    .await;
}

/// A trigger the update fires can give a second row the key, or take the
/// key from the row. The save then has no one row to hand back: it is an
/// error, and what it wrote (and what the trigger wrote) is undone.
#[tokio::test]
async fn a_row_that_cannot_be_read_back_alone_is_an_error_and_is_undone() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    on_its_own_tables(
        "DROP TABLE IF EXISTS write_twinned, write_moved;
         DROP FUNCTION IF EXISTS write_twinned_twin(), write_moved_move()",
        "CREATE TABLE write_twinned (id integer, name text);
         INSERT INTO write_twinned VALUES (1, 'one'), (2, 'two');
         CREATE FUNCTION write_twinned_twin() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             INSERT INTO write_twinned VALUES (NEW.id, 'twin');
             RETURN NEW;
         END $$;
         CREATE TRIGGER twin AFTER UPDATE ON write_twinned
             FOR EACH ROW EXECUTE FUNCTION write_twinned_twin();
         CREATE TABLE write_moved (id integer, name text);
         INSERT INTO write_moved VALUES (1, 'one'), (2, 'two');
         CREATE FUNCTION write_moved_move() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             NEW.id := NEW.id + 100;
             RETURN NEW;
         END $$;
         CREATE TRIGGER move BEFORE UPDATE ON write_moved
             FOR EACH ROW EXECUTE FUNCTION write_moved_move()",
        async move {
            let admin = admin().await;
            for (table, said) in [
                ("write_twinned", "more than one row"),
                ("write_moved", "could not be read back"),
            ] {
                let changes = changes_to(
                    table,
                    vec![by_id(
                        1,
                        vec![CellChange {
                            column: "name".into(),
                            type_name: "text".into(),
                            loaded: text("one"),
                            new: to("Mine"),
                        }],
                    )],
                );
                let outcome = within(connection.write(&changes, &StopFlag::new())).await;
                assert!(
                    matches!(&outcome, Err(Error::Query { message, .. }) if message.contains(said)),
                    "{table}: {outcome:?}"
                );
                let rows: Vec<(i32, String)> = admin
                    .query(
                        &format!("SELECT id, name FROM {table} ORDER BY id, name"),
                        &[],
                    )
                    .await
                    .unwrap()
                    .iter()
                    .map(|row| (row.get(0), row.get(1)))
                    .collect();
                assert_eq!(
                    rows,
                    [(1, "one".to_owned()), (2, "two".to_owned())],
                    "{table}"
                );
            }
        },
    )
    .await;
}

/// The keys that point at `users`, from its own schema and from another:
/// `orders` loses its rows with the user, `billing.invoices` its user.
#[tokio::test]
async fn a_structure_lists_the_keys_that_point_at_its_table() {
    let Some(connection) = connect().await else {
        return;
    };
    let users = connection
        .describe(&ObjectRef::new("public", "users"))
        .await
        .unwrap();
    let said: Vec<(&str, &str, &[String], &str)> = users
        .referenced_by
        .iter()
        .map(|key| {
            (
                key.schema.as_str(),
                key.table.as_str(),
                key.columns.as_slice(),
                key.on_delete.as_str(),
            )
        })
        .collect();
    let user_id = ["user_id".to_owned()];
    assert!(
        said.contains(&("public", "orders", &user_id, "CASCADE")),
        "{said:?}"
    );
    assert!(
        said.contains(&("billing", "invoices", &user_id, "SET NULL")),
        "{said:?}"
    );
    let orders = users
        .referenced_by
        .iter()
        .find(|key| key.table == "orders")
        .unwrap();
    assert_eq!(orders.ref_columns, ["id"]);
    assert_eq!(orders.name.as_deref(), Some("orders_user_id_fkey"));
    assert_eq!(orders.acts(), Some(tabletist_db::Acts::Deletes));
}

/// A partitioned table that has a key is listed once. And a partition of a
/// table that is pointed at is pointed at by the same keys: its rows are
/// the whole table's.
#[tokio::test]
async fn a_partition_lists_the_keys_that_point_at_the_whole_table() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP SCHEMA IF EXISTS refs_parts CASCADE; CREATE SCHEMA refs_parts;
             SET search_path TO refs_parts;
             CREATE TABLE orders (id int, year int, PRIMARY KEY (id, year))
                 PARTITION BY LIST (year);
             CREATE TABLE orders_2025 PARTITION OF orders FOR VALUES IN (2025);
             CREATE TABLE orders_2026 PARTITION OF orders FOR VALUES IN (2026)
                 PARTITION BY LIST (id);
             CREATE TABLE orders_2026_1 PARTITION OF orders_2026 FOR VALUES IN (1);
             CREATE TABLE lines (order_id int, year int,
                 FOREIGN KEY (order_id, year) REFERENCES orders (id, year))
                 PARTITION BY LIST (year);
             CREATE TABLE lines_2025 PARTITION OF lines FOR VALUES IN (2025);
             CREATE TABLE lines_2026 PARTITION OF lines FOR VALUES IN (2026)",
        )
        .await
        .unwrap();
    for table in ["orders", "orders_2025", "orders_2026", "orders_2026_1"] {
        let object = ObjectRef::new("refs_parts", table);
        let keys = connection.describe(&object).await.unwrap().referenced_by;
        let said: Vec<_> = keys.iter().map(|key| key.table.as_str()).collect();
        assert_eq!(said, ["lines"], "{table}");
        assert_eq!(keys[0].columns, ["order_id", "year"], "{table}");
    }
    admin
        .batch_execute("DROP SCHEMA refs_parts CASCADE")
        .await
        .unwrap();
}

/// The rows of the last statement of `outcome`.
fn last_rows(outcome: &ScriptOutcome) -> &StatementOutcome {
    &outcome.results.last().expect("a statement ran").outcome
}

#[tokio::test]
async fn a_results_columns_say_the_table_they_were_read_from() {
    let Some(connection) = connect().await else {
        return;
    };
    let outcome = run(
        &connection,
        "SELECT id, email AS mail, id + 1 AS next FROM users ORDER BY id",
        10,
    )
    .await
    .unwrap();
    let rows = last_rows(&outcome);
    let Some(TableOrigin::Oid(users)) = rows.table_of(0).cloned() else {
        panic!("a column of users says its table: {rows:?}");
    };
    assert_eq!(
        rows.table_of(1),
        Some(&TableOrigin::Oid(users)),
        "through an alias"
    );
    assert_eq!(rows.table_of(2), None, "an expression");
    // The column's number in `users` (`id`, then `email`), through an alias.
    assert_eq!(
        rows.origin_of(0).map(|origin| &origin.column),
        Some(&ColumnOrigin::Number(1))
    );
    assert_eq!(
        rows.origin_of(1).map(|origin| &origin.column),
        Some(&ColumnOrigin::Number(2)),
        "through an alias"
    );
    assert_eq!(rows.origin_of(2), None, "an expression");
    // The column shown as `id` is read from `email`: the table alone looks
    // right, the column says otherwise.
    let outcome = run(&connection, "SELECT email AS id FROM users", 10)
        .await
        .unwrap();
    let rows = last_rows(&outcome);
    assert_eq!(rows.table_of(0), Some(&TableOrigin::Oid(users)));
    assert_eq!(
        rows.origin_of(0).map(|origin| &origin.column),
        Some(&ColumnOrigin::Number(2)),
        "a column shown under another's name"
    );
    // A run that writes reads its rows another way (no cursor), and says
    // the same.
    let Some(writable) = connect_as(Access::Writable).await else {
        return;
    };
    let outcome = write(&writable, "SELECT id FROM users", 10).await.unwrap();
    assert_eq!(
        last_rows(&outcome).table_of(0),
        Some(&TableOrigin::Oid(users))
    );
    assert_eq!(
        last_rows(&outcome)
            .origin_of(0)
            .map(|origin| &origin.column),
        Some(&ColumnOrigin::Number(1))
    );
}

#[tokio::test]
async fn a_table_found_through_the_runs_own_search_path_is_the_one_read() {
    let Some(connection) = connect().await else {
        return;
    };
    // The run's SET is rolled back with it: afterwards `invoices` names
    // nothing. The OID still says which table was read.
    let outcome = run(
        &connection,
        "SET search_path = billing; SELECT * FROM invoices",
        10,
    )
    .await
    .unwrap();
    let Some(TableOrigin::Oid(_)) = last_rows(&outcome).table_of(0) else {
        panic!(
            "billing.invoices is named by its OID: {:?}",
            last_rows(&outcome)
        );
    };
}

/// The table the first column of `text`'s last statement was read from.
async fn first_origin(connection: &Connection, text: &str) -> TableOrigin {
    let outcome = run(connection, text, 10).await.unwrap();
    last_rows(&outcome)
        .table_of(0)
        .cloned()
        .expect("a column of a relation")
}

#[tokio::test]
async fn a_results_table_is_named_by_its_oid() {
    let Some(connection) = connect().await else {
        return;
    };
    let origin = |text| first_origin(&connection, text);
    let users = origin("SELECT id FROM users").await;
    let mut table = connection.result_table(&users).await.unwrap();
    assert_eq!(&table.columns[..2], [(1, "id".into()), (2, "email".into())]);
    table.columns.clear();
    assert_eq!(
        table,
        ResultTable {
            origin: users.clone(),
            object: ObjectRef::new("public", "users"),
            kind: ObjectKind::Table,
            apart: false,
            columns: Vec::new(),
            session_schema: None,
        }
    );
    let invoices = origin("SET search_path = billing; SELECT * FROM invoices").await;
    assert_eq!(
        connection.result_table(&invoices).await.unwrap().object,
        ObjectRef::new("billing", "invoices"),
        "the table the run read, not the one the name finds now"
    );
    let view = origin("SELECT id FROM active_users").await;
    assert_eq!(
        connection.result_table(&view).await.unwrap().kind,
        ObjectKind::View
    );
    let counts = origin("SELECT n FROM user_counts").await;
    assert_eq!(
        connection.result_table(&counts).await.unwrap().kind,
        ObjectKind::MaterializedView
    );
    assert!(connection.result_table(&TableOrigin::Oid(0)).await.is_err());
    let named = TableOrigin::Named(ObjectRef::new("public", "users"));
    assert!(connection.result_table(&named).await.is_err());
}

#[tokio::test]
async fn a_results_table_does_not_list_a_dropped_column() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP TABLE IF EXISTS result_columns_scratch;
             CREATE TABLE result_columns_scratch (a int, b int, c int);
             ALTER TABLE result_columns_scratch DROP COLUMN b",
        )
        .await
        .unwrap();
    let scratch = first_origin(&connection, "SELECT a FROM result_columns_scratch").await;
    let table = connection.result_table(&scratch).await.unwrap();
    admin
        .batch_execute("DROP TABLE result_columns_scratch")
        .await
        .unwrap();
    assert_eq!(table.columns, [(1, "a".into()), (3, "c".into())]);
}

#[tokio::test]
async fn a_temporary_tables_result_is_apart() {
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let outcome = write(
        &connection,
        "CREATE TEMP TABLE scratch_t (id int); SELECT id FROM scratch_t",
        10,
    )
    .await
    .unwrap();
    let Some(origin) = last_rows(&outcome).table_of(0).cloned() else {
        panic!("a column of a relation: {:?}", last_rows(&outcome));
    };
    // The run's end does not drop a temporary table, which belongs to the
    // session, so a later look on the same connection finds it and sets it
    // apart.
    let table = connection.result_table(&origin).await.unwrap();
    assert!(table.apart, "a temporary table is apart");
    assert_eq!(table.object.name, "scratch_t");
}

#[tokio::test]
async fn a_result_that_is_not_a_table_or_view_is_refused() {
    let Some(connection) = connect().await else {
        return;
    };
    let admin = admin().await;
    admin
        .batch_execute(
            "DROP SEQUENCE IF EXISTS result_seq_scratch;
             CREATE SEQUENCE result_seq_scratch",
        )
        .await
        .unwrap();
    let origin = first_origin(&connection, "SELECT last_value FROM result_seq_scratch").await;
    let result = connection.result_table(&origin).await;
    admin
        .batch_execute("DROP SEQUENCE result_seq_scratch")
        .await
        .unwrap();
    assert!(result.is_err(), "a sequence is neither table nor view");
}

/// Whether the result of statement `shown` of `text`, run in `mode`, is
/// offered for deleting, asked as the app asks: the run and the statement,
/// the table the database names, its structure's key, and the key's
/// columns.
async fn deletable(
    connection: &Connection,
    text: &str,
    mode: ScriptMode,
    shown: usize,
) -> Result<(), tabletist_db::sql::NotDeletable> {
    let statements = script(text);
    let outcome = within(connection.run_script(&statements, 100, mode, &StopFlag::new()))
        .await
        .unwrap();
    let run = tabletist_db::sql::Run {
        statements: &statements,
        shown,
        mode,
        outcome: &outcome,
    };
    let (shape, origin) = tabletist_db::sql::shown_table(Dialect::Postgres, &run)?;
    let named = connection.result_table(origin).await.unwrap();
    let key = connection.describe(&named.object).await.unwrap().row_key();
    tabletist_db::sql::shown_key(Dialect::Postgres, &shape, &run, &named, key.as_deref())
}

#[tokio::test]
async fn a_results_rows_are_offered_for_deleting_only_where_it_shows_one_tables_key() {
    use tabletist_db::sql::NotDeletable;
    let Some(connection) = connect().await else {
        return;
    };
    let read = ScriptMode::ReadOnly;
    assert_eq!(
        deletable(&connection, "SELECT * FROM users WHERE id > 0", read, 0).await,
        Ok(())
    );
    // The table the run's own search path found, by its OID.
    assert_eq!(
        deletable(
            &connection,
            "SET search_path = billing; SELECT * FROM invoices",
            read,
            1
        )
        .await,
        Ok(())
    );
    assert_eq!(
        deletable(
            &connection,
            "SELECT * FROM users a JOIN users b ON b.id = a.id",
            read,
            0
        )
        .await,
        Err(NotDeletable::NotOneTable)
    );
    assert_eq!(
        deletable(&connection, "SELECT * FROM active_users", read, 0).await,
        Err(NotDeletable::NotATable)
    );
    assert_eq!(
        deletable(&connection, "SELECT name AS id, email FROM users", read, 0).await,
        Err(NotDeletable::KeyNotShown)
    );
    let Some(writable) = connect_as(Access::Writable).await else {
        return;
    };
    assert_eq!(
        deletable(
            &writable,
            "SELECT * FROM users WHERE id < 0; UPDATE users SET name = name WHERE id < 0",
            ScriptMode::Write,
            0
        )
        .await,
        Err(NotDeletable::NotLast)
    );
}

/// The two answers to the question before Explain analyze of a write, sent
/// as the app sends them: Explain without running plans it and runs
/// nothing; Run and roll back measures it and leaves nothing changed.
#[tokio::test]
async fn the_explain_answers_send_what_they_say() {
    use tabletist_db::plan::Explain;
    let Some(connection) = connect_as(Access::Writable).await else {
        return;
    };
    let admin = admin().await;
    scratch(&admin, "explain_answers").await;
    admin
        .batch_execute("INSERT INTO explain_answers VALUES (1), (2)")
        .await
        .unwrap();
    let statement = script("DELETE FROM explain_answers").remove(0);
    let send = |how, mode| {
        let sent = vec![
            tabletist_db::plan::explained(tabletist_db::plan::Engine::Postgres, &statement, how)
                .unwrap(),
        ];
        let connection = &connection;
        async move {
            within(connection.run_script(&sent, u32::MAX, mode, &StopFlag::new()))
                .await
                .unwrap()
        }
    };
    let estimate = send(Explain::Estimate, ScriptMode::ReadOnly).await;
    assert!(
        matches!(estimate.results[0].outcome, StatementOutcome::Rows { .. }),
        "{estimate:?}"
    );
    let measured = send(Explain::Analyze, ScriptMode::WriteRolledBack).await;
    assert!(
        matches!(measured.results[0].outcome, StatementOutcome::Rows { .. }),
        "{measured:?}"
    );
    assert_eq!(measured.end, ScriptEnd::RolledBack);
    assert_eq!(
        counted(&admin, "SELECT count(*) FROM explain_answers").await,
        2
    );
    admin
        .batch_execute("DROP TABLE explain_answers")
        .await
        .unwrap();
}

#[tokio::test]
async fn a_schemas_columns_are_listed_in_one_query_with_their_types() {
    let Some(connection) = connect().await else {
        return;
    };
    let columns = connection.list_columns("public").await.unwrap().unwrap();
    let find = |table: &str, name: &str| {
        columns
            .iter()
            .find(|column| column.table == table && column.name == name)
            .map(|column| column.type_name.as_str())
    };
    assert_eq!(find("users", "id"), Some("integer"));
    assert_eq!(find("users", "balance"), Some("numeric(14,2)"));
    assert_eq!(find("active_users", "email"), Some("text"));
    assert_eq!(find("user_counts", "n"), Some("bigint"));
    let users: Vec<&str> = columns
        .iter()
        .filter(|column| column.table == "users")
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(&users[..3], ["id", "email", "name"]);
}
