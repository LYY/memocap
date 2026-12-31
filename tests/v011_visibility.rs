#[path = "support/observable.rs"]
mod support;

use memocap::{
    discovery::Discovery,
    revision::{self, LifecycleState, RevisionRequest},
    scope::PlacementId,
    store::{self, CopyMoveAction, CopyMoveInput, CopyMoveRequest, MatchMode},
    workbench_read::{ReadErrorCode, WorkbenchRead},
};
use serde_json::json;
use support::Fixture;

#[test]
fn recall_and_workbench_rank_only_the_selected_active_kind_corpus() {
    let fixture = Fixture::new();
    let c = store::open(&fixture.database).unwrap();
    let save = |body: &str, kind: &str, scope: &str| {
        store::remember(&c, body, kind, "", scope, true, None).unwrap()
    };
    let first = save("saffron saffron pebble", "context", "global");
    let second = save("cobalt pebble pebble", "context", "global");
    for n in 0..6 {
        save(
            &format!("background synthetic filler{n}"),
            "context",
            "global",
        );
    }
    let read = WorkbenchRead::new(&fixture.database);
    let origins = Discovery::Origins {
        placements: vec![PlacementId::Universal].try_into().unwrap(),
    };
    let observe = || {
        let recall = |selector: &[&str]| {
            let mut args = vec![
                "--json",
                "recall",
                "saffron cobalt",
                "--match",
                "any",
                "--type",
                "context",
                "--limit",
                "1",
            ];
            args.extend(selector);
            let result = fixture.json(&args, true);
            (
                result["matched_ids"].clone(),
                result["returned_ids"].clone(),
            )
        };
        let workbench = read
            .search(
                "saffron cobalt",
                origins.clone(),
                Some(MatchMode::Any),
                Some("context"),
                Some(1),
                None,
            )
            .unwrap();
        (
            recall(&["--placement", "universal"]),
            recall(&["--universal"]),
            (workbench.matched_ids, workbench.returned_ids),
        )
    };
    let baseline = observe();
    let expected_cli = (json!([first, second]), json!([first]));
    assert_eq!(baseline.0, expected_cli);
    assert_eq!(baseline.1, expected_cli);
    assert_eq!(
        baseline.2,
        (
            vec![first.to_string(), second.to_string()],
            vec![first.to_string()]
        )
    );

    let other = format!("repository:{}", "b".repeat(64));
    let mut contaminated = vec![];
    for (case, kind, scope) in [
        ("retired", "context", "global"),
        ("other-origin", "context", other.as_str()),
        ("other-kind", "decision", "global"),
    ] {
        let ids = (0..8)
            .map(|n| {
                let id = save(&format!("saffron synthetic {case}{n}"), kind, scope);
                if case == "retired" {
                    revision::revise(
                        &c,
                        &RevisionRequest::archive(
                            id,
                            PlacementId::Universal,
                            1,
                            &format!("retired-{id}"),
                        ),
                    )
                    .unwrap();
                }
                id
            })
            .collect::<Vec<_>>();
        contaminated.push((case, observe()));
        for id in ids {
            c.execute("DELETE FROM memories WHERE id=?1", [id]).unwrap();
        }
    }
    for (case, observed) in contaminated {
        assert_eq!(observed, baseline, "{case} changed eligible BM25 order");
    }
}

