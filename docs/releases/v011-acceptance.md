# v0.11.0 Task 10 acceptance record

The final independent Task 10 delta gate recommends **APPROVE for Task 10
DoneClaim only**. Its canonical offline receipt is `offline_pass`: 25 cases
are `PASS`, and the two required offline host cases H01/H02 are `NOT_RUN`.
The separate authorized real-host run is 19/19; its results do not change
those offline case statuses. This record is not GitHub CI, publication,
release-workflow acceptance, or F-wave approval.

## Canonical receipt and identities

```text
.omo/evidence/v0-11/task-10-reissued.20261230-a/task-10-v0-11-final.json
SHA-256 2bd2f7bc006cea91df92068d7ea61dfd25566ba6273abce7cc9b52b848a78950
```

The receipt contains all 27 planned cases exactly once: B01–B05, H01–H02,
W01–W02, T01, C01–C05 and M01–M12. The earlier same-candidate receipt with
SHA-256 `22c10a203b98e03b4be255bc70cd39c0f251a16dbe3eab0a465d30394875dc8f`
is superseded, not canonical.

| Identity | Value |
| --- | --- |
| Candidate parent commit | `17db504af544ca3b56f69c0dd9eac40440b89fda` |
| 275-path source manifest | `7e54cc2edf98025d4f06b4265b01d735293cd59b55514359232fff306a17d440` |
| Authorized host CLI | `607450bd2aaea8639a271eac86b67174fc46e1778dff3528a12398f3e7f9a480` |
| Authorized host harness executable | `17518f625a9f81502e13ba1a9d146222318fb7afbf65d06de2cb58ee0117a174` |

The source, binary and harness values are independently supplied validator
bindings; the host binary and harness are not claimed as executables of the
offline tests. Host provenance SHA-256 is
`15184d9742c3057fca8c9177c9fee25c4d29b2db3dfaaed5b79a1169b8cbd54d`.
The independent report is
`.omo/evidence/v0-11/task-10-final-independent-gate.20261230-a.md`.

## Evidence boundaries

- **B01:** Historical 2.2→2.3 rehearsal and rollback evidence is retained
  from candidate `afe1c5593a8a47f0b3efdad7522a5fbde6c78458`; it is not the
  missing `ff8f6fc` gate and was not rerun. Current 2.3→2.4 evidence is
  separate; no chained upgrade is claimed. See `b01-historical.md` in the
  reissued attempt.
- **B03 Linux smoke:** A fresh local offline Linux x86_64 Section E locked
  release build and six-command smoke passed; the source list and executable
  are bound in `section-e-result.md` in the reissued attempt. This is not
  Linux CI or a full Linux matrix.
- **Linux ranking:** The 12/12 ranking and order-only rejection are inherited
  frozen-input evidence, independently accepted for unchanged relevant
  inputs; ranking was not rerun. It is not CI evidence.
- **Real host:** One separately accepted 19/19 run covers 15 legacy and four
  v0.11 cases. H01/H02 remain offline `NOT_RUN` with empty case evidence; no
  synthetic case implies autonomous model behavior. Live cancellation was
  host-unobservable, with no enabled background path.

## Validator and evidence checks

The independent final review recomputed confinement, nonempty content, byte
counts and local and origin SHA-256 for all 193 references across 154 files,
with no mismatches. These include receipt provenance and release references,
not just case evidence.

The unchanged `tests/v011_acceptance.rs` requires schema 1/task 10, the 27
unique cases, independent source/binary/harness bindings, traceability,
H01/H02 `NOT_RUN` with empty evidence, and `PASS` for every other case when
the verdict is `offline_pass`. Case evidence paths must resolve inside the
attempt and match nonempty content, declared bytes and SHA-256.

The actual final validator log is
`.omo/evidence/v0-11/task-10-reissued.20261230-a/validator-final.log`,
SHA-256 `4b5662dcab2c993bfa5f288f405c268e9431b4128eece80b76848810a041f3dc`.
It records the canonical receipt and independent identities, external receipt
validation, nine passing tests (including eight synthetic controls), exit 0,
and validator scratch absent. Its recorded command was:

```text
rustup run stable cargo test --offline --locked --test v011_acceptance -- --nocapture
```

The docs-only postcheck is separate evidence, not a runtime binding or a
rerun. Neither the missing historical gate, a fresh Linux ranking replay,
Linux CI, additional live inference, nor release acceptance is claimed.
