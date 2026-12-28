//! The files and folders a probe of this file is tried on.

use super::*;

/// A sandboxed plugin's world: its source directory (this binary's), data
/// directory, and a project with one file.
pub(crate) struct World {
    pub(crate) _dir: tempfile::TempDir,
    pub(crate) data: PathBuf,
    pub(crate) project: PathBuf,
    pub(crate) outside: PathBuf,
}

impl World {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path().join("data");
        let project = dir.path().join("project");
        let outside = dir.path().join("outside");
        for d in [&data, &project, &outside] {
            std::fs::create_dir(d).expect("mkdir");
        }
        std::fs::write(project.join("file.txt"), b"project").expect("write");
        std::fs::write(outside.join("secret"), b"secret").expect("write");
        Self {
            _dir: dir,
            data,
            project,
            outside,
        }
    }

    /// Runs the probe `action` as a plugin with `granted`, through the
    /// trampoline alone.
    pub(crate) fn run(&self, granted: &[Capability], action: &str) -> Output {
        let plain = SandboxLauncher {
            trampoline: PathBuf::from(env!("CARGO_BIN_EXE_ruvi")),
            ..SandboxLauncher::default()
        };
        self.run_with(&plain, granted, action)
    }

    /// Runs the probe `action` as a plugin with `granted`, started by
    /// `launcher` exactly as the plugin host starts plugins.
    pub(crate) fn run_with(
        &self,
        launcher: &SandboxLauncher,
        granted: &[Capability],
        action: &str,
    ) -> Output {
        let me = std::env::current_exe().expect("test binary");
        let path_var = std::env::var_os("PATH");
        let policy = PluginSandbox {
            source: me.parent().expect("dir"),
            data_dir: &self.data,
            root: Some(&ProjectRoot::new(&self.project)),
            granted,
            own_files: &OwnFiles::default(),
            program: &me,
            path_var: path_var.as_deref(),
            home: None,
        }
        .policy()
        .expect("a policy");
        let line = launcher.command_line(&policy, &me);
        let (executable, args) = line.split_first().expect("a command line");
        Command::new(executable)
            .args(args)
            .args([PROBE_TEST, "--exact"])
            .env(PROBE_ENV, action)
            .output()
            .expect("run trampoline")
    }

    /// The probe's verdict, after checking the trampoline reported.
    pub(crate) fn verdict(
        &self,
        launcher: &SandboxLauncher,
        granted: &[Capability],
        action: &str,
    ) -> i32 {
        let out = self.run_with(launcher, granted, action);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            matches!(
                SandboxReport::parse_line(stderr.lines().next().unwrap_or("")),
                Some(ReportLine::Report(_))
            ),
            "no report from the trampoline: {stderr}"
        );
        let code = out.status.code().expect("exit code");
        assert_ne!(code, OTHER_ERROR, "probe {action} broke: {stderr}");
        code
    }
}
