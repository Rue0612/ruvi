//! Asking a plugin for the open pull requests of a repository.

use super::*;
use crate::plugin::{PullRequestListParams, PullRequestListResult};

const REPOSITORY: &str = "o/r";

/// A plugin that answers with `answer`, the rest of a JSON-RPC message.
fn lister(name: &str, answer: &str, granted: &[Capability]) -> PluginDef {
    let shutdown = r#"    *'"method":"shutdown"'*)"#;
    let list = format!(
        "    *'\"method\":\"pull-request/list\"'*)\n      \
         send \"{{\\\"jsonrpc\\\":\\\"2.0\\\",\\\"id\\\":$(id_of),{}}}\" ;;\n{shutdown}",
        answer.replace('"', "\\\"")
    );
    let mut def = def(name, "echo", granted);
    def.launch.command[2] = SCRIPT.replace(shutdown, &list);
    def
}

fn ask(host: &mut PluginHost, plugin: &str) -> Result<PullRequestListResult, String> {
    let params = PullRequestListParams {
        repository: REPOSITORY.to_owned(),
    };
    host.list_pulls(plugin, params);
    let mut seen = Vec::new();
    let listed = |e: &HostEvent| matches!(e, HostEvent::PullsListed { .. });
    assert!(wait_for(host, &mut seen, listed), "{seen:?}");
    let answer = seen.into_iter().find_map(|event| match event {
        HostEvent::PullsListed {
            plugin: from,
            params,
            result,
        } => Some((from, params.repository, result)),
        _ => None,
    });
    let (from, repository, result) = answer.unwrap();
    assert_eq!((from.as_str(), repository.as_str()), (plugin, REPOSITORY));
    result
}

#[test]
fn a_plugin_is_started_to_list_pull_requests() {
    let (mut host, _) = host();
    let answer = r#""result":{"pulls":[{"number":426,"title":"T","author":"a","base":"main","commit":"0"}],"signedIn":true}"#;
    host.register(lister("a", answer, &[Capability::PullRequests]));
    let list = ask(&mut host, "a").unwrap();
    assert_eq!(list.pulls[0].number, 426);
    assert!(list.signed_in);
    host.shutdown();
}

#[test]
fn why_there_is_no_list_is_told_in_the_words_of_the_plugin() {
    let (mut host, _) = host();
    let refused = r#""error":{"code":-32000,"message":"GitHub has no o/r"}"#;
    host.register(lister("a", refused, &[Capability::PullRequests]));
    host.register(lister("b", r#""result":{}"#, &[Capability::PullRequests]));
    assert_eq!(ask(&mut host, "a").unwrap_err(), "GitHub has no o/r");
    let garbled = ask(&mut host, "b").unwrap_err();
    assert!(garbled.contains("Plugin b"), "{garbled}");
    host.shutdown();
}

/// The name of the project is only for a plugin that the user let list.
#[test]
fn a_plugin_without_the_permission_is_not_asked() {
    let (mut host, _) = host();
    host.register(lister("a", r#""result":{"pulls":[]}"#, &[Capability::Ui]));
    let why = ask(&mut host, "a").unwrap_err();
    assert!(why.contains("pull-requests"), "{why}");
    assert_eq!(state(&host, "a"), PluginState::Idle);
    assert!(ask(&mut host, "nobody").is_err());
    host.shutdown();
}
