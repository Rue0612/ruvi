//! JSON-RPC method names of the external plugin protocol.

/// Ruvi → plugin request: start the session.
pub const INITIALIZE: &str = "initialize";
/// Ruvi → plugin notification: the plugin may call Ruvi now.
pub const INITIALIZED: &str = "initialized";
/// Ruvi → plugin request: finish pending work, then wait for `exit`.
pub const SHUTDOWN: &str = "shutdown";
/// Ruvi → plugin notification: exit now.
pub const EXIT: &str = "exit";
/// Ruvi → plugin request: the user ran one of the plugin's commands.
pub const COMMAND_RUN: &str = "command/run";
/// Ruvi → plugin request: values for the argument being typed after one
/// of the plugin's commands (only for commands declared with
/// `complete = true`, only while the plugin runs).
pub const COMMAND_COMPLETE: &str = "command/complete";
/// Ruvi → plugin notification: an editor event the plugin subscribed to.
pub const EDITOR_EVENT: &str = "editor/event";
/// Ruvi → plugin notification: a key bound by a plugin view was pressed.
pub const UI_KEY: &str = "ui/key";
/// Ruvi → plugin notification: the user closed a plugin view.
pub const UI_CLOSED: &str = "ui/closed";
/// Ruvi → plugin notification: the room of an open view changed.
/// Params: [`UiResizedParams`](super::UiResizedParams).
pub const UI_RESIZED: &str = "ui/resized";
/// Ruvi → plugin notification: `config.toml`'s `home` names this plugin
/// and Ruvi started without a file, so it may open a `home` view now.
/// Params: [`HomeShowParams`](super::HomeShowParams).
pub const HOME_SHOW: &str = "home/show";
/// Ruvi → plugin notification: the user finished or cancelled a review.
pub const REVIEW_RESOLVED: &str = "review/resolved";
/// Ruvi → plugin notification: code the user accepted in a finished review
/// left their files, or came back.
pub const REVIEW_UNDONE: &str = "review/undone";
/// Ruvi → plugin notification: another plugin opened the pull request of a
/// finished review. Params:
/// [`ReviewPullRequestParams`](super::ReviewPullRequestParams).
pub const REVIEW_PULL_REQUEST: &str = "review/pull-request";
/// Ruvi → plugin notification: the user triggered an action in a flow overlay.
pub const UI_FLOW_ACTION: &str = "ui/flow/action";
/// Ruvi → plugin notification: the user sent the text of a view's field.
pub const UI_FIELD_SUBMIT: &str = "ui/field/submit";
/// Ruvi → plugin notification: the user closed a flow overlay.
pub const UI_FLOW_CLOSED: &str = "ui/flow/closed";
/// Ruvi → plugin notification: the user sent the text of a docked input.
pub const UI_INPUT_SUBMIT: &str = "ui/input/submit";
/// Ruvi → plugin notification: a docked input closed (its tab closed).
pub const UI_INPUT_CLOSED: &str = "ui/input/closed";

