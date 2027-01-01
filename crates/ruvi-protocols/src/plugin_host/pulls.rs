//! Asking a plugin about pull requests: the open ones of a repository
//! (`pull-request/list`, decision 0092), to open the one of a review, how an
//! earlier one stands (`pull-request/open` and `state`, decision 0161), and to
//! comment on one (`pull-request/comment`, decision 0162).

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::actor::Msg;
use super::supervisor::{HostEvent, Out, PluginHost};
use crate::lsp::connection::{Connection, RequestError};
use crate::plugin::{
    Capability, MAX_LISTED_PULLS, PullRequestCommentParams, PullRequestCommentResult,
    PullRequestListParams, PullRequestListResult, PullRequestOpenParams, PullRequestOpenResult,
    PullRequestStateParams, PullRequestStateResult, methods,
};

/// How long the plugin may take. It is longer than for other questions,
/// because it may check a sign-in and renew it first, one call after another.
const LIST_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// The same for opening one, or a comment. GitHub's page does it after that.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
/// The same for how one stands. The user waits for it, and Ruvi can go on
/// without.
const STATE_TIMEOUT: Duration = Duration::from_secs(10);

/// What a plugin with `pull-requests` is asked. The numbers are of reviews, and
/// come back with the answer.
#[derive(Debug)]
pub(super) enum Question {
    List(PullRequestListParams),
    Open(u64, PullRequestOpenParams),
    State(u64, PullRequestStateParams),
    Comment(PullRequestCommentParams),
}

/// What came of a comment that a plugin was asked to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commented {
    pub params: PullRequestCommentParams,
    /// GitHub's id of the comment, or why there is none, for the user.
    pub result: Result<u64, String>,
}

impl PluginHost {
    /// Asks `plugin` for the open pull requests of a repository, starting it
    /// if needed. The answer arrives as [`HostEvent::PullsListed`].
    pub fn list_pulls(&mut self, plugin: &str, params: PullRequestListParams) {
        self.ask_about_pulls(plugin, Question::List(params));
    }

    /// Asks `plugin` to open the pull request of the finished `review`. The
    /// answer arrives as [`HostEvent::PullOpened`].
    pub fn open_pull(&mut self, plugin: &str, review: u64, params: PullRequestOpenParams) {
        self.ask_about_pulls(plugin, Question::Open(review, params));
    }

    /// Asks `plugin` how the pull request that `review` continues stands. The
    /// answer arrives as [`HostEvent::PullState`].
    pub fn ask_pull_state(&mut self, plugin: &str, review: u64, params: PullRequestStateParams) {
        self.ask_about_pulls(plugin, Question::State(review, params));
    }

    /// Asks `plugin` to send a comment on a pull request. The answer arrives as
    /// [`HostEvent::PullCommented`].
    pub fn comment_on_pull(&mut self, plugin: &str, params: PullRequestCommentParams) {
        self.ask_about_pulls(plugin, Question::Comment(params));
    }

    /// A plugin without the permission isn't told anything.
    fn ask_about_pulls(&mut self, plugin: &str, question: Question) {
        let needed = Capability::PullRequests;
        if self.is_granted(plugin, needed) {
            return self.tell(plugin, Msg::Pulls(question));
        }
        let why = format!("Plugin {plugin} may not use pull requests: it has no \"{needed}\"");
        self.out.no_answer(plugin, question, why);
    }
}

impl Out {
    /// Says that `plugin` didn't answer `question`, and why.
    pub(super) fn no_answer(&self, plugin: &str, question: Question, why: String) {
        let plugin = plugin.to_owned();
        self.send(match question {
            Question::List(params) => HostEvent::PullsListed {
                plugin,
                params,
                result: Err(why),
            },
            Question::Open(review, _) => HostEvent::PullOpened {
                plugin,
                review,
                result: Err(why),
            },
            Question::State(review, params) => HostEvent::PullState {
                review,
                params,
                state: None,
            },
            Question::Comment(params) => HostEvent::PullCommented(Commented {
                params,
                result: Err(why),
            }),
        });
    }
}

/// What the running plugin `name` answers to `method`, or why there is nothing,
/// for the user.
async fn answer<T: DeserializeOwned>(
    name: &str,
    conn: &Connection,
    method: &'static str,
    params: &impl Serialize,
    limit: Duration,
) -> Result<T, String> {
    let value = serde_json::to_value(params).unwrap_or_default();
    match tokio::time::timeout(limit, conn.request(method, Some(value))).await {
        Err(_) => {
            let limit = limit.as_secs();
            Err(format!("Plugin {name} did not answer in {limit}s"))
        }
        // It wrote this for the user.
        Ok(Err(RequestError::Server(why))) => Err(why.message),
        Ok(Err(why)) => Err(format!("Plugin {name}: {why}")),
        Ok(Ok(value)) => serde_json::from_value(value)
            .map_err(|why| format!("Plugin {name} answered with something else: {why}")),
    }
}

/// Asks the running plugin `name`, and hands on what it answers.
pub(super) async fn ask(name: String, conn: Arc<Connection>, question: Question, out: Out) {
    out.send(match question {
        Question::List(params) => {
            let method = methods::PULL_REQUEST_LIST;
            let result = answer(&name, &conn, method, &params, LIST_TIMEOUT).await;
            let result = result.map(|mut list: PullRequestListResult| {
                list.more |= list.pulls.len() > MAX_LISTED_PULLS;
                list.pulls.truncate(MAX_LISTED_PULLS);
                list
            });
            HostEvent::PullsListed {
                plugin: name,
                params,
                result,
            }
        }
        Question::Open(review, params) => {
            let method = methods::PULL_REQUEST_OPEN;
            let result = answer(&name, &conn, method, &params, OPEN_TIMEOUT).await;
            HostEvent::PullOpened {
                plugin: name,
                review,
                result: result.map(|opened: PullRequestOpenResult| opened.number),
            }
        }
        Question::State(review, params) => {
            let method = methods::PULL_REQUEST_STATE;
            let result = answer(&name, &conn, method, &params, STATE_TIMEOUT).await;
            if let Err(why) = &result {
                log::debug!(target: "ruvi::plugin", "{name}: {why}");
            }
            HostEvent::PullState {
                review,
                params,
                state: result.ok().map(|found: PullRequestStateResult| found.state),
            }
        }
        Question::Comment(params) => {
            let method = methods::PULL_REQUEST_COMMENT;
            let result = answer(&name, &conn, method, &params, OPEN_TIMEOUT).await;
            HostEvent::PullCommented(Commented {
                params,
                result: result.map(|sent: PullRequestCommentResult| sent.comment),
            })
        }
    });
}
