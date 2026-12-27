# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
# How to run: see README.md; use the locked binary built from git archive v0.10.1.
"""Freeze synthetic v0.10.1 databases without importing any existing database."""

import json
import os
import signal
import sqlite3
import subprocess
import sys
from contextlib import closing
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Final, TypedDict

SNAPSHOT: Final = Path(__file__).with_name("snapshot.sql").read_text(encoding="utf-8")
EXTENSION: Final = Path(__file__).with_name("extension.sql").read_text(encoding="utf-8")
PRIOR_COMMIT: Final = "50cf3683adac112a5f3ded54f0639521346517a6"
COPY_OPERATION: Final = "00000000-0000-0000-0000-000000000111"
TRIAL: Final = "domain:trial"


class Target(TypedDict):
    repository_id: str


class Receipt(TypedDict):
    status: str
    package_version: str
    format_version: int
    targets: list[Target]
    returned_ids: list[int]


class Capture:
    def __init__(self, binary: Path, root: Path) -> None:
        self.binary = binary
        self.root = root
        self.home = root / "home"
        self.home.mkdir()
        self.database = self.home / "source.db"
        self.env = {
            "HOME": str(self.home),
            "PATH": os.environ["PATH"],
            "GIT_CONFIG_NOSYSTEM": "1",
            "LC_ALL": "C",
            "TZ": "UTC",
        }

    def git(self, cwd: Path, *args: str) -> None:
        subprocess.run(
            ["git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", *args],
            cwd=cwd, env=self.env, check=True, capture_output=True, timeout=30,
        )

    def repo(self, name: str) -> Path:
        repo = self.root / name
        repo.mkdir()
        self.git(repo, "init", "--quiet", "--template=", "-b", "main")
        owner = "unrelated" if name == "other" else "engineering"
        self.git(repo, "remote", "add", "origin", f"https://example.invalid/{owner}/{name}.git")
        return repo

    def cli(self, cwd: Path, *args: str) -> Receipt:
        result = subprocess.run(
            [self.binary, *args, "--json"], cwd=cwd,
            env={**self.env, "MEMOCAP_DB": str(self.database)},
            check=True, capture_output=True, timeout=30,
        )
        receipt: Receipt = json.loads(result.stdout)
        assert (receipt["package_version"], receipt["format_version"]) == ("0.10.1", 1)
        return receipt

    def remember(self, cwd: Path, body: str, *options: str) -> int:
        receipt = self.cli(cwd, "remember", body, *options)
        assert receipt["status"] == "inserted", receipt["status"]
        (memory_id,) = receipt["returned_ids"]
        return memory_id

    def snapshot(self, name: str, locations: dict[Path, str]) -> None:
        dest = self.root / f"{name}.sqlite"
        with (
            closing(sqlite3.connect(self.database.as_uri() + "?mode=ro", uri=True)) as source,
            closing(sqlite3.connect(dest)) as copy,
        ):
            source.backup(copy)
            # The archived CLI records actual checkout paths; normalize only the copies.
            with copy:
                for path, label in locations.items():
                    copy.execute("UPDATE repository_locations SET canonical_path=? WHERE canonical_path=?",
                                 (f"/__memocap_fixture__/{label}", str(path.resolve())))
            copy.execute("PRAGMA journal_mode=DELETE").fetchone()
            copy.execute("VACUUM")
            (source_version,) = source.execute("SELECT minor FROM schema_metadata").fetchone()
            (raw,) = copy.execute(SNAPSHOT).fetchone()
            snapshot = json.loads(raw)
            if name != "empty":
                (extension,) = copy.execute(EXTENSION).fetchone()
                snapshot["extension"] = json.loads(extension)
            assert source_version == 3
            assert snapshot["integrity"] == "ok"
            assert snapshot["foreign_key_violations"] == 0
            assert {row[1] for row in snapshot["locations"]} <= {f"/__memocap_fixture__/{label}" for label in locations.values()}
        snapshot_text = json.dumps(snapshot, ensure_ascii=False, indent=2) + "\n"
        for prefix in {str(self.root), str(Path.home())} - {"/"}:
            assert prefix.encode() not in dest.read_bytes(), "task path leaked into snapshot"
            assert prefix not in snapshot_text, "task path leaked into logical manifest"
        (self.root / f"{name}.json").write_text(snapshot_text, encoding="utf-8")


