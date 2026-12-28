use super::*;

/// Answers one connection with `answers`, then waits for its end and says
/// `code`. Returns the request it got and how many files came with it.
fn ruvi(
    stream: UnixStream,
    answers: Vec<SandboxAnswer>,
    code: Option<i32>,
) -> std::thread::JoinHandle<(SandboxRequest, usize)> {
    std::thread::spawn(move || {
        let mut lines = Lines::new(stream);
        let line = lines.next(Wait::Forever).unwrap().unwrap();
        let ServiceRequest::Run(request) = serde_json::from_slice(&line.text).unwrap() else {
            panic!("another request");
        };
        for answer in answers {
            send_line(lines.stream(), &answer, &[]).unwrap();
        }
        if let Some(code) = code {
            assert!(lines.next(Wait::Forever).unwrap().is_none());
            send_line(lines.stream(), &SandboxAnswer::Ended { code }, &[]).unwrap();
        }
        (*request, line.descriptors.len())
    })
}

#[test]
fn a_sandbox_runs_until_it_is_killed() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let ruvi = ruvi(theirs, vec![SandboxAnswer::Started {}], Some(137));
    let files = Files {
        stdout: Some(tempfile::tempfile().unwrap().into()),
        ..Files::default()
    };
    let request = SandboxRequest {
        program: "true".to_owned(),
        stdin: true,
        ..SandboxRequest::default()
    };
    let mut sandbox = Sandbox::start_over(ours, request, &files).unwrap();
    assert_eq!(sandbox.try_wait().unwrap(), None);
    sandbox.kill().unwrap();
    assert_eq!(sandbox.wait().unwrap(), 137);
    assert_eq!(sandbox.try_wait().unwrap(), Some(137));
    let (request, sent) = ruvi.join().unwrap();
    assert_eq!((request.stdin, request.stdout, sent), (false, true, 1));
}

#[test]
fn a_refusal_says_why() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let reason = "no".to_owned();
    let ruvi = ruvi(theirs, vec![SandboxAnswer::Refused { reason }], None);
    let refused = Sandbox::start_over(ours, SandboxRequest::default(), &Files::default());
    assert!(matches!(refused, Err(StartError::Refused(reason)) if reason == "no"));
    ruvi.join().unwrap();
}

#[test]
fn a_program_that_never_ran_has_no_exit_code() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let reason = "no such program".to_owned();
    let answers = vec![SandboxAnswer::Started {}, SandboxAnswer::Failed { reason }];
    let ruvi = ruvi(theirs, answers, None);
    let mut sandbox =
        Sandbox::start_over(ours, SandboxRequest::default(), &Files::default()).unwrap();
    ruvi.join().unwrap();
    // Every time it is asked.
    for _ in 0..2 {
        let error = sandbox.wait().unwrap_err();
        assert!(matches!(&error, WaitError::NotStarted(why) if why == "no such program"));
        assert!(sandbox.try_wait().is_err());
    }
}

#[test]
fn a_ruvi_that_goes_away_is_an_error() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let ruvi = ruvi(theirs, vec![SandboxAnswer::Started {}], None);
    let mut sandbox =
        Sandbox::start_over(ours, SandboxRequest::default(), &Files::default()).unwrap();
    ruvi.join().unwrap();
    assert!(matches!(sandbox.wait(), Err(WaitError::Io(_))));
}

#[test]
fn the_wire_format() {
    let line = r#"{"method":"sandbox/run","params":{"program":"cargo","workingDir":"/w","mounts":[{"dest":"/w/.git"}],"limits":{"cpuSeconds":3}}}"#;
    let ServiceRequest::Run(request) = serde_json::from_str(line).unwrap() else {
        panic!("another request");
    };
    assert_eq!(request.limits.cpu_seconds, Some(3));
    assert_eq!(request.mounts[0].source, None);
    let answer = serde_json::to_string(&SandboxAnswer::Started {}).unwrap();
    assert_eq!(answer, r#"{"method":"sandbox/started","params":{}}"#);
    let reason = "no".to_owned();
    let answer = serde_json::to_string(&SandboxAnswer::Failed { reason }).unwrap();
    assert_eq!(
        answer,
        r#"{"method":"sandbox/failed","params":{"reason":"no"}}"#
    );
    // A limit that this Ruvi doesn't know must not be dropped in silence.
    for unknown in [
        r#"{"method":"sandbox/run","params":{"program":"a","workingDir":"/","x":1}}"#,
        r#"{"method":"sandbox/run","params":{"program":"a","workingDir":"/","limits":{"x":1}}}"#,
        r#"{"method":"sandbox/else","params":{}}"#,
        r#"{"method":"sandbox/run","params":{"program":"a","workingDir":"/"},"x":1}"#,
    ] {
        assert!(serde_json::from_str::<ServiceRequest>(unknown).is_err());
    }
}

#[test]
fn work_is_said_for_as_long_as_it_is_kept() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("services.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let at_work = AtWork::start(&socket).unwrap();
    let mut lines = Lines::new(listener.accept().unwrap().0);
    let line = lines.next(Wait::Forever).unwrap().unwrap();
    assert_eq!(line.text, br#"{"method":"service/work","params":{}}"#);
    drop(at_work);
    assert!(lines.next(Wait::Forever).unwrap().is_none());
}
