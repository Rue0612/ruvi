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
        network: true,
    };
    let mut args = policy.to_args();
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

/// The user hears about a missing sandbox, and about an unblocked network
/// only when the plugin was not granted it.
#[test]
fn report_warnings() {
    let closed = SandboxPolicy::default();
    let open = SandboxPolicy {
        network: true,
        ..SandboxPolicy::default()
    };
    let none = SandboxReport { landlock_abi: 0 };
    let old = SandboxReport {
        landlock_abi: NETWORK_MIN_LANDLOCK_ABI - 1,
    };
    let new = SandboxReport {
        landlock_abi: NETWORK_MIN_LANDLOCK_ABI,
    };
    assert!(none.warning(&open).is_some());
    assert!(old.warning(&closed).is_some());
    assert!(old.warning(&open).is_none());
    assert!(new.warning(&closed).is_none());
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
    let write = plugin(src, &[Capability::ProjectWrite], program, None).policy();
    assert!(has(&write.write, "/work/project"));
    let net = plugin(src, &[Capability::Network], program, None).policy();
    assert!(net.network);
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
    assert!(script_interpreters(&dir.path().join("missing"), None).is_empty());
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
