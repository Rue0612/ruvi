//! Tests of the pure sandbox policy: what each grant opens, and that the
//! trampoline arguments survive the trip through the command line.

use super::*;

fn plugin<'a>(
    dir: &'a Path,
    granted: &'a [Capability],
    program: &'a Path,
    path_var: Option<&'a OsStr>,
) -> PluginSandbox<'a> {
    PluginSandbox {
        source: dir,
        data_dir: Path::new("/data/plugin"),
        root: Some(Path::new("/work/project")),
        granted,
        program,
        path_var,
        home: Some(Path::new("/home/someone")),
    }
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
        network: true,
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
/// hear what stays open: Unix sockets always, UDP and (on old kernels) TCP
/// when the plugin has no `network`, and `.git` when it may write the
/// project. With bubblewrap and Landlock nothing is left to say.
#[test]
fn report_warnings() {
    let closed = SandboxPolicy::default();
    let open = SandboxPolicy {
        network: true,
        ..SandboxPolicy::default()
    };
    let writes_project = SandboxPolicy {
        protected: vec![PathBuf::from("/work/project/.git")],
        ..SandboxPolicy::default()
    };
    let writes_git = SandboxPolicy {
        protected: vec![PathBuf::from("/work/project/.git/config")],
        protected_empty_dirs: vec![PathBuf::from("/work/project/.git/hooks")],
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
    assert!(text(none, &open, false).contains("WITHOUT a sandbox"));
    assert!(text(none, &open, true).contains("bubblewrap only"));
    assert!(text(old, &closed, false).contains("TCP"));
    assert!(text(old, &closed, false).contains("UDP"));
    assert!(!text(old, &open, false).contains("UDP"));
    assert!(!text(new, &closed, false).contains("TCP"));
    assert!(text(new, &open, false).contains("Unix sockets"));
    assert!(text(new, &writes_project, false).contains(".git"));
    assert!(!text(new, &closed, false).contains(".git"));
    let git_warn = text(new, &writes_git, false);
    assert!(git_warn.contains(".git/hooks"), "{git_warn}");
    assert!(git_warn.contains(".git/config"), "{git_warn}");
    assert!(git_warn.contains("Landlock"), "{git_warn}");
    for policy in [&closed, &open, &writes_project, &writes_git] {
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
    let policy = plugin(dir.path(), &[], &program, None).policy();
    assert!(!policy.network);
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
/// for writing too; `network` lifts the TCP block.
#[test]
fn project_and_network_grants() {
    let program = Path::new("/nonexistent/prog");
    let src = Path::new("/src");
    let read = plugin(src, &[Capability::ProjectRead], program, None).policy();
    assert!(has(&read.read, "/work/project"));
    assert!(!has(&read.write, "/work/project"));
    assert_eq!(read.protected, [] as [std::path::PathBuf; 0]);
    let write = plugin(src, &[Capability::ProjectWrite], program, None).policy();
    assert!(has(&write.write, "/work/project"));
    assert!(has(&write.protected, "/work/project/.git"));
    let net = plugin(src, &[Capability::Network], program, None).policy();
    assert!(net.network);
    let listen = plugin(src, &[Capability::ListenLocal], program, None).policy();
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
/// (network only with the grant), read paths read-only, write paths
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
        network: false,
        protected: vec![PathBuf::from("/work/project/.git")],
        ..SandboxPolicy::default()
    };
    let args = policy.bubblewrap_args(Path::new("/opt/ruvi/bin/ruvi"));
    let has_arg = |a: &str| args.iter().any(|x| x == a);
    assert!(has_arg(BWRAP_UNSHARE_ALL));
    assert!(has_arg(BWRAP_DIE_WITH_PARENT));
    assert!(has_arg(BWRAP_NEW_SESSION));
    assert!(!has_arg(BWRAP_SHARE_NET), "no network without the grant");
    assert_eq!(args.last(), Some(&OsString::from(PROGRAM_SEPARATOR)));
    let ro = BWRAP_RO_BIND_TRY.to_owned();
    let rw = BWRAP_BIND_TRY.to_owned();
    let found = binds(&args);
    let expected = [
        (ro.clone(), "/usr"),
        (rw.clone(), "/work/project"),
        (ro.clone(), "/work/project/.git"),
        (ro.clone(), "/opt/ruvi/bin/ruvi"),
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
    let net = SandboxPolicy {
        network: true,
        ..policy
    };
    let net_args = net.bubblewrap_args(Path::new("/opt/ruvi/bin/ruvi"));
    assert!(net_args.iter().any(|x| x == BWRAP_SHARE_NET));
}

/// The launcher puts bubblewrap in front of the trampoline only when it is
/// installed, and always ends with the program.
#[test]
fn launcher_command_line() {
    let policy = SandboxPolicy::default();
    let program = Path::new("/plugin/bin/main");
    let plain = SandboxLauncher {
        trampoline: PathBuf::from("/opt/ruvi"),
        bubblewrap: None,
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
    let policy = plugin(
        Path::new("/src"),
        &[Capability::Exec],
        Path::new("/nonexistent/prog"),
        Some(&path_var),
    )
    .policy();
    assert!(has(&policy.execute, "/usr"));
    assert!(has(&policy.execute, "/opt/tools/bin"));
    assert!(has(&policy.read, "/opt/tools/bin"));
    assert!(!has(&policy.execute, "relative/bin"));
    assert!(has(&policy.execute, "/home/someone/.cargo"));
    assert!(has(&policy.read, "/home/someone/.rustup"));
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
/// names the setting and WSL.
#[test]
fn windows_refuses_an_unsandboxed_plugin_without_the_opt_in() {
    let refused = Unsandboxed::Windows.check(false).expect_err("must refuse");
    assert!(refused.contains(ALLOW_UNSANDBOXED_KEY), "{refused}");
    assert!(refused.contains("WSL"), "{refused}");
}

/// With the opt-in, a Windows plugin starts, but the user is still warned
/// that it runs without a sandbox.
#[test]
fn windows_with_the_opt_in_starts_with_a_warning() {
    let warning = Unsandboxed::Windows.check(true).expect("may start");
    assert!(warning.contains("WITHOUT a sandbox"), "{warning}");
    assert!(warning.contains("WSL"), "{warning}");
}

/// Other systems without the sandbox (macOS) start the plugin with a
/// warning; the opt-in changes nothing there.
#[test]
fn other_systems_start_with_a_warning_either_way() {
    for allowed in [false, true] {
        let warning = Unsandboxed::Other.check(allowed).expect("may start");
        assert!(warning.contains("WITHOUT a sandbox"), "{warning}");
    }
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

/// `git-write` opens `.git` read-write while keeping `.git/config` and
/// `.git/hooks` read-only under bubblewrap, masking them with empty read-only
/// mounts when absent.
#[test]
fn git_write_policy_and_bwrap_args() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("project");
    let git = root.join(GIT_DIR);
    let hooks = git.join(GIT_HOOKS_DIR);
    let config = git.join(GIT_CONFIG_FILE);
    std::fs::create_dir_all(&hooks).expect("mkdir hooks");
    std::fs::write(&config, b"[core]\n").expect("write config");
    let make = |granted: &[Capability]| {
        PluginSandbox {
            root: Some(&root),
            ..plugin(
                Path::new("/src"),
                granted,
                Path::new("/nonexistent/prog"),
                None,
            )
        }
        .policy()
    };
    let full = make(&[Capability::ProjectWrite, Capability::GitWrite]);
    assert!(full.write.contains(&root));
    assert!(!full.protected.contains(&git));
    assert!(full.protected.contains(&config));
    assert!(full.protected.contains(&hooks));
    assert_eq!(full.protected_empty_dirs, [] as [PathBuf; 0]);
    let bwrap_full = full.bubblewrap_args(Path::new("/opt/ruvi"));
    let found = binds(&bwrap_full);
    assert!(found.contains(&(BWRAP_BIND_TRY.into(), root.to_string_lossy().into())));
    assert!(found.contains(&(BWRAP_RO_BIND_TRY.into(), config.to_string_lossy().into())));
    assert!(found.contains(&(BWRAP_RO_BIND_TRY.into(), hooks.to_string_lossy().into())));

    // Missing `.git/hooks` and `.git/config`: masked read-only under bubblewrap.
    std::fs::remove_dir(&hooks).expect("rmdir hooks");
    std::fs::remove_file(&config).expect("rm config");
    let ro_proj = make(&[Capability::ProjectRead, Capability::GitWrite]);
    assert!(ro_proj.read.contains(&root));
    assert!(ro_proj.write.contains(&git));
    assert_eq!(ro_proj.protected_empty_dirs, vec![hooks.clone()]);
    assert_eq!(ro_proj.protected_empty_files, vec![config.clone()]);
    let args = ro_proj.bubblewrap_args(Path::new("/opt/ruvi"));
    let hooks_os = hooks.as_os_str();
    let cfg_os = config.as_os_str();
    let git_pos = args
        .windows(3)
        .position(|w| w[0] == BWRAP_BIND_TRY && w[1] == git.as_os_str())
        .expect(".git rw bind");
    let hooks_pos = args
        .windows(4)
        .position(|w| {
            w[0] == BWRAP_TMPFS && w[1] == hooks_os && w[2] == BWRAP_REMOUNT_RO && w[3] == hooks_os
        })
        .expect("empty ro hooks mount");
    let cfg_pos = args
        .windows(3)
        .position(|w| w[0] == BWRAP_RO_BIND && w[1] == DEV_NULL && w[2] == cfg_os)
        .expect("empty ro config mount");
    assert!(git_pos < hooks_pos && git_pos < cfg_pos);
}

/// A worktree `.git` file or missing `.git` is handled without panicking or
/// emitting bogus subpath mounts.
#[test]
fn git_write_handles_worktree_file_and_missing_git() {
    let dir = tempfile::tempdir().expect("tempdir");
    let make = |root: &Path, granted: &[Capability]| {
        PluginSandbox {
            root: Some(root),
            ..plugin(
                Path::new("/src"),
                granted,
                Path::new("/nonexistent/prog"),
                None,
            )
        }
        .policy()
    };
    let wt = dir.path().join("worktree");
    std::fs::create_dir(&wt).expect("mkdir");
    std::fs::write(wt.join(GIT_DIR), b"gitdir: /main/.git/worktrees/wt\n").expect("write");
    let wt_write = make(&wt, &[Capability::ProjectWrite, Capability::GitWrite]);
    assert!(wt_write.protected.contains(&wt.join(GIT_DIR)));
    assert_eq!(wt_write.protected_empty_dirs, [] as [PathBuf; 0]);
    let wt_only = make(&wt, &[Capability::GitWrite]);
    assert!(!wt_only.write.contains(&wt.join(GIT_DIR)));
    assert_eq!(wt_only.protected_empty_dirs, [] as [PathBuf; 0]);

    let plain = dir.path().join("plain");
    std::fs::create_dir(&plain).expect("mkdir");
    let missing = make(&plain, &[Capability::ProjectWrite, Capability::GitWrite]);
    assert!(missing.protected.contains(&plain.join(GIT_DIR)));
    assert_eq!(missing.protected_empty_dirs, [] as [PathBuf; 0]);
    assert_eq!(missing.protected_empty_files, [] as [PathBuf; 0]);
}
