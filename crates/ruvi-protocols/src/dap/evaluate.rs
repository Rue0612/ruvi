//! Expressions run only after the user reads them and says yes.
//!
//! An expression in `codelldb` can call functions of the program and run
//! Python as the user. [`super::Session::evaluate`] takes only an
//! [`ApprovedExpression`], and the only way to one is the question's answer.

/// An expression that waits for the user's answer.
#[derive(Debug)]
#[must_use = "an expression only runs once approved"]
pub struct ExpressionQuestion {
    text: String,
    frame_id: i64,
}

impl ExpressionQuestion {
    /// Asks to run `text` in the frame `frame_id`.
    pub fn new(text: impl Into<String>, frame_id: i64) -> Self {
        Self {
            text: text.into(),
            frame_id,
        }
    }

    /// The exact text that a yes runs. The question must show all of it.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The user said yes to this question. Drop it for a no.
    pub fn approve(self) -> ApprovedExpression {
        ApprovedExpression(self)
    }
}

/// An expression the user said yes to. It runs once.
#[derive(Debug)]
#[must_use = "pass it to `Session::evaluate`"]
pub struct ApprovedExpression(ExpressionQuestion);

impl ApprovedExpression {
    pub(super) fn text(&self) -> &str {
        &self.0.text
    }

    pub(super) const fn frame_id(&self) -> i64 {
        self.0.frame_id
    }
}
