//! Tests of the pure sandbox policy: what each grant opens, and that the
//! trampoline arguments survive the trip through the command line.

use super::*;

/// The policy of a plugin in `dir`, with folders that don't exist.
fn policy_of(
    dir: &Path,
    granted: &[Capability],
    program: &Path,
    path_var: Option<&OsStr>,
) -> SandboxPolicy {
    PluginSandbox {
        source: dir,
        data_dir: Path::new("/data/plugin"),
        root: Some(&ProjectRoot::new(Path::new("/work/project"))),
        granted,
        own_files: &OwnFiles::default(),
        program,
        path_var,
        home: Some(Path::new("/home/someone")),
    }
    .policy()
    .expect("a policy")
}

fn has(list: &[PathBuf], path: &str) -> bool {
    list.iter().any(|p| p == Path::new(path))
}

/// The arguments the editor writes are exactly what the trampoline reads
/// back, including the program's own arguments that look like options.
#[test]
fn args_round_trip() {
    let policy = SandboxPolicy {
        read: vec![PathBuf::from("/usr"), PathBuf::from("/a b")],
        write: vec![PathBuf::from("/data")],
        execute: vec![PathBuf::from("/usr/bin/sh")],
        listen_local: vec![PathBuf::from("/data")],
        site_filter: Some(PathBuf::from("/run/ruvi/filter.sock")),
        require_landlock: true,
        ..SandboxPolicy::default()
    };
    let mut args = policy.to_args();
    assert!(args.iter().any(|a| a == LISTEN_LOCAL_FLAG));
    args.extend(["prog", "--read", "x"].map(OsString::from));
    let parsed = SandboxPolicy::parse_args(args).expect("valid args");
    assert_eq!(parsed.policy, policy);
    assert_eq!(parsed.program, OsString::from("prog"));
    assert_eq!(parsed.args, ["--read", "x"].map(OsString::from).to_vec());
}

/// Malformed trampoline arguments are refused rather than run with a
/// weaker policy.
#[test]
fn bad_args_are_refused() {
    let parse = |args: &[&str]| SandboxPolicy::parse_args(args.iter().map(OsString::from));
    assert_eq!(
        parse(&["--read"]),
        Err(ArgsError::MissingPath("--read".into()))
    );
    assert_eq!(
        parse(&["--listen-local"]),
        Err(ArgsError::MissingPath("--listen-local".into()))
    );
    assert_eq!(
        parse(&["--site-filter"]),
        Err(ArgsError::MissingPath("--site-filter".into()))
    );
    assert_eq!(
        parse(&["--bogus", "--"]),
        Err(ArgsError::Unknown("--bogus".into()))
    );
    assert_eq!(parse(&["--read", "/usr"]), Err(ArgsError::NoProgram));
    assert_eq!(parse(&["--"]), Err(ArgsError::NoProgram));
}

/// Report and error lines parse back; other stderr lines are not reports.
#[test]
fn report_lines() {
    let report = SandboxReport { landlock_abi: 5 };
    assert_eq!(
        SandboxReport::parse_line(&format!("{}\n", report.to_line())),
        Some(ReportLine::Report(report))
    );
    assert_eq!(
        SandboxReport::parse_line(&error_line("boom")),
        Some(ReportLine::Error("boom".into()))
    );
    assert_eq!(SandboxReport::parse_line("hello"), None);
    assert_eq!(
        SandboxReport::parse_line("ruvi-sandbox: landlock-abi=x"),
        None
    );
}