def freeze(capture: Capture) -> None:
    console, benefits, settlement, other = (capture.repo(name) for name in (
        "console", "benefits", "settlement", "other",
    ))
    git = capture.git
    git(console, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
        "commit", "--allow-empty", "-m", "synthetic root")
    branch, detached = capture.root / "console-branch", capture.root / "console-detached"
    git(console, "worktree", "add", "-b", "trial-work", str(branch))
    git(console, "worktree", "add", "--detach", str(detached), "HEAD")
    nested = detached / "src" / "components"
    nested.mkdir(parents=True)
    repos = {path.name: path for path in (console, benefits, settlement, other, branch)}
    repos["console-detached/src/components"] = nested
    cli = capture.cli
    assert cli(console, "activity", "prepare")["status"] == "ok"
    capture.snapshot("empty", {})
    identities = {name: cli(path, "scope", "resolve")["targets"][0]["repository_id"]
                  for name, path in repos.items()}
    assert identities["console"] == identities["console-branch"] == identities["console-detached/src/components"]
    assert len(set(identities.values())) == 4

    cli(benefits, "scope", "domain", "create", "trial")
    for path in (console, benefits, settlement):
        cli(path, "scope", "domain", "attach", "trial")
    save = capture.remember
    ids = {
        "D": save(benefits, "旧流程，未复验 CreditPending；没有结算回执；synthetic D"),
        "B": save(benefits, "生产模拟 CreditPending；已核对合成正式回执，再查结算；synthetic B"),
        "C": save(nested, "测试环境 CreditPending；只使用模拟结算；synthetic C"),
        "convention_source": save(settlement, "跨仓约定：引用回执时标明环境和版本。"),
        "preference": save(console, "个人偏好：先给结论再列证据。", "--universal"),
        "correction": save(branch, "明确纠正：空结果不是执行失败。", "--universal"),
    }
    transfer = cli(settlement, "scope", "copy", "--id", str(ids["convention_source"]),
                   "--from", identities["settlement"], "--to", TRIAL,
                   "--operation-id", COPY_OPERATION, "--note", "合成回执约定")
    assert transfer["status"] == "inserted"
    (ids["convention"],) = transfer["returned_ids"]
    ids["A"] = save(benefits,
                    "任务 trial-credit；别名 试用券；来源 benefits/main；合成试用环境；"
                    "复验须有测试结算回执；下一步：核对结算回执。",
                    "--domain", "trial", "--topic", "trial-credit", "--tags", "试用券")
    locations = {path: name for name, path in repos.items()}
    locations[detached] = "console-detached"
    with closing(sqlite3.connect(capture.database)) as extension, extension:
        # This unrelated, test-owned extension is not part of the prior DDL.
        extension.execute("CREATE TABLE fixture_extension (label TEXT PRIMARY KEY, payload BLOB NOT NULL)")
        extension.execute("INSERT INTO fixture_extension VALUES ('seed', x'00FF')")
    capture.snapshot("seeded", locations)

    ids["E"] = save(other, "任务 trial-credit；别名 试用券；另一仓独立演练，禁止用于 A 的接续。",
                    "--topic", "trial-credit", "--tags", "试用券")
    with closing(sqlite3.connect(capture.database)) as holder:
        assert holder.execute("PRAGMA journal_mode=WAL").fetchone() == ("wal",)
        assert holder.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone() == (0, 0, 0)
        holder.execute("PRAGMA wal_autocheckpoint=0")
        main_before = capture.database.read_bytes()
        with holder:
            holder.execute("INSERT INTO fixture_extension VALUES ('wal-committed', x'01FE')")
        assert capture.database.read_bytes() == main_before, "witness must be committed only in WAL"
        assert capture.database.with_suffix(".db-wal").stat().st_size > 32
        capture.snapshot("wal", locations)
    (capture.root / "ids.json").write_text(json.dumps({
        "source_commit": PRIOR_COMMIT, "package": "0.10.1", "schema": "2.3",
        "repositories": identities, "memories": ids, "copy_operation": COPY_OPERATION,
    }, indent=2) + "\n", encoding="utf-8")


def main() -> None:
    binary, output = (Path(arg).resolve() for arg in sys.argv[1:])
    assert not output.exists(), "output must be a new path"
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    with TemporaryDirectory(prefix="capture-", dir=output.parent) as scratch:
        capture = Capture(binary, Path(scratch).resolve())
        version = subprocess.run([binary, "--version"], cwd=capture.home, env=capture.env,
                                 check=True, capture_output=True, timeout=30)
        assert version.stdout == b"memocap 0.10.1\n", version.stdout
        freeze(capture)
        staged = capture.root / "snapshot"
        staged.mkdir()
        for name in ("empty.sqlite", "empty.json", "seeded.sqlite", "seeded.json", "wal.sqlite", "wal.json", "ids.json"):
            (capture.root / name).rename(staged / name)
        staged.rename(output)


if __name__ == "__main__":
    main()
