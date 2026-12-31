//! What Cargo can build in a project, and building it for the debugger.
//!
//! Both run code of the project, such as its `build.rs`: the caller checks
//! first that the user trusts the folder.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use ruvi_core::path_util::find_program_in_path;
use ruvi_protocols::lsp::sync::Waker;
use serde::Deserialize;

use super::test_at::TestAt;

const CARGO: &str = "cargo";
const MANIFEST: &str = "Cargo.toml";
/// Tests run one at a time, or a step could jump from one to another, and
/// print as they go.
const TEST_ARGUMENTS: [&str; 2] = ["--test-threads=1", "--nocapture"];
/// After the name of a test, to run it alone, also when it has `#[ignore]`.
const ONE_TEST: [&str; 2] = ["--exact", "--include-ignored"];

/// What kind of program a target is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Program,
    Tests,
    Example,
}

impl Kind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Tests => "tests",
            Self::Example => "example",
        }
    }
}

/// Something of the project that can run under the debugger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    /// The option of Cargo that chooses it, such as `--bin demo`.
    choice: Vec<String>,
    /// The package's `Cargo.toml`.
    manifest: PathBuf,
    /// Its main file.
    source: PathBuf,
    /// The full name of its only test to run.
    test: Option<String>,
}

/// What `cargo metadata` tells of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Project {
    /// The folder of the workspace.
    pub(crate) root: PathBuf,
    pub(crate) targets: Vec<Target>,
}

/// The nearest folder with a `Cargo.toml` over `path`.
pub(crate) fn package_dir(path: &Path) -> Option<&Path> {
    path.ancestors().find(|dir| dir.join(MANIFEST).is_file())
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_root: PathBuf,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    manifest_path: PathBuf,
    targets: Vec<CargoTarget>,
}

#[derive(Deserialize)]
struct CargoTarget {
    name: String,
    kind: Vec<String>,
    src_path: PathBuf,
    /// Whether `cargo test` runs it.
    #[serde(default)]
    test: bool,
}

impl CargoTarget {
    fn is(&self, kind: &str) -> bool {
        self.kind.iter().any(|k| k == kind)
    }

    /// Whether it is the package's library, of any type.
    fn is_library(&self) -> bool {
        let others = ["bin", "example", "test", "bench", "custom-build"];
        !others.iter().any(|kind| self.is(kind))
    }
}

/// The targets of one package.
fn package_targets(package: &Package) -> Vec<Target> {
    let has_library = package.targets.iter().any(CargoTarget::is_library);
    let mut found = Vec::new();
    for target in &package.targets {
        let mut add = |name: String, kind, choice: &[&str]| {
            found.push(Target {
                name,
                kind,
                choice: choice.iter().map(|&word| word.to_owned()).collect(),
                manifest: package.manifest_path.clone(),
                source: target.src_path.clone(),
                test: None,
            });
        };
        let name = target.name.as_str();
        if target.is("bin") {
            add(name.to_owned(), Kind::Program, &["--bin", name]);
            if target.test {
                // The library's tests have the package's name.
                let of = if has_library { " program" } else { "" };
                let tests = format!("{name}{of} tests");
                add(tests, Kind::Tests, &["--bin", name]);
            }
        } else if target.is("example") {
            add(
                format!("examples/{name}"),
                Kind::Example,
                &["--example", name],
            );
        } else if target.is("test") {
            add(format!("tests/{name}"), Kind::Tests, &["--test", name]);
        } else if target.is_library() && target.test {
            add(format!("{} tests", package.name), Kind::Tests, &["--lib"]);
        }
    }
    found
}

/// Reads the answer of `cargo metadata --no-deps`.
fn read_metadata(json: &[u8]) -> Result<Project, String> {
    let metadata: Metadata = serde_json::from_slice(json).map_err(|err| err.to_string())?;
    let mut targets: Vec<Target> = metadata.packages.iter().flat_map(package_targets).collect();
    targets.sort_by_key(|target| target.kind);
    Ok(Project {
        root: metadata.workspace_root,
        targets,
    })
}