/// The user hears about a missing sandbox. Without bubblewrap they also
/// hear what stays open: Unix sockets, UDP and (on old kernels) TCP, `.git` when it may write the project,
/// and the other worktrees' admin files with `git-write`. With bubblewrap
/// and Landlock nothing is left to say.
#[test]
fn report_warnings() {
    let closed = SandboxPolicy::default();
    let writes_project = SandboxPolicy {
        write: vec![PathBuf::from("/work/project")],
        protected: vec![PathBuf::from("/work/project/.git")],
        ..SandboxPolicy::default()
    };
    let writes_git = SandboxPolicy {
        write: vec![PathBuf::from("/work/project/.git/worktrees")],
        protected: vec![
            PathBuf::from("/work/project/.git"),
            PathBuf::from("/work/project/.git/worktrees/mine"),
        ],
        ..SandboxPolicy::default()
    };
    // `git-write` in a repository without other linked worktrees: Landlock
    // alone keeps everything but the data directories read-only.
    let writes_git_alone = SandboxPolicy {
        write: vec![PathBuf::from("/work/project/.git/worktrees")],
        protected: vec![PathBuf::from("/work/project/.git")],
        ..SandboxPolicy::default()
    };
    let none = SandboxReport { landlock_abi: 0 };
    let old = SandboxReport {
        landlock_abi: NETWORK_MIN_LANDLOCK_ABI - 1,
    };
    let new = SandboxReport {
        landlock_abi: NETWORK_MIN_LANDLOCK_ABI,
    };
    let text = |report: SandboxReport, policy: &SandboxPolicy, layered| {
        report.warning(policy, layered).unwrap_or_default()
    };
    assert!(text(none, &closed, false).contains("WITHOUT a sandbox"));
    assert!(text(none, &closed, true).contains("bubblewrap only"));
    assert!(text(old, &closed, false).contains("TCP"));
    assert!(text(old, &closed, false).contains("UDP"));
    assert!(!text(new, &closed, false).contains("TCP"));
    assert!(text(new, &closed, false).contains("Unix sockets"));
    assert!(text(new, &writes_project, false).contains(".git"));
    assert!(!text(new, &closed, false).contains(".git"));
    let git_warn = text(new, &writes_git, false);
    assert!(git_warn.contains(".git/worktrees"), "{git_warn}");
    assert!(git_warn.contains("Landlock"), "{git_warn}");
    assert!(!text(new, &writes_git_alone, false).contains(".git"));
    for policy in [&closed, &writes_project, &writes_git] {
        assert_eq!(old.warning(policy, true), None);
        assert_eq!(new.warning(policy, true), None);
    }
}

/// With no grants the plugin reads only system files and its own
/// directory, writes only its data directory, runs only itself (plus the
/// dynamic loader), and has no network and no project.
#[test]
fn no_grants_policy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let program = dir.path().join("bin");
    std::fs::write(&program, b"\x7fELF").expect("write");
    let policy = policy_of(dir.path(), &[], &program, None);
    assert_eq!(policy.site_filter, None);
    assert_eq!(policy.listen_local, [] as [PathBuf; 0]);
    assert!(has(&policy.read, "/usr"));
    assert!(policy.read.contains(&dir.path().to_path_buf()));
    assert!(!has(&policy.read, "/work/project"));
    assert!(!has(&policy.write, "/work/project"));
    assert!(has(&policy.write, "/data/plugin"));
    assert!(has(&policy.write, "/dev/null"));
    assert!(policy.execute.contains(&program));
    assert!(has(&policy.execute, "/usr/lib"));
    assert!(!has(&policy.execute, "/usr"), "system programs need `exec`");
    assert!(!has(&policy.read, "/home/someone/.cargo"));
}

/// `project-read` opens the project read-only; `project-write` opens it
/// for writing too.
#[test]
fn project_grants() {
    let program = Path::new("/nonexistent/prog");
    let src = Path::new("/src");
    let read = policy_of(src, &[Capability::ProjectRead], program, None);
    assert!(has(&read.read, "/work/project"));
    assert!(!has(&read.write, "/work/project"));
    assert_eq!(read.protected, [] as [std::path::PathBuf; 0]);
    let write = policy_of(src, &[Capability::ProjectWrite], program, None);
    assert!(has(&write.write, "/work/project"));
    assert!(has(&write.protected, "/work/project/.git"));
    let listen = policy_of(src, &[Capability::ListenLocal], program, None);
    assert_eq!(listen.listen_local, vec![PathBuf::from("/data/plugin")]);
    assert!(
        listen
            .to_args()
            .windows(2)
            .any(|w| w[0] == LISTEN_LOCAL_FLAG && w[1] == "/data/plugin")
    );
    assert!(!read.to_args().iter().any(|a| a == LISTEN_LOCAL_FLAG));
}

