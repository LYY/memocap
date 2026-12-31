use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    rc::Rc,
};
use tempfile::TempDir;

pub const ALIAS: &str = "试用券";
pub const NEXT_STEP: &str = "核对结算回执";
pub const TRIAL: &str = "domain:trial";

pub struct Fixture {
    pub repos: Rc<Repositories>,
    pub database: PathBuf,
    home: TempDir,
}

pub struct Repositories {
    pub console: PathBuf,
    pub benefits: PathBuf,
    pub settlement: PathBuf,
    pub other: PathBuf,
    pub branch: PathBuf,
    pub detached_nested: PathBuf,
    pub marker: String,
    _root: TempDir,
}

pub struct SeedIds {
    pub b: i64,
    pub c: i64,
    pub d: i64,
    pub convention: i64,
    pub preference: i64,
    pub correction: i64,
}

impl Fixture {
    fn empty(repos: Rc<Repositories>) -> Self {
        let home = tempfile::Builder::new()
            .prefix("v010-home-")
            .tempdir()
            .unwrap();
        let database = home.path().join("core.db");
        Self {
            repos,
            database,
            home,
        }
    }

    /// Initializes B/C/D and the convention, preference and correction, but not A or E.
    pub fn pre_save() -> (Self, SeedIds) {
        let f = Self::empty(Rc::new(Repositories::new()));
        let r = &f.repos;
        f.json(
            &r.benefits,
            &["scope", "domain", "create", "trial", "--json"],
            true,
        );
        for cwd in [&r.console, &r.benefits, &r.settlement] {
            f.json(cwd, &["scope", "domain", "attach", "trial", "--json"], true);
        }
        let ids = SeedIds {
            d: f.remember(&r.benefits, &format!("旧流程，未复验 CreditPending；样本 {}", r.marker), &[]),
            b: f.remember(&r.benefits, &format!("生产 CreditPending；以正式结算回执为证；样本 {}", r.marker), &[]),
            c: f.remember(&r.console, &format!("测试环境 CreditPending；使用模拟结算；样本 {}", r.marker), &[]),
            convention: f.remember(&r.settlement, &format!("跨仓约定：引用 console、benefits、settlement 的回执时同时标明环境和版本。样本 {}", r.marker), &["--domain", "trial", "--topic", "receipt-convention"]),
            preference: f.remember(&r.console, &format!("个人偏好：先给结论再列证据。样本 {}", r.marker), &["--universal", "--topic", "personal-preference"]),
            correction: f.remember(&r.console, &format!("明确纠正：空结果不是执行失败。样本 {}", r.marker), &["--universal", "--topic", "explicit-correction"]),
        };
        (f, ids)
    }

    /// Snapshot after the host write exits; preserves the committed A's original ID and body.
    pub fn copy_with_task(&self) -> Self {
        let copy = Self::empty(Rc::clone(&self.repos));
        Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap()
            .execute("VACUUM INTO ?1", [copy.database.to_str().unwrap()])
            .unwrap();
        copy
    }

    /// Take a second snapshot from the same committed source, then add E only to this copy.
    pub fn copy_with_conflict(&self) -> (Self, i64) {
        let copy = self.copy_with_task();
        let e = copy.remember(
            &copy.repos.other,
            &format!(
                "{ALIAS}；另一仓的独立任务，不适用于 trial-credit；标记 {}",
                copy.home.path().file_name().unwrap().to_str().unwrap()
            ),
            &["--topic", "other-credit"],
        );
        (copy, e)
    }

    pub fn command(&self, cwd: &Path) -> Command {
        assert_eq!(self.database.parent(), Some(self.home.path()));
        assert!(!self.database.is_symlink());
        let mut command = isolated(env!("CARGO_BIN_EXE_memocap"), self.home.path());
        command
            .current_dir(cwd)
            .env("MEMOCAP_DB", &self.database)
            .env("MEMOCAP_HOME", self.home.path());
        command
    }

    pub fn input(&self, cwd: &Path, args: &[&str], input: &Value) -> Output {
        let mut child = self
            .command(cwd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), input).unwrap();
        child.wait_with_output().unwrap()
    }

    pub fn json(&self, cwd: &Path, args: &[&str], success: bool) -> Value {
        let output = self.command(cwd).args(args).output().unwrap();
        assert_eq!(
            output.status.success(),
            success,
            "{args:?}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "{args:?}: {error}: {}",
                String::from_utf8_lossy(&output.stdout)
            )
        })
    }

    fn remember(&self, cwd: &Path, body: &str, options: &[&str]) -> i64 {
        let mut args = vec!["remember", body, "--json"];
        args.extend_from_slice(options);
        let receipt = self.json(cwd, &args, true);
        assert_eq!(receipt["status"], "inserted", "{receipt}");
        receipt["returned_ids"][0].as_i64().unwrap()
    }
}

impl Repositories {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("v010-repos-")
            .tempdir()
            .unwrap();
        let path = root.path();
        let init = |owner: &str, project: &str| {
            let repo = path.join(project);
            fs::create_dir(&repo).unwrap();
            git(path, &repo, &["init", "--template=", "-b", "main"]);
            git(
                path,
                &repo,
                &[
                    "remote",
                    "add",
                    "origin",
                    &format!("https://example.invalid/{owner}/{project}.git"),
                ],
            );
            repo
        };
        let console = init("engineering", "console");
        let benefits = init("engineering", "benefits");
        let settlement = init("engineering", "settlement");
        let other = init("unrelated", "other");
        git(
            path,
            &console,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "synthetic root",
            ],
        );
        let branch = path.join("console-branch");
        git(
            path,
            &console,
            &[
                "worktree",
                "add",
                "-b",
                "trial-work",
                branch.to_str().unwrap(),
            ],
        );
        let detached = path.join("console-detached");
        git(
            path,
            &console,
            &[
                "worktree",
                "add",
                "--detach",
                detached.to_str().unwrap(),
                "HEAD",
            ],
        );
        let detached_nested = detached.join("src/components");
        fs::create_dir_all(&detached_nested).unwrap();
        let marker = path.file_name().unwrap().to_str().unwrap().to_owned();
        println!("fixture repo root: {}", path.display());
        Self {
            console,
            benefits,
            settlement,
            other,
            branch,
            detached_nested,
            marker,
            _root: root,
        }
    }

    pub fn task_body(&self) -> String {
        format!("任务 trial-credit；别名 {ALIAS}；来源 benefits/main；环境 synthetic v0.10.0；证据条件：复验须有测试结算回执；下一步：{NEXT_STEP}；标记 {}", self.marker)
    }
}

fn isolated(program: &str, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("HOME", home)
        .env("MEMOCAP_DATA_DIR", home.join("data"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_RUNTIME_DIR", home.join("runtime"))
        .env("GIT_CONFIG_NOSYSTEM", "1");
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    command
}

fn git(home: &Path, cwd: &Path, args: &[&str]) {
    let output = isolated("git", home)
        .current_dir(cwd)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
