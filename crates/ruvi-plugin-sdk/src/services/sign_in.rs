//! The port where the user's browser brings the answer of a sign-in.

use serde::{Deserialize, Serialize};

/// Where the sign-in page sends the browser at the end:
/// `http://localhost:<port><path>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignInListen {
    /// A port of the computer's loopback, 1024 or higher.
    pub port: u16,
    /// The one path that counts, such as `/callback`, without a query.
    pub path: String,
}

/// What Ruvi says on the connection of a [`SignInListen`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum SignInAnswer {
    /// The port is open, until the connection closes or Ruvi's time limit.
    #[serde(rename = "sign-in/listening")]
    Listening {},
    /// The port wasn't opened.
    #[serde(rename = "sign-in/refused")]
    Refused {
        /// What isn't allowed, or what failed.
        reason: String,
    },
    /// The browser came. Any page can send it, so the program that signs in
    /// has to check the `state` in it, and there can be more than one.
    #[serde(rename = "sign-in/answer")]
    Answer {
        /// The path with its query, as the browser asked for it. It is a
        /// secret: with it, somebody else can sign in.
        target: String,
    },
}

/// Leaves the secret out, so that no log has it.
impl std::fmt::Debug for SignInAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Listening {} => f.write_str("Listening"),
            Self::Refused { reason } => write!(f, "Refused({reason:?})"),
            Self::Answer { .. } => f.write_str("Answer(..)"),
        }
    }
}
