//! What Ruvi asks systemd for. That systemd does it is in
//! `crates/ruvi/tests/plugin_limits.rs`.

use super::*;

fn limiter() -> Limiter {
    Limiter {
        run: "/bin/systemd-run".into(),
        ctl: "/bin/systemctl".into(),
        env: "/bin/env".into(),
        runtime_dir: "/run/user/1".into(),
    }
}

fn wrapped(env: &[&str]) -> Vec<String> {
    let env: Vec<_> = env.iter().map(ToString::to_string).collect();
    let limits = Limits::PLUGIN.or(None, NonZeroU32::new(3));
    let scope = limiter().scope("demo", limits, &env);
    let line = scope.wrap(["bwrap", "$HOME"].map(OsString::from));
    line.into_iter().map(|a| a.into_string().unwrap()).collect()
}

/// Why: the variable is the way to the user's systemd, which runs anything.
#[test]
fn the_way_to_systemd_ends_before_the_plugin() {
    let line = wrapped(&["OTHER"]);
    let end = ["--", "/bin/env", "-u", RUNTIME_DIR_VAR, "bwrap", "$HOME"];
    assert!(line.ends_with(&end.map(str::to_owned)), "{line:?}");
    // The user's own yes counts.
    let line = wrapped(&[RUNTIME_DIR_VAR]);
    assert!(line.ends_with(&["--", "bwrap", "$HOME"].map(str::to_owned)));
}

#[test]
fn the_limits_are_the_users_or_ruvis() {
    let line = wrapped(&[]);
    for part in ["MemoryMax=256M", "MemorySwapMax=0", "CPUQuota=300%"] {
        assert!(line.contains(&format!("--property={part}")), "{line:?}");
    }
}

/// Why: a name that is taken would stop the plugin from starting again.
#[test]
fn each_start_has_a_group_of_its_own() {
    let unit = || limiter().scope("demo", Limits::PLUGIN, &[]).unit;
    assert_ne!(unit(), unit());
}

#[test]
fn without_the_way_to_systemd_there_is_a_reason() {
    assert!(Limiter::find(None, None).is_err());
}
