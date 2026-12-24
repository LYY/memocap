# v0.10.0 Workbench acceptance

This document records the Task 8 real-browser acceptance of the local
Workbench and the installation documentation published with v0.10.0. It
describes local synthetic-fixture evidence, not a release download or a CI
run; later tasks verify those separately.

## Candidate and environment

- Runtime candidate commit: `7a3729cfcdba2f27372546796d826646c2993391`
  (`ulw/v0-10-task-8` starts here; the Task 8 harness and documentation are the
  following changes on that branch).
- Native server: `target/debug/memocap` built from that tree with
  `cargo build --locked --bin memocap`, SHA-256
  `fc06e616d17e279a9705a6333717cbd300a280da21aa07ae9d6cce0fa3b6118a`.
- Browser: the browser skill's owned Chromium through `loadOmowright()` and
  `omowright.connectPipe` with an isolated profile, no Bun WebView
  substitution. Recorded browser: Chrome/159.0.8154.113 (`Browser.getVersion`
  in `provenance.json`), Bun 1.3.9, macOS arm64 (Darwin).
- Fixture database: synthetic library in an isolated temporary `HOME` with
  `MEMOCAP_DB`; no personal database, sessions, credentials, or external
  network are used.
- Harness SHA-256: `a2143ab780a829a0c28ecf8e2c669e3f73292dfe61e8a74b8b8d9a29f3bfc176`
  for `tests/v010_browser.mjs` (also recorded in `provenance.json`).

Run the browser acceptance from the worktree:

```sh
cargo build --locked --bin memocap
MEMOCAP_BROWSER_SKILL_ROOT=/Users/liuyuyu/.omo/binary-runtime/5.1.167/plugin/skills/browser \
  bun tests/v010_browser.mjs --binary target/debug/memocap \
  --evidence <attemptDir>/task-8-browser
```

The skill root is the local installed browser skill containing
`scripts/omowright.mjs`; the harness uses no npm install or application
dependency. The evidence directory must not already exist.

## Result

**21/21 browser cases passed.** Supporting native regression commands also
passed: `cargo build --locked --bin memocap`, and
`cargo test --locked --test v010_http --test v010_activity --test v010_read`
(46 tests: 13 HTTP, 22 activity, 11 read), plus `git diff --check`. Full output
and raw evidence are in
`.omo/evidence/v0-10/task-8-attempt-3/` (see `task-8-v0-10.txt` for the
checksummed manifest).

| Case ID | Scenario | Status |
| --- | --- | --- |
| W01 | No-login desktop start, 1440×900 viewport, reload | PASS |
| W01 | Exact high integer deep link (`9007199254740993`), full long CJK body, untrusted HTML text not executed, clipboard reference only `{id, placement}`, wrong-placement 404 and invalid IDs | PASS |
| W01 | Scoped inventory filters (placement, kind), stable pagination and previous/next page state | PASS |
| W01 | Search exact matched/returned counts, nonempty matches with budget zero returned, empty result, stale response ignored | PASS |
| W02 | Visible activity, exact operation/phase filtering, redacted legacy metadata and query terms | PASS |
| T01 | Cross-day metric populations, latency table, exact numerator/denominator/unknown drilldown, duplicate activity event handling | PASS |
| T01 | Revision-mismatch refresh (`409 snapshot_changed`), no-data unknown denominators and unchanged database | PASS |
| W01/W02 | Hostile independent origin on `127.0.0.1` with a different random port: blocked reads, bootstrap, POST, form submission and frame access; unchanged data | PASS |
| W01/W02 | Hostile independent origin on `localhost` with a different random port: same negative access and mutation checks | PASS |
| W01 | Forged `Host` request rejected with `403 invalid_host`; same-origin API without request proof rejected with `403 missing_request_proof` | PASS |
| W01 | 390×844 mobile reload, all four tabs, exact detail body, horizontal overflow check | PASS |
| W01 | Real database state `not_initialized` (200, no creation) | PASS |
| W01 | Real schema `2.2` database state `upgrade_needed` (200, no mutation) | PASS |
| W01 | Real corrupt database state `corrupt` (503, no path leak, unchanged file) | PASS |
| W01 | Real unreadable database state `unavailable` (503, no path leak, unchanged file) | PASS |
| W01 | Real search network error distinct from empty results; retry succeeds | PASS |
| W02 | Cleanup preview cancellation and missing POST CSRF proof (`403 invalid_csrf`), unchanged snapshots | PASS |
| W02 | Stale preview after independent activity change (`409 stale`), no deletion | PASS |
| W02 | Confirmed cleanup removes exactly the inclusive/exclusive time range, UI reports readback remaining count, core/ledger/backup unchanged | PASS |
| W02 | Real five-minute preview expiry (observed after TTL) refuses confirmation and reports no deletion | PASS |
| W01/W02 | Browser network/history and native server log privacy: no synthetic query, credential or CSRF token in URLs, navigation history, stdout or stderr; no non-loopback requests | PASS |

