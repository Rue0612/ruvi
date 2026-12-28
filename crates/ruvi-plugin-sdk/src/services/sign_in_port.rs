//! The service's side of a sign-in port.

use std::io::{self, ErrorKind};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use super::{Lines, ServiceRequest, SignInAnswer, SignInListen, StartError, Wait, send_line};

/// How long Ruvi may take to say whether it opens the port.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);

/// An open port, held by Ruvi. Dropping it closes the port.
#[derive(Debug)]
pub struct SignInPort {
    lines: Lines,
}

impl SignInPort {
    /// Asks Ruvi, over the service's `socket`, to open the port of `request`.
    ///
    /// # Errors
    /// [`StartError::Refused`] when the service may not have it or it is in
    /// use.
    pub fn open(socket: &Path, request: SignInListen) -> Result<Self, StartError> {
        let stream = UnixStream::connect(socket)?;
        send_line(&stream, &ServiceRequest::SignIn(request), &[])?;
        let mut lines = Lines::new(stream);
        match answer(&mut lines, Wait::Until(Instant::now() + OPEN_TIMEOUT))? {
            SignInAnswer::Listening {} => Ok(Self { lines }),
            SignInAnswer::Refused { reason } => Err(StartError::Refused(reason)),
            SignInAnswer::Answer { .. } => Err(StartError::Io(ErrorKind::InvalidData.into())),
        }
    }

    /// Waits for the browser and returns the path and query it asked for. It
    /// is a secret: never log it.
    ///
    /// # Errors
    /// See [`Wait`]. [`ErrorKind::UnexpectedEof`] when Ruvi closed the port.
    pub fn next(&mut self, wait: Wait) -> io::Result<String> {
        match answer(&mut self.lines, wait)? {
            SignInAnswer::Answer { target } => Ok(target),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }
}

fn answer(lines: &mut Lines, wait: Wait) -> io::Result<SignInAnswer> {
    let line = lines.next(wait)?.ok_or(ErrorKind::UnexpectedEof)?;
    Ok(serde_json::from_slice(&line.text)?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    fn ask(answers: Vec<SignInAnswer>) -> Result<SignInPort, StartError> {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("ask");
        let listener = UnixListener::bind(&socket).unwrap();
        let ruvi = std::thread::spawn(move || {
            let mut lines = Lines::new(listener.accept().unwrap().0);
            let line = lines.next(Wait::Forever).unwrap().unwrap();
            for answer in answers {
                send_line(lines.stream(), &answer, &[]).unwrap();
            }
            String::from_utf8(line.text).unwrap()
        });
        let request = SignInListen {
            port: 45123,
            path: "/callback".to_owned(),
        };
        let port = SignInPort::open(&socket, request);
        assert_eq!(
            ruvi.join().unwrap(),
            r#"{"method":"sign-in/listen","params":{"port":45123,"path":"/callback"}}"#
        );
        port
    }

    #[test]
    fn it_gives_each_answer_until_the_port_closes() {
        let target = "/callback?code=1".to_owned();
        let answers = vec![SignInAnswer::Listening {}, SignInAnswer::Answer { target }];
        let mut port = ask(answers).unwrap();
        assert_eq!(port.next(Wait::Forever).unwrap(), "/callback?code=1");
        let closed = port.next(Wait::Forever).unwrap_err();
        assert_eq!(closed.kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_refusal_says_why() {
        let reason = "no".to_owned();
        let refused = ask(vec![SignInAnswer::Refused { reason }]);
        assert!(matches!(refused, Err(StartError::Refused(reason)) if reason == "no"));
    }

    // Why: whoever reads the code in a log could sign in with it.
    #[test]
    fn debug_text_never_has_the_code() {
        let target = "/callback?code=secret".to_owned();
        let shown = format!("{:?}", SignInAnswer::Answer { target });
        assert!(!shown.contains("secret"), "{shown}");
    }
}