/// Plugin → Ruvi request: open a float or panel.
pub const UI_OPEN: &str = "ui/open";
/// Plugin → Ruvi request: replace the content of an open view.
pub const UI_UPDATE: &str = "ui/update";
/// Plugin → Ruvi request: close a view.
pub const UI_CLOSE: &str = "ui/close";
/// Plugin → Ruvi request: show a message on the command line.
pub const UI_NOTIFY: &str = "ui/notify";
/// Plugin → Ruvi request: ask the user a choice question.
pub const UI_CONFIRM: &str = "ui/confirm";
/// Plugin → Ruvi request: open a composable flow overlay.
pub const UI_FLOW_OPEN: &str = "ui/flow/open";
/// Plugin → Ruvi request: replace or patch an open flow overlay.
pub const UI_FLOW_UPDATE: &str = "ui/flow/update";
/// Plugin → Ruvi request: jump to a node or switch mode in a flow overlay.
pub const UI_FLOW_FOCUS: &str = "ui/flow/focus";
/// Plugin → Ruvi request: close a flow overlay.
pub const UI_FLOW_CLOSE: &str = "ui/flow/close";
/// Plugin → Ruvi request: dock a text box at the bottom of a plugin tab.
pub const UI_INPUT_OPEN: &str = "ui/input/open";
/// Plugin → Ruvi request: remove a docked input.
pub const UI_INPUT_CLOSE: &str = "ui/input/close";
/// Plugin → Ruvi request: add an Ex command at run time.
pub const COMMAND_REGISTER: &str = "command/register";
/// Plugin → Ruvi request: the active buffer, cursor, mode and open buffers.
pub const EDITOR_STATE: &str = "editor/state";
/// Plugin → Ruvi request: text of a buffer (or some of its lines).
pub const EDITOR_TEXT: &str = "editor/text";
/// Plugin → Ruvi request: open a file in the editor.
pub const EDITOR_OPEN: &str = "editor/open";
/// Plugin → Ruvi request: query diagnostics for one or all buffers.
pub const EDITOR_DIAGNOSTICS: &str = "editor/diagnostics";
/// Plugin → Ruvi request: replace what the plugin marks as wrong in a buffer.
pub const EDITOR_DIAGNOSTICS_SET: &str = "editor/diagnostics/set";
/// Plugin → Ruvi request: change a buffer, as one undoable step.
pub const EDITOR_EDIT: &str = "editor/edit";
/// Plugin → Ruvi request: choose which editor events to receive.
pub const EDITOR_SUBSCRIBE: &str = "editor/subscribe";
/// Plugin → Ruvi request: start writing text in real time at a position.
pub const EDITOR_STREAM_OPEN: &str = "editor/stream/open";
/// Plugin → Ruvi request: write more text at the end of a stream.
pub const EDITOR_STREAM_WRITE: &str = "editor/stream/write";
/// Plugin → Ruvi request: end a stream, keeping or removing its text.
pub const EDITOR_STREAM_CLOSE: &str = "editor/stream/close";
/// Plugin → Ruvi request: propose edits for the user to review.
pub const REVIEW_PROPOSE: &str = "review/propose";
/// Plugin → Ruvi request: propose an open review again, because the user's
/// files changed.
pub const REVIEW_UPDATE: &str = "review/update";
/// Plugin → Ruvi request: focus a file, hunk, layout or note in a review.
pub const REVIEW_FOCUS: &str = "review/focus";
/// Plugin → Ruvi request: open a tab rooted at a directory.
pub const TAB_OPEN: &str = "tab/open";
/// Plugin → Ruvi request: go to a tab the plugin opened.
pub const TAB_FOCUS: &str = "tab/focus";
/// Plugin → Ruvi request: ask the user to open a web page in their browser.
pub const BROWSER_OPEN: &str = "browser/open";
/// Plugin → Ruvi request: show the open pull requests of the project. Ruvi
/// then asks this plugin for them with [`PULL_REQUEST_LIST`]. No params.
pub const PULL_REQUEST_BROWSE: &str = "pull-request/browse";
/// Ruvi → plugin request: the open pull requests of a repository on GitHub.
/// Params: [`PullRequestListParams`](super::PullRequestListParams). Result:
/// [`PullRequestListResult`](super::PullRequestListResult).
pub const PULL_REQUEST_LIST: &str = "pull-request/list";
/// Ruvi → plugin request: open the pull request of a branch that Ruvi pushed,
/// or answer with the one that is open. Params:
/// [`PullRequestOpenParams`](super::PullRequestOpenParams). Result:
/// [`PullRequestOpenResult`](super::PullRequestOpenResult).
pub const PULL_REQUEST_OPEN: &str = "pull-request/open";
/// Ruvi → plugin request: send what the user says about a pull request as a
/// comment. Params:
/// [`PullRequestCommentParams`](super::PullRequestCommentParams). Result:
/// [`PullRequestCommentResult`](super::PullRequestCommentResult).
pub const PULL_REQUEST_COMMENT: &str = "pull-request/comment";
/// Ruvi → plugin request: how the newest pull request of a branch stands.
/// Params: [`PullRequestStateParams`](super::PullRequestStateParams). Result:
/// [`PullRequestStateResult`](super::PullRequestStateResult).
pub const PULL_REQUEST_STATE: &str = "pull-request/state";
/// Plugin → Ruvi request: start the service of the plugin's `[service]`, if
/// it isn't running. No params. Result:
/// [`ServiceStartResult`](super::ServiceStartResult).
pub const SERVICE_START: &str = "service/start";
/// Plugin → Ruvi request: add blocks at the end of a tab's chat.
pub const CHAT_APPEND: &str = "chat/append";
/// Plugin → Ruvi request: add text at the end of a chat block.
pub const CHAT_WRITE: &str = "chat/write";
/// Plugin → Ruvi request: replace a chat block's text.
pub const CHAT_UPDATE: &str = "chat/update";
/// Plugin → Ruvi request: say which chat blocks wait for the user.
pub const CHAT_PENDING: &str = "chat/pending";
/// Plugin → Ruvi request: say where a tab's chat is on the plugin's map.
pub const CHAT_PLACE: &str = "chat/place";
/// Ruvi → plugin notification: the user wants a chat's card on the map.
pub const CHAT_MAP: &str = "chat/map";
/// Plugin → Ruvi request: say what waits for the user outside open chats.
pub const UI_PENDING: &str = "ui/pending";
/// Ruvi → plugin notification: the user chose something that waits.
pub const UI_PENDING_OPEN: &str = "ui/pending/open";
/// Ruvi → plugin notification: the user opened a chat block.
pub const CHAT_OPEN: &str = "chat/open";
/// Plugin → Ruvi request: replace what a home tab shows.
pub const HOME_UPDATE: &str = "home/update";
/// Plugin → Ruvi request: close a home tab.
pub const HOME_CLOSE: &str = "home/close";
/// Ruvi → plugin notification: the user chose a line of a home's menu.
pub const HOME_ACTION: &str = "home/action";
/// Plugin → Ruvi request: put a text back in a docked tab input.
pub const UI_INPUT_RESTORE: &str = "ui/input/restore";
/// Plugin → Ruvi request: say what the statusline shows for a tab input.
pub const UI_INPUT_STATUS: &str = "ui/input/status";
/// Plugin → Ruvi request: say what the messages of a tab input are about.
pub const UI_INPUT_SUBJECT: &str = "ui/input/subject";
/// Ruvi → plugin notification: the user pressed one of an input's keys.
pub const UI_INPUT_KEY: &str = "ui/input/key";
/// Plugin → Ruvi request: grammars, servers and plugins with their status.
pub const PACKAGES_LIST: &str = "packages/list";
/// Plugin → Ruvi request: install, update, remove or roll back packages.
pub const PACKAGES_RUN: &str = "packages/run";
/// Plugin → Ruvi request: every page of `:help`. No params. Result:
/// [`HelpTopicsResult`](super::HelpTopicsResult).
pub const HELP_TOPICS: &str = "help/topics";
/// Plugin → Ruvi request: what the keys do now, and the commands of plugins.
/// No params. Result: [`HelpKeysResult`](super::HelpKeysResult).
pub const HELP_KEYS: &str = "help/keys";
/// Plugin → Ruvi notification: write a line to Ruvi's log.
pub const LOG: &str = "log";
