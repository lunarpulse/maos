//! The always-on boot helper: a real `maos serve` Host over a temp home (Story 22-8; lifted
//! into the library by Story 23-5, D-23-5-29 A, so the always-on scene and the A2A v1.0 witnesses
//! boot one and the same Host).
//!
//! [`Host`] writes a Host file that names Mira and Nash plus whatever `tail` the caller appends
//! (`[[host.a2a_peers]]`, `[host.a2a]`, ...), runs `maos init`, and spawns `maos serve --config`
//! under a world of its own: `HOME`, `MAOS_HOME` and `XDG_DATA_HOME` live in the Host's temp
//! directory, `MAOS_INFERENCE_MODE` and `MAOS_OPERATOR_HTTP_BIND` are removed, replay is strict,
//! notifications are off. `maosctl` runs under the same world, so it discovers the Host's
//! operator door from `<home>/control.json` exactly as an operator would.
//!
//! The helper owns no assertion. It opens no database itself (the audit store is reached through
//! [`Host::journal_path`], so the library needs no SQLite dependency), and it never reads a
//! secret: the door's bearer stays in `control.json` for the test that needs it.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::Duration;

/// How long [`Host::await_cast`] waits for the cast to come up `Running`.
pub const WAIT: Duration = Duration::from_secs(90);

/// The two executables a Host runs, resolved by the calling test from its target directory.
#[derive(Debug, Clone)]
pub struct Binaries {
    /// `maos` (the Host: `init`, `serve`).
    pub maos: PathBuf,
    /// `maosctl` (the operator's client).
    pub maosctl: PathBuf,
}