impl Project {
    /// Puts first what belongs to the open `file`: its own target, then the
    /// others of its package.
    fn near(&mut self, file: &Path) {
        let package = package_dir(file).map(|dir| dir.join(MANIFEST));
        self.targets.sort_by_key(|target| {
            let own = target.source == file;
            let near = Some(&target.manifest) == package.as_ref();
            (!own, !near)
        });
    }

    /// Puts the test at the cursor first, when one of the targets has it.
    fn add_test(&mut self, test: &TestAt) {
        let mut tests = self.targets.iter().filter(|t| t.kind == Kind::Tests);
        let found =
            tests.find_map(|target| Some((target, test.name_in(&self.root, &target.source)?)));
        if let Some((target, name)) = found {
            let target = Target {
                name: test.name().to_owned(),
                test: Some(name),
                ..target.clone()
            };
            self.targets.insert(0, target);
        }
    }
}

impl Target {
    #[cfg(test)]
    pub(crate) fn for_test(name: &str, kind: Kind) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            choice: Vec::new(),
            manifest: PathBuf::new(),
            source: PathBuf::new(),
            test: None,
        }
    }

    pub(crate) const fn is_one_test(&self) -> bool {
        self.test.is_some()
    }

    /// What it is, in a word or two.
    pub(crate) const fn label(&self) -> &'static str {
        match self.test {
            Some(_) => "this test",
            None => self.kind.label(),
        }
    }

    /// What it runs with.
    pub(crate) fn arguments(&self) -> Vec<String> {
        let one = self.test.iter().map(String::as_str);
        let one = one.chain(self.test.iter().flat_map(|_| ONE_TEST));
        let tests = TEST_ARGUMENTS.into_iter();
        let all = one.chain(tests.filter(|_| self.kind == Kind::Tests));
        all.map(str::to_owned).collect()
    }

    fn build_arguments(&self) -> Vec<String> {
        let command: &[&str] = if self.kind == Kind::Tests {
            &["test", "--no-run"]
        } else {
            &["build"]
        };
        // Errors come as text, and the rest as JSON.
        let format = "--message-format=json-render-diagnostics";
        let mut arguments: Vec<String> = command.iter().map(|&word| word.to_owned()).collect();
        arguments.extend([format.to_owned(), "--manifest-path".to_owned()]);
        arguments.push(self.manifest.to_string_lossy().into_owned());
        arguments.extend(self.choice.iter().cloned());
        arguments
    }

    /// The folder it runs in, as with `cargo run` and `cargo test`.
    pub(crate) fn working_dir(&self, root: &Path) -> PathBuf {
        match self.manifest.parent() {
            Some(package) if self.kind == Kind::Tests => package.to_owned(),
            _ => root.to_owned(),
        }
    }

    /// The program `line` of Cargo's JSON says it made, if it is this one.
    /// Building a test can also make the package's programs.
    fn made(&self, line: &str) -> Option<PathBuf> {
        #[derive(Deserialize)]
        struct Artifact {
            target: CargoTarget,
            profile: Profile,
            executable: Option<PathBuf>,
        }
        #[derive(Deserialize)]
        struct Profile {
            test: bool,
        }
        let made: Artifact = serde_json::from_str(line).ok()?;
        let same =
            made.target.src_path == self.source && made.profile.test == (self.kind == Kind::Tests);
        made.executable.filter(|_| same)
    }
}

/// What a [`Job`] reports.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum JobNews {
    /// The answer to [`Job::look`].
    Found(Project),
    /// A line for the user.
    Line(String),
    /// The program [`Job::build`] made.
    Built(PathBuf),
    /// Cargo failed; its lines say why.
    Failed(String),
}

/// Cargo at work. Dropping it ends Cargo and what Cargo started.
#[derive(Debug)]
pub(crate) struct Job {
    child: Arc<Mutex<Child>>,
    news: Receiver<JobNews>,
}