Evidence ties network responses, DOM assertions, screenshots and independent
SQLite snapshots to the same candidate. `baseline.json` and the successive
`after-*.json` files hash the complete core/activity/ledger database image and
backup file. `after-browse`, `after-analytics`, `after-errors`, attack checks
and preview/cancel/stale checks remain byte-identical to the baseline;
`after-confirm.json` differs only in activity rows inside the selected range.

## Evidence

Local evidence root: `.omo/evidence/v0-10/task-8-attempt-3/task-8-browser/` in
the repository main checkout (ignored runtime evidence, not a source release
asset).

- `cases.json`: all 21 case names, status `PASS`, and detailed assertions.
- `provenance.json`: candidate commit, binary/harness SHA-256, browser binary
  and version, Bun version, platform/architecture, and browser-skill entry.
- `baseline.json`, `after-*.json`, `expired-before.json`,
  `expired-after.json`: independent snapshot hashes and backup hash.
- `network-summary.json`: all captured browser requests, methods, statuses and
  loopback-only destinations.
- `privacy.json`: request count, search POST count, navigation-history checks,
  CSRF token checks and native server log checks.
- `desktop-*.png`, `mobile-*.png`, `error-*.png`, `attack-*.png` (including
  `desktop-inventory`, `desktop-detail`, `desktop-search`, `desktop-activity`,
  `desktop-analytics`, `desktop-cleanup-preview`, `desktop-cleanup-confirmed`,
  `desktop-cleanup-expired`, `mobile-detail`, error states, and attack pages):
  real Chromium screenshots from this run.

## Documentation delivered

- `README.md` / `README-CN.md`: `memocap web`, no-login local Workbench
  behavior, loopback trust boundary, read-only browsing and activity cleanup
  limitation, unknown historical fields/diagnostics, no memory editor yet, and
  optional version-matched Skill copy/uninstall.
- `docs/INSTALL.md`: `memocap web` usage with `MEMOCAP_DB`/data location
  selection, absent login/pairing, loopback-only trust and non-exposure
  guidance, error/cleanup behavior, optional Skill copy from the matching
  release tag and manual uninstall without deleting memory data.

## Limitations and scope

- Workbench browsing is read-only. The only write action is a separately
  previewed, explicitly confirmed permanent cleanup of retained activity rows;
  it does not edit, delete or migrate memories, operation ledger rows or
  backups.
- Historical fields and diagnostic signals that were not recorded are shown
  as unknown; no inferred history or synthetic population is displayed.
- There is no memory editor in v0.10.0.
- `memocap web` has no account, login, pairing, per-user authorization, or
  remote-access mode. It trusts local users and processes that can reach the
  machine; do not expose it through proxies or tunnels.
- This acceptance is real-browser evidence on macOS arm64 with synthetic
  fixtures. Linux CI and downloaded native assets are verified by the
  subsequent release/CI tasks, not by this document.