/// The bubblewrap world. `pairs` lists each bind as (option, path).
fn binds(args: &[OsString]) -> Vec<(String, String)> {
    args.windows(3)
        .filter(|w| w[0] == BWRAP_RO_BIND_TRY || w[0] == BWRAP_BIND_TRY)
        .map(|w| {
            assert_eq!(w[1], w[2], "a path is mounted where it is on the host");
            (
                w[0].to_string_lossy().into_owned(),
                w[1].to_string_lossy().into_owned(),
            )
        })
        .collect()
}

/// bubblewrap builds a world with only the policy's paths: new namespaces
/// (never the host's network), read paths read-only, write paths
/// read-write, `.git` read-only on top of a writable project, `/dev` and
/// `/proc` bubblewrap's own, and the trampoline visible so it can run.
#[test]
fn bubblewrap_world() {
    let policy = SandboxPolicy {
        read: vec![
            PathBuf::from("/usr"),
            PathBuf::from("/dev/urandom"),
            PathBuf::from("/proc/self"),
            // Inside a write path: already there, read-write.
            PathBuf::from("/work/project/target/bin"),
            // Inside a read path: already there.
            PathBuf::from("/usr/local/bin"),
        ],
        write: vec![PathBuf::from("/work/project"), PathBuf::from("/dev/null")],
        execute: vec![PathBuf::from("/usr/lib")],
        site_filter: Some(PathBuf::from("/run/ruvi/filter.sock")),
        protected: vec![PathBuf::from("/work/project/.git")],
        ..SandboxPolicy::default()
    };
    let args = policy.bubblewrap_args(Path::new("/opt/ruvi/bin/ruvi"));
    let has_arg = |a: &str| args.iter().any(|x| x == a);
    assert!(has_arg(BWRAP_UNSHARE_ALL));
    assert!(has_arg(BWRAP_DIE_WITH_PARENT));
    assert!(has_arg(BWRAP_NEW_SESSION));
    assert!(!has_arg("--share-net"), "never the host's network");
    assert_eq!(args.last(), Some(&OsString::from(PROGRAM_SEPARATOR)));
    let ro = BWRAP_RO_BIND_TRY.to_owned();
    let rw = BWRAP_BIND_TRY.to_owned();
    let found = binds(&args);
    let expected = [
        (ro.clone(), "/usr"),
        (rw.clone(), "/work/project"),
        (ro.clone(), "/work/project/.git"),
        (ro.clone(), "/opt/ruvi/bin/ruvi"),
        (ro.clone(), "/run/ruvi/filter.sock"),
    ];
    for (flag, path) in &expected {
        assert!(
            found.contains(&(flag.clone(), (*path).to_owned())),
            "missing {flag} {path} in {found:?}"
        );
    }
    assert_eq!(found.len(), expected.len(), "{found:?}");
    let depth = |p: &str| Path::new(p).components().count();
    let depths: Vec<usize> = found.iter().map(|(_, p)| depth(p)).collect();
    assert!(depths.is_sorted(), "parents before children: {found:?}");
}

/// The launcher puts bubblewrap in front of the trampoline only when it is
/// installed, and always ends with the program.
#[test]
fn launcher_command_line() {
    let policy = SandboxPolicy::default();
    let program = Path::new("/plugin/bin/main");
    let plain = SandboxLauncher {
        trampoline: PathBuf::from("/opt/ruvi"),
        ..SandboxLauncher::default()
    };
    let line = plain.command_line(&policy, program);
    assert_eq!(line[0], "/opt/ruvi");
    assert_eq!(line[1], SANDBOX_EXEC_FLAG);
    assert_eq!(line.last(), Some(&OsString::from("/plugin/bin/main")));
    let layered = SandboxLauncher {
        bubblewrap: Some(PathBuf::from("/usr/bin/bwrap")),
        ..plain
    };
    let line = layered.command_line(&policy, program);
    assert_eq!(line[0], "/usr/bin/bwrap");
    let separator = line
        .iter()
        .position(|a| a == PROGRAM_SEPARATOR)
        .expect("bubblewrap's `--`");
    assert_eq!(line[separator + 1], "/opt/ruvi");
    assert_eq!(line[separator + 2], SANDBOX_EXEC_FLAG);
    assert_eq!(line.last(), Some(&OsString::from("/plugin/bin/main")));
}

