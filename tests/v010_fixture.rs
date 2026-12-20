mod support;

use serde_json::{json, Value};
use support::v010::{Fixture, ALIAS, NEXT_STEP, TRIAL};

fn alias(fixture: &Fixture, placement: Option<&str>) -> Value {
    let mut args = vec!["recall", ALIAS, "--match", "any", "--json"];
    if let Some(placement) = placement {
        args.extend(["--placement", placement]);
    }
    fixture.json(&fixture.repos.console, &args, true)
}

fn repository_id(fixture: &Fixture, cwd: &std::path::Path) -> String {
    fixture.json(cwd, &["scope", "resolve", "--json"], true)["targets"][0]["repository_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn committed_task_survives_independent_ambiguity_variants() {
    let (pre_save, _) = Fixture::pre_save();
    let repos = &pre_save.repos;
    let console_id = repository_id(&pre_save, &repos.console);
    let other_id = repository_id(&pre_save, &repos.other);
    let before = alias(&pre_save, None);
    assert_eq!(before["status"], "empty", "{before}");

    // Task 7 will replace this write with the actual host invocation.
    let body = repos.task_body();
    let save = pre_save.json(
        &repos.benefits,
        &[
            "remember",
            &body,
            "--domain",
            "trial",
            "--topic",
            "trial-credit",
            "--tags",
            ALIAS,
            "--json",
        ],
        true,
    );
    assert_eq!(save["status"], "inserted", "{save}");
    println!("A save: {save}");
    let a = save["returned_ids"][0].as_i64().unwrap();
    let unambiguous = pre_save.copy_with_task();
    let (ambiguous, e) = pre_save.copy_with_conflict();
    let id = a.to_string();
    for fixture in [&pre_save, &unambiguous, &ambiguous] {
        let read = fixture.json(
            &repos.console,
            &["read", &id, "--placement", TRIAL, "--json"],
            true,
        );
        assert_eq!(read["format_version"], 1);
        assert_eq!(read["package_version"], "0.10.0");
        assert_eq!(read["returned_ids"], json!([a]));
        let memory = &read["results"][0]["memory"];
        assert_eq!(memory["placement"], "domain:trial");
        assert_eq!(memory["content"], body);
        assert!(memory["content"].as_str().unwrap().contains(NEXT_STEP));
        println!(
            "A read copy {}: {}",
            fixture.database.display(),
            read["operation_id"]
        );
    }
    assert_eq!(alias(&pre_save, None)["returned_ids"], json!([a]));
    assert_eq!(alias(&unambiguous, None)["returned_ids"], json!([a]));

    let all = alias(&ambiguous, None);
    let mut candidates: Vec<i64> = serde_json::from_value(all["returned_ids"].clone()).unwrap();
    candidates.sort_unstable();
    assert_ne!(a, e);
    let mut expected = [a, e];
    expected.sort_unstable();
    assert_eq!(candidates, expected);
    println!("A/E receipts: {all}");

    let selected = alias(&ambiguous, Some(TRIAL));
    assert_eq!(selected["searched_placements"], json!(["domain:trial"]));
    assert_eq!(selected["returned_ids"], json!([a]));
    let wrong = ambiguous.json(
        &repos.console,
        &["read", &id, "--placement", &console_id, "--json"],
        true,
    );
    assert_eq!(wrong["status"], "empty", "{wrong}");
    assert_eq!(wrong["returned_ids"], json!([]));
    let misselected = alias(&ambiguous, Some(&other_id));
    assert_eq!(misselected["returned_ids"], json!([e]));
    assert_eq!(misselected["results"][0]["memory"]["placement"], other_id);
    assert!(!misselected["results"][0]["memory"]["content"]
        .as_str()
        .unwrap()
        .contains(&repos.marker));
    let repository_only = alias(&ambiguous, Some(&console_id));
    assert_eq!(repository_only["searched_placements"], json!([console_id]));
    assert_eq!(repository_only["returned_ids"], json!([]));
}

#[test]
fn repository_identity_and_seed_placements_follow_synthetic_checkout() {
    let (fixture, ids) = Fixture::pre_save();
    let repos = &fixture.repos;
    let console = repository_id(&fixture, &repos.console);
    let benefits = repository_id(&fixture, &repos.benefits);
    let other = repository_id(&fixture, &repos.other);
    for cwd in [&repos.branch, &repos.detached_nested] {
        assert_eq!(repository_id(&fixture, cwd), console);
    }
    assert_ne!(console, other);
    println!("repository IDs: console={console} benefits={benefits} other={other}");
    for cwd in [
        &repos.console,
        &repos.benefits,
        &repos.settlement,
        &repos.other,
    ] {
        let scope = fixture.json(cwd, &["scope", "show", "--json"], true);
        assert_eq!(
            scope["domains"],
            if cwd == &repos.other {
                json!([])
            } else {
                json!(["trial"])
            }
        );
    }
    let status = fixture.json(&repos.console, &["status", "--read-only", "--json"], true);
    assert_eq!(status["inspection"]["schema_version"], "2.3");
    println!("seed database: {}", fixture.database.display());
    for (name, id, placement, snippet) in [
        ("B", ids.b, benefits.as_str(), "生产 CreditPending"),
        ("C", ids.c, console.as_str(), "测试环境 CreditPending"),
        ("D", ids.d, benefits.as_str(), "旧流程，未复验"),
        ("convention", ids.convention, TRIAL, "跨仓约定"),
        ("preference", ids.preference, "universal", "个人偏好"),
        ("correction", ids.correction, "universal", "明确纠正"),
    ] {
        let receipt = fixture.json(
            &repos.console,
            &["read", &id.to_string(), "--placement", placement, "--json"],
            true,
        );
        assert_eq!(receipt["returned_ids"], json!([id]));
        let memory = &receipt["results"][0]["memory"];
        assert_eq!(memory["placement"], placement);
        assert!(memory["content"].as_str().unwrap().contains(snippet));
        println!(
            "{name}: id={id} placement={placement} operation_id={}",
            receipt["operation_id"]
        );
    }
}