impl Drop for Job {
    fn drop(&mut self) {
        // The job's thread holds it only while Cargo ends by itself.
        if let Ok(mut child) = self.child.try_lock()
            && let Ok(None) = child.try_wait()
        {
            end_group(&mut child);
        }
    }
}

/// Kills `child`, which leads its process group, and the group.
fn end_group(child: &mut Child) {
    #[cfg(unix)]
    if let Some(group) = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Where a job's news go.
#[derive(Clone)]
struct Teller {
    news: Sender<JobNews>,
    wake: Waker,
}

impl Teller {
    fn tell(&self, news: JobNews) {
        // The editor dropped the job.
        let _ = self.news.send(news);
        (self.wake)();
    }
}

impl Job {
    /// Asks Cargo what the project of `dir` can run. What belongs to the
    /// open `file` comes first, and before it the test at the cursor.
    ///
    /// # Errors
    /// Why Cargo didn't start.
    pub(crate) fn look(
        dir: &Path,
        file: Option<PathBuf>,
        test: Option<TestAt>,
        wake: Waker,
    ) -> Result<Self, String> {
        let arguments = ["metadata", "--no-deps", "--format-version", "1"];
        let arguments = arguments.map(str::to_owned);
        Self::start(dir, &arguments, wake, move |stdout| {
            let mut json = Vec::new();
            stdout
                .read_to_end(&mut json)
                .map_err(|err| err.to_string())?;
            let mut project = read_metadata(&json)?;
            if let Some(file) = file {
                project.near(&file);
            }
            if let Some(test) = test {
                project.add_test(&test);
            }
            Ok(JobNews::Found(project))
        })
    }

    /// Builds `target` in the project at `root`.
    ///
    /// # Errors
    /// Why Cargo didn't start.
    pub(crate) fn build(root: &Path, target: &Target, wake: Waker) -> Result<Self, String> {
        let (arguments, target) = (target.build_arguments(), target.clone());
        Self::start(root, &arguments, wake, move |stdout| {
            let mut program = None;
            for line in stdout.lines() {
                let line = line.map_err(|err| err.to_string())?;
                program = target.made(&line).or(program);
            }
            let program = program.ok_or_else(|| format!("Cargo made no {}", target.name))?;
            Ok(JobNews::Built(program))
        })
    }

    fn start(
        dir: &Path,
        arguments: &[String],
        wake: Waker,
        read: impl FnOnce(&mut dyn BufRead) -> Result<JobNews, String> + Send + 'static,
    ) -> Result<Self, String> {
        let path = std::env::var_os("PATH");
        let program = find_program_in_path(CARGO, &[], path.as_deref());
        let program = program.ok_or("cargo was not found in $PATH")?;
        let mut command = Command::new(program);
        command
            .args(arguments)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|err| format!("cargo: {err}"))?;
        let pipes = (child.stdout.take(), child.stderr.take());
        let (Some(stdout), Some(stderr)) = pipes else {
            return Err("cargo has no output".to_owned());
        };
        let child = Arc::new(Mutex::new(child));
        let (sender, news) = channel();
        let tell = Teller { news: sender, wake };
        let lines = tell.clone();
        let errors = std::thread::spawn(move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                lines.tell(JobNews::Line(line.trim_end().to_owned()));
            }
        });
        let running = Arc::clone(&child);
        std::thread::spawn(move || {
            let read = read(&mut BufReader::new(stdout));
            // Every line comes before the end.
            let _ = errors.join();
            let mut child = running.lock().unwrap_or_else(PoisonError::into_inner);
            let status = child.wait();
            drop(child);
            tell.tell(match status {
                Ok(status) if status.success() => read.unwrap_or_else(JobNews::Failed),
                Ok(_) => JobNews::Failed("Cargo failed".to_owned()),
                Err(err) => JobNews::Failed(err.to_string()),
            });
        });
        Ok(Self { child, news })
    }

    /// The next news, if there are any.
    pub(crate) fn try_news(&self) -> Option<JobNews> {
        self.news.try_recv().ok()
    }
}

#[cfg(test)]
#[path = "cargo_tests.rs"]
mod tests;
