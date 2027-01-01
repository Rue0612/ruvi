//! Asking a plugin for the open pull requests of a repository.

use super::*;
use crate::plugin::{
    PullRequestCommentParams, PullRequestListParams, PullRequestListResult, PullRequestOpenParams,
    PullRequestStateParams,
};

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

/// Each of the other two questions, and its answer in words.
fn other_answers(host: &mut PluginHost, plugin: &str) -> (Result<u32, String>, String) {
    let (repository, branch) = (REPOSITORY.to_owned(), "ruvi/x".to_owned());
    let params = PullRequestOpenParams {
        repository: repository.clone(),
        base: "main".to_owned(),
        branch: branch.clone(),
        commit: "abc".to_owned(),
        title: "T".to_owned(),
        body: String::new(),
    };
    host.open_pull(plugin, 3, params);
    host.ask_pull_state(plugin, 4, PullRequestStateParams { repository, branch });
    let (mut opened, mut state) = (None, None);
    let mut seen = Vec::new();
    while opened.is_none() || state.is_none() {
        let wanted = |e: &HostEvent| {
            matches!(
                e,
                HostEvent::PullOpened { .. } | HostEvent::PullState { .. }
            )
        };
        assert!(wait_for(host, &mut seen, wanted), "{seen:?}");
        for event in seen.drain(..) {
            match event {
                HostEvent::PullOpened { review, result, .. } => {
                    assert_eq!(review, 3);
                    opened = Some(result);
                }
                HostEvent::PullState {
                    review,
                    params,
                    state: said,
                } => {
                    assert_eq!((review, &*params.branch), (4, "ruvi/x"));
                    state = Some(format!("{said:?}"));
                }
                _ => {}
            }
        }
    }
    (opened.unwrap(), state.unwrap())
}

/// As [`lister`], for the questions about one pull request.
fn opener(name: &str, open: &str, state: &str, granted: &[Capability]) -> PluginDef {
    let mut def = lister(name, open, granted);
    let list = "pull-request/list";
    let script = def.launch.command[2].replace(list, "pull-request/open");
    let asked = lister(name, state, granted).launch.command[2].replace(list, "pull-request/state");
    let at = asked
        .find("    *'\"method\":\"pull-request/state\"")
        .unwrap();
    let end = at + asked[at..].find(";;\n").unwrap() + ";;\n".len();
    let shutdown = r#"    *'"method":"shutdown"'*)"#;
    def.launch.command[2] = script.replace(shutdown, &format!("{}{shutdown}", &asked[at..end]));
    def
}

#[test]
fn a_plugin_opens_a_pull_request_and_says_how_one_stands() {
    let (mut host, _) = host();
    let may = [Capability::PullRequests];
    let number = r#""result":{"number":7}"#;
    let merged = r#""result":{"state":"merged","number":7}"#;
    host.register(opener("a", number, merged, &may));
    assert_eq!(
        other_answers(&mut host, "a"),
        (Ok(7), "Some(Merged)".to_owned())
    );

    let refused = r#""error":{"code":-32000,"message":"not signed in"}"#;
    host.register(opener("b", refused, refused, &may));
    let (opened, state) = other_answers(&mut host, "b");
    assert_eq!(
        (opened.unwrap_err().as_str(), state.as_str()),
        ("not signed in", "None")
    );

    // Not granted, so it isn't started.
    host.register(opener("c", number, merged, &[Capability::Ui]));
    let (opened, state) = other_answers(&mut host, "c");
    assert!(opened.unwrap_err().contains("pull-requests"));
    assert_eq!(state, "None");
    assert_eq!(super::state(&host, "c"), PluginState::Idle);
    host.shutdown();
}

#[test]
fn a_plugin_with_the_permission_sends_a_comment() {
    let (mut host, _) = host();
    let list = "pull-request/list";
    let mut commenter = |name: &str, answer: &str, granted: &[Capability]| {
        let mut def = lister(name, answer, granted);
        def.launch.command[2] = def.launch.command[2].replace(list, "pull-request/comment");
        host.register(def);
        let params = PullRequestCommentParams {
            repository: REPOSITORY.to_owned(),
            number: 7,
            body: "Notes".to_owned(),
        };
        host.comment_on_pull(name, params.clone());
        let mut seen = Vec::new();
        let commented = |e: &HostEvent| matches!(e, HostEvent::PullCommented(_));
        assert!(wait_for(&mut host, &mut seen, commented), "{seen:?}");
        let comment = seen.into_iter().find_map(|event| match event {
            HostEvent::PullCommented(comment) => Some(comment),
            _ => None,
        });
        let comment = comment.unwrap();
        assert_eq!(comment.params, params);
        comment.result
    };
    let may = [Capability::PullRequests];
    assert_eq!(commenter("a", r#""result":{"comment":99}"#, &may), Ok(99));
    let refused = r#""error":{"code":-32000,"message":"not signed in"}"#;
    assert_eq!(commenter("b", refused, &may).unwrap_err(), "not signed in");
    let why = commenter("c", r#""result":{"comment":99}"#, &[Capability::Ui]);
    assert!(why.unwrap_err().contains("pull-requests"));
    assert_eq!(state(&host, "c"), PluginState::Idle);
    host.shutdown();
}