/// The repository root (this crate sits two levels below it).
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// `stdout` and `stderr` of `output` as one diagnostic string.
pub fn text(output: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// One real `maos serve` Host in a private temp directory, removed on drop.
pub struct Host {
    /// The Host's whole world: `HOME`, the Host file and `serve.stderr` live here.
    pub dir: PathBuf,
    /// `MAOS_HOME`: the data root (audit store, `control.json`, `a2a/` card key).
    pub home: PathBuf,
    /// The Host file `maos serve --config` reads.
    pub config: PathBuf,
    binaries: Binaries,
    cassette: PathBuf,
    /// Whether every process starts from an empty environment ([`Host::new_isolated`]).
    isolated: bool,
    /// Variables only `maos serve` receives ([`Host::set_boot_env`]).
    boot_env: Vec<(String, String)>,
    child: Option<Child>,
}

impl Host {
    /// A Host over Mira and Nash, `tail` appended to its Host file, `cassette` replayed strictly.
    ///
    /// Runs `maos init` (so the operator door's `control.json` exists) but does not boot. Every
    /// process inherits the caller's environment, less the two variables the Host file owns.
    pub fn new(binaries: Binaries, cassette: PathBuf, tail: &str) -> Self {
        Self::build(binaries, cassette, tail, false)
    }

    /// As [`Host::new`], but every process of the Host's world (`init`, `serve`, `maosctl` and
    /// the processes of [`Host::command`]) starts from an EMPTY environment: `PATH`, the
    /// Host's `HOME`/`MAOS_HOME`/`XDG_DATA_HOME`, `MAOS_SECRETS_BACKEND=env`,
    /// `MAOS_OLLAMA_URL=skip` and notifications off, nothing ambient. The exit session of
    /// Story 23-5 runs several `maos` surfaces over this one home and needs no stray `MAOS_*`
    /// variable of the developer's shell to change its answers.
    pub fn new_isolated(binaries: Binaries, cassette: PathBuf, tail: &str) -> Self {
        Self::build(binaries, cassette, tail, true)
    }

    fn build(binaries: Binaries, cassette: PathBuf, tail: &str, isolated: bool) -> Self {
        // A directory no earlier run left behind: the process id and a counter, never a clock.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = loop {
            let candidate = std::env::temp_dir().join(format!(
                "maos-j5-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            match std::fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("the Host's directory {}: {e}", candidate.display()),
            }
        };
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let config = dir.join("host.toml");
        let host = Self {
            dir,
            home,
            config,
            binaries,
            cassette,
            isolated,
            boot_env: Vec::new(),
            child: None,
        };
        let init = host
            .command(&host.binaries.maos)
            .arg("init")
            .output()
            .unwrap();
        assert!(init.status.success(), "init: {}", text(&init));
        host.write_config(tail);
        host
    }

    /// Set `name=value` in the environment of every later [`Host::boot`] (the Host process
    /// only: a value a witness plants where the Host could leak it).
    pub fn set_boot_env(&mut self, name: &str, value: &str) {
        self.boot_env.push((name.to_owned(), value.to_owned()));
    }

    /// Rewrite the Host file: the two standing `[[host.spirits]]`, then `tail`.
    pub fn write_config(&self, tail: &str) {
        self.write_config_with("", tail);
    }

    /// As [`Host::write_config`], with `host_keys` (full `key = value` lines) added to `[host]`.
    pub fn write_config_with(&self, host_keys: &str, tail: &str) {
        self.write_config_at(host_keys, None, tail);
    }

    /// As [`Host::write_config_with`], with Mira's manifest read from `mira_manifest` instead
    /// of the repository's `spirits/mira/manifest.toml` (a copy at a path a witness planted).
    pub fn write_config_at(&self, host_keys: &str, mira_manifest: Option<&Path>, tail: &str) {
        let root = workspace_root().canonicalize().unwrap();
        let mira = mira_manifest
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.join("spirits/mira/manifest.toml"));
        std::fs::write(
            &self.config,
            format!(
                "[host]\nhome = '{home}'\ninference_mode = 'replay'\n{host_keys}\n\
                 [[host.spirits]]\nmanifest = '{mira}'\n\n\
                 [[host.spirits]]\nmanifest = '{root}/spirits/nash/manifest.toml'\n\n{tail}",
                home = self.home.display(),
                mira = mira.display(),
                root = root.display(),
            ),
        )
        .unwrap();
    }

    /// A command for `program` under the Host's world.
    pub fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        if self.isolated {
            command
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("MAOS_SECRETS_BACKEND", "env")
                .env("MAOS_OLLAMA_URL", "skip");
        }
        command
            .env("HOME", &self.dir)
            .env("MAOS_HOME", &self.home)
            .env("XDG_DATA_HOME", self.dir.join("xdg"))
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../maos-bin/tests/fixtures/operator-permit-all.cedar"
                ),
            )
            .env_remove("MAOS_INFERENCE_MODE")
            .env_remove("MAOS_OPERATOR_HTTP_BIND")
            .current_dir(workspace_root());
        command
    }

    /// Everything `maos serve` wrote to stderr so far (across boots).
    pub fn stderr(&self) -> String {
        std::fs::read_to_string(self.dir.join("serve.stderr")).unwrap_or_default()
    }

    /// Run `maosctl args` against this Host.
    pub fn ctl(&self, args: &[&str]) -> Output {
        self.command(&self.binaries.maosctl)
            .args(args)
            .output()
            .unwrap()
    }

    /// Spawn `maos serve --config <host file>`, stderr appended to `serve.stderr`.
    pub fn boot(&mut self) {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("serve.stderr"))
            .unwrap();
        let mut serve = self.command(&self.binaries.maos);
        serve
            .args(["serve", "--config"])
            .arg(&self.config)
            .env("MAOS_REPLAY_CASSETTE", &self.cassette)
            .env("MAOS_REPLAY_STRICT", "1")
            .envs(self.boot_env.iter().map(|(k, v)| (k, v)))
            .stdout(Stdio::null())
            .stderr(log);
        self.child = Some(serve.spawn().expect("spawn maos serve"));
    }

    /// The running `maos serve` process id.
    pub fn pid(&self) -> u32 {
        self.child.as_ref().expect("a running host").id()
    }

    /// The exit status of `maos serve` if it has already exited (it is reaped), else `None`.
    pub fn exited(&mut self) -> Option<ExitStatus> {
        self.child
            .as_mut()
            .and_then(|c| c.try_wait().ok().flatten())
    }

    /// `maosctl agents`, read by id and state only: `(id, state)` per line.
    pub fn agents(&self) -> Vec<(String, String)> {
        let out = self.ctl(&["agents"]);
        if !out.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|line| {
                let mut fields = line.split('\t');
                (
                    fields.next().unwrap_or_default().to_owned(),
                    fields.nth(1).unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    /// Wait (bounded by [`WAIT`]) until both cast members are `Running`; returns them sorted.
    pub fn await_cast(&mut self) -> Vec<(String, String)> {
        let mut exited = None;
        let mut last = Vec::new();
        let this = &mut *self;
        let ready = crate::wait_until(WAIT.as_secs(), "the cast never came up Running", || {
            if let Some(status) = this
                .child
                .as_mut()
                .and_then(|c| c.try_wait().ok().flatten())
            {
                exited = Some(status);
                return true;
            }
            let mut agents = this.agents();
            agents.sort();
            let up = agents.len() == 2 && agents.iter().all(|(_, state)| state == "Running");
            last = agents;
            up
        });
        assert!(
            exited.is_none(),
            "maos serve exited early: {exited:?}\n{}",
            self.stderr()
        );
        assert!(
            ready,
            "the cast never came up Running: {last:?}\n{}",
            self.stderr()
        );
        last
    }

    /// The kernel pid of cast member `id`, read from `maosctl agents`.
    pub fn pid_of(&self, id: &str) -> i64 {
        let out = self.ctl(&["agents"]);
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|line| {
                let mut fields = line.split('\t');
                (fields.next() == Some(id))
                    .then(|| fields.next().and_then(|pid| pid.parse().ok()))
                    .flatten()
            })
            .unwrap_or_else(|| panic!("no pid for {id}: {}", text(&out)))
    }

    /// SIGTERM `maos serve` and wait for it.
    pub fn stop(&mut self) {
        let mut child = self.child.take().expect("a running host");
        Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .unwrap();
        let _ = child.wait();
    }

    /// SIGKILL `maos serve`: nothing it held in memory is written.
    pub fn kill(&mut self) {
        let mut child = self.child.take().expect("a running host");
        child.kill().unwrap();
        let _ = child.wait();
    }

    /// The Transparency Log's SQLite file; open it read-only.
    pub fn journal_path(&self) -> PathBuf {
        self.home.join("audit/transparency.sqlite")
    }

    /// `maosctl ask mira <text> --wait`: `(exit code, the printed JSON or null)`.
    pub fn ask_waited(&self, text_of_task: &str) -> (Option<i32>, serde_json::Value) {
        let out = self.ctl(&["ask", "mira", text_of_task, "--wait"]);
        let shown = serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null); // xtask-serde-allow: non-JSON output maps to null
        (out.status.code(), shown)
    }

    /// `maosctl task show <id>`, which must succeed and print JSON.
    pub fn show(&self, id: &str) -> serde_json::Value {
        let out = self.ctl(&["task", "show", id]);
        assert!(out.status.success(), "task show {id}: {}", text(&out));
        serde_json::from_slice(&out.stdout).expect("task show prints JSON") // xtask-serde-allow: test asserts the CLI contract
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("--- maos serve stderr ---\n{}", self.stderr());
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