#[test]
fn default_lists_page_only_active_rows_and_default_detail_hides_invalid_content() {
    let fixture = Fixture::new();
    let save = |body| {
        fixture.json(
            &["--json", "remember", body, "--universal", "--force"],
            true,
        )["returned_ids"][0]
            .as_i64()
            .unwrap()
    };
    let active = save("active lighthouse procedure");
    let invalid = save("invalid lighthouse procedure");
    let connection = store::open(&fixture.database).unwrap();
    revision::revise(
        &connection,
        &revision::RevisionRequest::invalidate(invalid, PlacementId::Universal, 1, "invalidate"),
    )
    .unwrap();
    drop(connection);

    let page = fixture.json(&["--json", "list", "--universal", "--limit", "1"], true);
    assert_eq!(page["returned_ids"], serde_json::json!([active]));
    assert_eq!(page["truncated"], false);
    let read = fixture.json(
        &[
            "--json",
            "read",
            &invalid.to_string(),
            "--placement",
            "universal",
        ],
        true,
    );
    assert!(read["results"].as_array().unwrap().is_empty());
    assert!(read["matched_ids"].as_array().unwrap().is_empty());
    assert!(WorkbenchRead::new(&fixture.database)
        .detail(invalid, "universal")
        .is_err());
}

#[test]
fn c03_replacement_is_the_only_scoped_match_before_and_after_restore_for_review() {
    let fixture = Fixture::new();
    let repo_a = fixture.a.to_str().unwrap();
    let repo_b = fixture.b.to_str().unwrap();
    let save = |repo, body| {
        let receipt = fixture.json(
            &[
                "--repo",
                repo,
                "--json",
                "remember",
                body,
                "--topic",
                "navigation",
                "--force",
            ],
            true,
        );
        (
            receipt["returned_ids"][0].as_i64().unwrap(),
            receipt["results"][0]["memory"]["placement"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    };
    let (old, origin) = save(
        repo_a,
        "navigation navigation navigation retired instructions",
    );
    let body = "navigation replacement";
    let (replacement, _) = save(repo_a, body);
    let (review, _) = save(repo_a, "navigation navigation pending review");
    let (invalid, _) = save(repo_a, "navigation navigation incorrect instructions");
    let (archived, _) = save(repo_a, "navigation navigation archived instructions");
    let (_, other_origin) = save(
        repo_b,
        "navigation navigation navigation foreign repository",
    );
    assert_ne!(origin, other_origin);
    let placement: PlacementId = origin.parse().unwrap();
    let c = store::open(&fixture.database).unwrap();
    let mut supersede =
        RevisionRequest::supersede(old, placement.clone(), 1, "c03-supersede", replacement);
    supersede.target_revision = Some(1);
    for request in [
        supersede,
        RevisionRequest::mark_review(review, placement.clone(), 1, "c03-review"),
        RevisionRequest::invalidate(invalid, placement.clone(), 1, "c03-invalidate"),
        RevisionRequest::archive(archived, placement.clone(), 1, "c03-archive"),
    ] {
        revision::revise(&c, &request).unwrap();
    }
    drop(c);

    let read = WorkbenchRead::new(&fixture.database);
    let budget = body.chars().count();
    let discovery = Discovery::Origins {
        placements: vec![placement.clone()].try_into().unwrap(),
    };
    for (state, review_count, superseded_count) in [("superseded", 1, 1), ("needs-review", 2, 0)] {
        let recall = fixture.json(
            &[
                "--repo",
                repo_a,
                "--json",
                "recall",
                "navigation",
                "--placement",
                &origin,
                "--limit",
                "1",
                "--max-chars",
                &budget.to_string(),
            ],
            true,
        );
        assert_eq!(recall["matched_ids"], json!([replacement]));
        assert_eq!(recall["returned_ids"], json!([replacement]));
        assert_eq!(recall["results"][0]["memory"]["content"], body);
        assert_eq!(recall["truncated"], false);
        let activity = fixture.json(
            &[
                "--json",
                "activity",
                "show",
                recall["operation_id"].as_str().unwrap(),
            ],
            true,
        );
        assert_eq!(
            activity["events"][0]["detail"]["metadata"]["matched_ids"],
            json!([replacement])
        );

        let search = read
            .search(
                "navigation",
                discovery.clone(),
                None,
                None,
                Some(1),
                Some(budget),
            )
            .unwrap();
        assert_eq!(search.matched_ids, [replacement.to_string()]);
        assert_eq!(search.returned_ids, search.matched_ids);
        assert_eq!(search.matched_count, 1);
        assert!(!search.truncated);

        let page = read.list(Some(&origin), None, Some(1), 0).unwrap();
        assert_eq!(
            page.items.into_iter().map(|row| row.id).collect::<Vec<_>>(),
            [replacement.to_string()]
        );
        assert!(!page.has_more);
        assert!(read
            .list(Some(&origin), None, Some(1), 1)
            .unwrap()
            .items
            .is_empty());
        let listed = fixture.json(
            &[
                "--repo",
                repo_a,
                "--json",
                "list",
                "--placement",
                &origin,
                "--limit",
                "1",
            ],
            true,
        );
        assert_eq!(listed["returned_ids"], json!([replacement]));
        assert_eq!(listed["truncated"], false);

        let count = read
            .placements()
            .unwrap()
            .into_iter()
            .find(|item| item.placement == origin)
            .unwrap();
        assert_eq!(count.count, 5);
        assert_eq!(count.recommendable_count, 1);
        assert_eq!(
            serde_json::to_value(count.states).unwrap(),
            json!({
                "active": 1, "needs_review": review_count, "superseded": superseded_count,
                "invalid": 1, "archived": 1
            })
        );

        let visible_state = if state == "superseded" {
            LifecycleState::Superseded
        } else {
            LifecycleState::NeedsReview
        };
        let explicit = fixture.json(
            &[
                "--repo",
                repo_a,
                "--json",
                "read",
                &old.to_string(),
                "--placement",
                &origin,
                "--state",
                state,
            ],
            true,
        );
        assert_eq!(explicit["returned_ids"], json!([old]));
        assert_eq!(explicit["results"][0]["applicability"], "unknown");
        let forbidden = fixture.json(
            &[
                "--repo",
                repo_b,
                "--json",
                "read",
                &old.to_string(),
                "--placement",
                &origin,
                "--state",
                state,
            ],
            false,
        );
        assert_eq!(forbidden["matched_ids"], json!([]));
        assert_eq!(forbidden["returned_ids"], json!([]));
        assert_eq!(
            read.detail(old, &origin).unwrap_err().code,
            ReadErrorCode::NotFound
        );
        assert_eq!(
            read.detail_by_state(old, &other_origin, visible_state)
                .unwrap_err()
                .code,
            ReadErrorCode::NotFound
        );
        assert_eq!(
            read.detail_by_state(old, &origin, visible_state)
                .unwrap()
                .state,
            visible_state
        );

        let history = fixture.json(
            &[
                "--repo",
                repo_a,
                "--json",
                "history",
                &old.to_string(),
                "--placement",
                &origin,
            ],
            true,
        );
        assert_eq!(history["revisions"][0]["state"], "superseded");
        assert_eq!(history["revisions"][0]["replacement"], replacement);
        assert_eq!(history["revisions"][1]["revision"], 1);
        assert_eq!(
            history["revisions"][1]["content"],
            "navigation navigation navigation retired instructions"
        );
        let denied = fixture.json(
            &[
                "--repo",
                repo_b,
                "--json",
                "history",
                &old.to_string(),
                "--placement",
                &origin,
            ],
            false,
        );
        assert!(denied
            .get("revisions")
            .is_none_or(serde_json::Value::is_null));

        if visible_state == LifecycleState::Superseded {
            let history_page = read
                .list_by_state(&origin, None, visible_state, Some(1), 0)
                .unwrap();
            assert_eq!(history_page.items[0].id, old.to_string());
            assert!(!history_page.has_more);
            let c = store::open(&fixture.database).unwrap();
            for stale in [
                RevisionRequest::edit(
                    old,
                    placement.clone(),
                    1,
                    "c03-stale-edit",
                    "stale instructions",
                ),
                RevisionRequest::restore(old, placement.clone(), 1, "c03-stale-restore", 1),
            ] {
                assert!(revision::revise(&c, &stale)
                    .unwrap_err()
                    .to_string()
                    .contains("revision conflict"));
            }
            let restored = revision::revise(
                &c,
                &RevisionRequest::restore(old, placement.clone(), 2, "c03-restore", 1),
            )
            .unwrap();
            assert_eq!(restored.revision, 3);
            assert_eq!(restored.state, "needs_review");
        }
    }
}

#[test]
fn history_does_not_follow_a_move_into_another_placement() {
    let fixture = Fixture::new();
    let saved = fixture.json(&["--json", "remember", "original navigation"], true);
    let id = saved["returned_ids"][0].as_i64().unwrap();
    let source: PlacementId = saved["results"][0]["memory"]["placement"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let PlacementId::Repository(repository) = source.clone() else {
        panic!("expected repository placement");
    };
    let mut c = store::open(&fixture.database).unwrap();
    for request in [
        RevisionRequest::mark_review(id, source.clone(), 1, "move-review"),
        RevisionRequest::verify(id, source.clone(), 2, "move-verify", "old scope evidence"),
        RevisionRequest::edit(id, source.clone(), 3, "move-edit", "current navigation"),
    ] {
        revision::revise(&c, &request).unwrap();
    }
    let history = |repo: &str, placement: &str, success| {
        fixture.json(
            &[
                "--repo",
                repo,
                "--json",
                "history",
                &id.to_string(),
                "--placement",
                placement,
            ],
            success,
        )
    };
    let source_str = source.to_string();
    assert_eq!(
        history(fixture.a.to_str().unwrap(), &source_str, true)["revisions"][1]["evidence"],
        "old scope evidence"
    );
    let result = store::copy_move(
        &mut c,
        CopyMoveRequest::prepare(
            repository,
            CopyMoveInput {
                action: CopyMoveAction::Move,
                memory_id: id,
                from: source,
                to: PlacementId::Universal,
                operation_id: None,
                applicability_note: None,
            },
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(result.memory_id, id);
    drop(c);

    assert!(history(fixture.a.to_str().unwrap(), &source_str, false)["revisions"].is_null());
    let new_history = history(fixture.b.to_str().unwrap(), "universal", true);
    assert_eq!(new_history["revisions"].as_array().unwrap().len(), 1);
    assert_eq!(new_history["revisions"][0]["revision"], 5);
    assert_eq!(new_history["revisions"][0]["content"], "current navigation");
    assert!(new_history["revisions"][0]["evidence"].is_null());
}

#[test]
fn cjk_expansion_budget_ignores_unselected_placements_states_and_kinds() {
    let fixture = Fixture::new();
    let c = store::open(&fixture.database).unwrap();
    let other = format!("repository:{}", "a".repeat(64));
    let noise = (0..256)
        .map(|n| format!("望远镜{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    let active =
        store::remember(&c, "望远镜使用说明", "context", "", "global", true, None).unwrap();
    store::remember(&c, &noise, "context", "", &other, true, None).unwrap();
    store::remember(&c, &noise, "decision", "", "global", true, None).unwrap();
    let retired = store::remember(&c, &noise, "context", "", "global", true, None).unwrap();
    revision::revise(
        &c,
        &RevisionRequest::invalidate(retired, PlacementId::Universal, 1, "retire-lexicon"),
    )
    .unwrap();
    drop(c);

    let selected = fixture.json(
        &[
            "--json",
            "recall",
            "望远镜",
            "--universal",
            "--type",
            "context",
        ],
        true,
    );
    assert_eq!(selected["matched_ids"], json!([active]));
    assert_eq!(selected["returned_ids"], json!([active]));
    for selector in [vec!["--library", "--type", "context"], vec!["--universal"]] {
        let mut args = vec!["--json", "recall", "望远镜"];
        args.extend(selector);
        let excessive = fixture.json(&args, false);
        assert!(excessive["error"]["message"]
            .as_str()
            .unwrap()
            .contains("expands to too many terms"));
        assert_eq!(excessive["matched_ids"], json!([]));
    }
}
