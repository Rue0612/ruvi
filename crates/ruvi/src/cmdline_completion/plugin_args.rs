//! Arguments of plugin commands (`:help plugin-completion`): the values the
//! plugin declared for the first argument, plus what the running plugin
//! answers to `command/complete`.
//!
//! One question goes out per argument position, not per key: the answer is
//! kept for the rest of the command line, and ranking the values by what is
//! typed happens here. Opening `:` again asks again.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use ruvi_modal::{CompletionItem, CompletionQuery, CompletionResult, UserCommand};

use super::ExCompleter;

/// The arguments before the one being typed, one space apart: what a
/// `command/complete` answer depends on.
type Context = (String, String);

/// The questions asked and answered since `:` was opened.
#[derive(Debug, Default)]
pub(super) struct Asked {
    /// Answers by context.
    answers: HashMap<Context, Vec<CompletionItem>>,
    /// Contexts asked about (answered or not), so each is asked once.
    pending: HashSet<Context>,
    /// The question not yet sent.
    query: Option<CompletionQuery>,
}

/// Byte offset in `args` where the argument being typed starts.
pub(super) fn word_start(args: &str) -> usize {
    args.char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8())
}

fn context(name: &str, args: &str) -> Context {
    let before = &args[..word_start(args)];
    let words: Vec<&str> = before.split_whitespace().collect();
    (name.to_owned(), words.join(" "))
}

impl Asked {
    /// The values for the argument being typed in `args`. When the plugin
    /// answers questions and this one was never asked, leaves a question
    /// for [`Asked::take_query`].
    fn values(&mut self, name: &str, command: &UserCommand, args: &str) -> Vec<CompletionItem> {
        let key = context(name, args);
        let mut values = if key.1.is_empty() {
            command.args.clone()
        } else {
            Vec::new()
        };
        if command.complete {
            if let Some(answer) = self.answers.get(&key) {
                for item in answer {
                    if !values.iter().any(|v| v.text == item.text) {
                        values.push(item.clone());
                    }
                }
            } else if self.pending.insert(key) {
                self.query = Some(CompletionQuery {
                    command: command.id.clone(),
                    name: name.to_owned(),
                    args: args.to_owned(),
                });
            }
        }
        values
    }

    pub(super) const fn take_query(&mut self) -> Option<CompletionQuery> {
        self.query.take()
    }

    pub(super) fn answer(&mut self, query: &CompletionQuery, items: Vec<CompletionItem>) {
        self.answers
            .insert(context(&query.name, &query.args), items);
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

pub(super) fn lock(asked: &Mutex<Asked>) -> MutexGuard<'_, Asked> {
    asked.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ExCompleter {
    /// Completes the argument being typed in `args` (which starts at byte
    /// `start` of the line) after the plugin command `name`.
    pub(super) fn plugin_args(
        &self,
        name: &str,
        command: &UserCommand,
        args: &str,
        start: usize,
        max_items: usize,
    ) -> Option<CompletionResult> {
        let word = word_start(args);
        let values = lock(&self.plugin_args).values(name, command, args);
        let entries = values
            .into_iter()
            .map(|v| (v.text, v.label, v.detail, Vec::new()));
        let items = self.rank(&args[word..], entries, max_items);
        (!items.is_empty()).then_some(CompletionResult {
            start: start + word,
            items,
        })
    }
}
