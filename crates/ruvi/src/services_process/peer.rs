//! Who is at the other end of a service's sockets.
//!
//! Landlock doesn't keep a program from connecting to a socket whose path it
//! knows or guesses, and a plugin of a window without bubblewrap has nothing
//! else around it. So Ruvi looks at where the other end runs: every sandbox of
//! bubblewrap has processes numbered apart (a PID namespace).

use std::os::unix::net::UnixStream;

use rustix::net::sockopt::socket_peercred;
use rustix::process::geteuid;
use ruvi_protocols::service_sandbox::{Namespace, namespace_of};

/// Whether the program at the other end of `stream` is of this user.
pub(super) fn is_same_user(stream: &UnixStream) -> bool {
    socket_peercred(stream).is_ok_and(|peer| peer.uid == geteuid())
}

/// Whom a socket is for.
#[derive(Clone, Copy, Debug)]
pub(super) enum Guests {
    /// The windows' plugins: anyone in a sandbox of bubblewrap, which shows
    /// each plugin only the sockets of its own services. A plugin outside of it
    /// can still hand the open folder of a socket to one inside (decision 0071,
    /// Limits).
    Sandboxed,
    /// The programs of one sandbox.
    Of(Namespace),
}

impl Guests {
    /// Whether the program that connected with `stream` is one of them. One
    /// that is gone already isn't.
    pub(super) fn has(self, stream: &UnixStream) -> bool {
        let Ok(peer) = socket_peercred(stream) else {
            return false;
        };
        let theirs = u32::try_from(peer.pid.as_raw_nonzero().get())
            .map_err(std::io::Error::other)
            .and_then(namespace_of);
        let Ok(theirs) = theirs else {
            return false;
        };
        peer.uid == geteuid()
            && match self {
                Self::Sandboxed => namespace_of(std::process::id()).is_ok_and(|own| own != theirs),
                Self::Of(namespace) => namespace == theirs,
            }
    }
}