/// `exec` allows running system programs, everything on `$PATH` (only
/// absolute entries) and the Rust toolchains, so agents can build.
#[test]
fn exec_grant() {
    let path_var = OsString::from("/opt/tools/bin:relative/bin");
    let policy = policy_of(
        Path::new("/src"),
        &[Capability::Exec],
        Path::new("/nonexistent/prog"),
        Some(&path_var),
    );
    assert!(has(&policy.execute, "/usr"));
    assert!(has(&policy.execute, "/opt/tools/bin"));
    assert!(has(&policy.read, "/opt/tools/bin"));
    assert!(!has(&policy.execute, "relative/bin"));
    for dir in [".cargo/bin", ".cargo/registry", ".cargo/git", ".rustup"] {
        let dir = format!("/home/someone/{dir}");
        assert!(
            has(&policy.execute, &dir) && has(&policy.read, &dir),
            "{dir}"
        );
    }
}

/// `exec` does not open cargo's own settings, which can hold registry tokens.
#[test]
fn exec_grant_keeps_cargo_credentials_closed() {
    let policy = policy_of(
        Path::new("/src"),
        &[Capability::Exec],
        Path::new("/nonexistent/prog"),
        None,
    );
    for file in ["credentials.toml", "credentials", "config.toml", "config"] {
        let file = Path::new("/home/someone/.cargo").join(file);
        for list in [&policy.read, &policy.write, &policy.execute] {
            assert!(!list.iter().any(|p| file.starts_with(p)), "{file:?}");
        }
    }
}

/// A script plugin may run its interpreter, also through `/usr/bin/env`,
/// without the `exec` grant.
#[cfg(unix)]
#[test]
fn script_interpreter_is_runnable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("mkdir");
    let python = bin.join("python3");
    std::fs::write(&python, b"").expect("write");
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let script = dir.path().join("main.py");
    std::fs::write(&script, b"#!/usr/bin/env -S python3 -u\nprint()\n").expect("write");
    let path_var = bin.clone().into_os_string();
    let found = script_interpreters(&script, Some(&path_var));
    assert_eq!(found, vec![PathBuf::from("/usr/bin/env"), python]);
    let direct = dir.path().join("run.sh");
    std::fs::write(&direct, b"#!/bin/sh\n").expect("write");
    assert_eq!(
        script_interpreters(&direct, None),
        vec![PathBuf::from("/bin/sh")]
    );
    assert_eq!(
        script_interpreters(&dir.path().join("missing"), None),
        [] as [std::path::PathBuf; 0]
    );
}

/// A `#!` line opens single programs, never a directory of them.
#[cfg(unix)]
#[test]
fn script_interpreter_is_never_a_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("main.sh");
    for line in [
        "#!/usr/bin/env -S -C /usr sh",
        "#!/usr/bin/env /usr",
        "#!/usr",
    ] {
        std::fs::write(&script, line).expect("write");
        let found = script_interpreters(&script, Some(&OsString::from("/usr/bin")));
        assert!(found.iter().all(|p| p.is_file()), "{line}: {found:?}");
    }
}

/// Programs resolve like the OS resolves them.
#[cfg(unix)]
#[test]
fn find_program_rules() {
    let cwd = Path::new("/plugin");
    assert_eq!(
        find_program("bin/main", cwd, None),
        Some(PathBuf::from("/plugin/bin/main"))
    );
    assert_eq!(find_program("/x/y", cwd, None), Some(PathBuf::from("/x/y")));
    let path_var = OsString::from("/nonexistent:/bin:/usr/bin");
    assert!(find_program("sh", cwd, Some(&path_var)).is_some());
    assert_eq!(
        find_program("no-such-program-ruvi", cwd, Some(&path_var)),
        None
    );
}

/// Native Windows has no plugin sandbox, so decision 0006 asks for an
/// explicit opt-in: without it the plugin must not start, and the reason
/// names the setting, the plugin's exact table, and WSL.
#[test]
fn windows_refuses_an_unsandboxed_plugin_without_the_opt_in() {
    let refused = Unsandboxed::Windows
        .check(false, "ruvi-home")
        .expect_err("must refuse");
    assert!(refused.contains(ALLOW_UNSANDBOXED_KEY), "{refused}");
    assert!(refused.contains("[plugin.ruvi-home]"), "{refused}");
    assert!(!refused.contains("[plugin.<name>]"), "{refused}");
    assert!(refused.contains("WSL"), "{refused}");
}

