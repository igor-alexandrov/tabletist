//! A connection that offers programs only its published queries does not
//! exist to an MCP agent: MCP has no tool for published queries, and is
//! never told of one.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

mod support;

use serde_json::json;
use support::{Agent, Shop, server};
use tabletist_access::Level;

#[tokio::test]
async fn a_connection_of_published_queries_only_is_unknown_to_mcp() {
    let shop = Shop::new();
    let published = "Bookshop · staging";
    shop.offer(published, &shop.bookshop(), Level::Published, Vec::new());
    let (server, _log) = server(&shop);
    let agent = Agent::connect(&server).await;
    let listed = agent.call("list_connections", json!({})).await;
    let names: Vec<&str> = listed.answer()["connections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Bookshop · dev"]);
    for (tool, arguments) in [
        (
            "run_query",
            json!({ "connection": published, "sql": "SELECT 1" }),
        ),
        ("describe_schema", json!({ "connection": published })),
    ] {
        let called = agent.call(tool, arguments).await;
        assert_eq!(called.refused(), "unknown_connection", "{tool}");
    }
    // The tools are the ones they were: none for published queries.
    let tools = agent.client.list_all_tools().await.unwrap();
    assert!(tools.iter().all(|tool| !tool.name.contains("published")));
    agent.close().await;
}
