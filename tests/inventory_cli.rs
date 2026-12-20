#[path = "support/observable.rs"]
mod support;
use support::Fixture;

#[test]
fn full_inventory_and_exact_pagination_include_other_repositories() {
    let f = Fixture::new();
    f.json(&["remember", "first record", "--json"], true);
    f.json(&["remember", "second record", "--force", "--json"], true);
    let b = f.json(
        &[
            "remember",
            "outside visible",
            "--repo",
            f.b.to_str().unwrap(),
            "--json",
        ],
        true,
    );
    let inventory = f.json(&["scope", "list", "--all", "--json"], true);
    assert_eq!(
        inventory["inventory"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["count"].as_i64().unwrap())
            .sum::<i64>(),
        3
    );
    let placement = b["targets"][0]["repository_id"].as_str().unwrap();
    let exact = f.json(
        &[
            "list",
            "--placement",
            placement,
            "--limit",
            "1",
            "--offset",
            "0",
            "--json",
        ],
        true,
    );
    assert_eq!(exact["results"][0]["memory"]["content"], "outside visible");
    assert_eq!(
        exact["results"][0]["applicable_repositories"],
        serde_json::json!([placement])
    );
    assert!(exact["results"][0]["memory"]["updated_at"].is_string());
    let end = f.json(
        &["list", "--placement", placement, "--offset", "1", "--json"],
        true,
    );
    assert_eq!(end["status"], "empty");
}

#[test]
fn exact_pagination_with_two_records_returns_second_page_and_truncation() {
    let f = Fixture::new();
    let first = f.json(&["remember", "alpha record", "--json"], true);
    let second = f.json(&["remember", "beta record", "--force", "--json"], true);
    let placement = first["targets"][0]["repository_id"].as_str().unwrap();
    assert_eq!(second["targets"][0]["repository_id"], placement);
    let first_id = first["returned_ids"][0].as_i64().unwrap();
    let second_id = second["returned_ids"][0].as_i64().unwrap();
    assert_ne!(first_id, second_id);

    let head = f.json(
        &[
            "list",
            "--placement",
            placement,
            "--limit",
            "1",
            "--offset",
            "0",
            "--json",
        ],
        true,
    );
    assert_eq!(head["status"], "ok");
    assert_eq!(head["results"].as_array().unwrap().len(), 1);
    assert_eq!(head["results"][0]["memory"]["id"], second_id);
    assert_eq!(head["results"][0]["memory"]["content"], "beta record");
    assert_eq!(head["truncated"], true);

    let second_page = f.json(
        &[
            "list",
            "--placement",
            placement,
            "--limit",
            "1",
            "--offset",
            "1",
            "--json",
        ],
        true,
    );
    assert_eq!(second_page["status"], "ok");
    assert_eq!(second_page["results"].as_array().unwrap().len(), 1);
    assert_eq!(second_page["results"][0]["memory"]["id"], first_id);
    assert_eq!(
        second_page["results"][0]["memory"]["content"],
        "alpha record"
    );
    assert_eq!(
        second_page["results"][0]["applicable_repositories"],
        serde_json::json!([placement])
    );
    assert_eq!(second_page["truncated"], false);
}

#[test]
fn exact_inventory_retains_shadow_visibility_in_the_selected_repository() {
    let f = Fixture::new();
    f.json(
        &[
            "remember",
            "shared setting",
            "--topic",
            "setting",
            "--universal",
            "--json",
        ],
        true,
    );
    f.json(
        &["remember", "local setting", "--topic", "setting", "--json"],
        true,
    );
    let receipt = f.json(&["list", "--placement", "universal", "--json"], true);
    assert_eq!(receipt["results"][0]["visibility"], "shadowed");
}