/// With the opt-in, a Windows plugin starts, but the user is still warned
/// that it runs without a sandbox.
#[test]
fn windows_with_the_opt_in_starts_with_a_warning() {
    let warning = Unsandboxed::Windows
        .check(true, "ruvi-home")
        .expect("may start");
    assert!(warning.contains("WITHOUT a sandbox"), "{warning}");
    assert!(warning.contains("WSL"), "{warning}");
}

/// Other systems without the sandbox (macOS) need the same opt-in.
#[test]
fn other_systems_need_the_opt_in_too() {
    let refused = Unsandboxed::Other
        .check(false, "ruvi-home")
        .expect_err("must refuse");
    assert!(refused.contains(ALLOW_UNSANDBOXED_KEY), "{refused}");
    assert!(refused.contains("[plugin.ruvi-home]"), "{refused}");
    assert!(!refused.contains("[plugin.<name>]"), "{refused}");
    assert!(!refused.contains("WSL"), "{refused}");
    let warning = Unsandboxed::Other
        .check(true, "ruvi-home")
        .expect("may start");
    assert!(warning.contains("WITHOUT a sandbox"), "{warning}");
}

/// A Linux kernel without Landlock confines nothing by itself, so the
/// trampoline runs the program only when it does not require Landlock.
#[test]
fn a_kernel_without_landlock_is_refused_when_required() {
    let none = SandboxReport { landlock_abi: 0 };
    let some = SandboxReport { landlock_abi: 1 };
    let relaxed = SandboxPolicy::default();
    let strict = SandboxPolicy {
        require_landlock: true,
        plugin: Some("ruvi-home".to_owned()),
        ..SandboxPolicy::default()
    };
    let refused = none.check(&strict, "ruvi-home").expect_err("must refuse");
    assert!(refused.contains(ALLOW_UNSANDBOXED_KEY), "{refused}");
    assert!(refused.contains("[plugin.ruvi-home]"), "{refused}");
    assert!(!refused.contains("[plugin.<name>]"), "{refused}");
    assert!(refused.contains(BUBBLEWRAP_PROGRAM), "{refused}");
    assert_eq!(none.check(&relaxed, "ruvi-home"), Ok(none));
    assert_eq!(some.check(&strict, "ruvi-home"), Ok(some));

    // Round-trip `--plugin` through trampoline arguments.
    let mut args = strict.to_args();
    args.push(OsString::from("/bin/true"));
    let parsed = SandboxPolicy::parse_args(args).expect("valid args");
    assert_eq!(parsed.policy.plugin.as_deref(), Some("ruvi-home"));
}

/// `current` is `None` on Linux (it has the sandbox) and Windows only on
/// Windows.
#[test]
fn current_system_matches_the_build_target() {
    assert_eq!(Unsandboxed::current().is_none(), cfg!(target_os = "linux"));
    assert_eq!(
        Unsandboxed::current() == Some(Unsandboxed::Windows),
        cfg!(windows)
    );
}

/// Why: with anything less than bubblewrap a plugin has a way around the
/// site filter, and no setting may start it then (decision 0057).
#[test]
fn sites_need_bubblewrap() {
    let mut launcher = SandboxLauncher::default();
    let refused = refuse_sites(Some(&launcher), None).expect("must refuse");
    assert!(refused.contains("Install `bwrap`"), "{refused}");
    let refused = refuse_sites(None, Some(Unsandboxed::Windows)).expect("must refuse");
    assert!(refused.contains("WSL"), "{refused}");
    let refused = refuse_sites(None, Some(Unsandboxed::Other)).expect("must refuse");
    assert!(!refused.contains(ALLOW_UNSANDBOXED_KEY), "{refused}");
    launcher.bubblewrap = Some(PathBuf::from("/usr/bin/bwrap"));
    assert_eq!(refuse_sites(Some(&launcher), None), None);
}
