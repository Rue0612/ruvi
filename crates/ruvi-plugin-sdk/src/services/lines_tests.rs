use std::fs::File;
use std::io::{Read, Seek};
use std::os::fd::AsFd;

use super::*;

fn pair() -> (UnixStream, Lines) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    (ours, Lines::new(theirs))
}

fn soon() -> Wait {
    Wait::Until(Instant::now() + Duration::from_secs(10))
}

fn temp_file(text: &str) -> File {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(text.as_bytes()).unwrap();
    file.rewind().unwrap();
    file
}

#[test]
fn a_line_brings_its_open_files_in_order() {
    let (ours, mut lines) = pair();
    let files = [temp_file("one"), temp_file("two")];
    send_line(&ours, &"hello", &[files[0].as_fd(), files[1].as_fd()]).unwrap();
    let line = lines.next(soon()).unwrap().unwrap();
    assert_eq!(line.text, b"\"hello\"");
    let texts: Vec<String> = line
        .descriptors
        .into_iter()
        .map(|fd| {
            let flags = rustix::io::fcntl_getfd(&fd).unwrap();
            assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
            let mut text = String::new();
            File::from(fd).read_to_string(&mut text).unwrap();
            text
        })
        .collect();
    assert_eq!(texts, ["one", "two"]);
}

#[test]
fn a_long_line_and_the_one_after_it_arrive_whole() {
    let (ours, mut lines) = pair();
    let long = "x".repeat(MAX_LINE_LEN / 2);
    let sent = long.clone();
    let writer = std::thread::spawn(move || {
        send_line(&ours, &sent, &[]).unwrap();
        send_line(&ours, &"next", &[]).unwrap();
    });
    let first = lines.next(soon()).unwrap().unwrap();
    assert_eq!(first.text.len(), long.len() + 2);
    assert_eq!(lines.next(soon()).unwrap().unwrap().text, b"\"next\"");
    assert!(lines.next(soon()).unwrap().is_none());
    writer.join().unwrap();
}

#[test]
fn a_line_without_an_end_stops_at_the_limit() {
    let (mut ours, mut lines) = pair();
    let writer = std::thread::spawn(move || {
        let block = [b'x'; CHUNK_LEN];
        while ours.write_all(&block).is_ok() {}
    });
    let error = lines.next(soon()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    drop(lines);
    writer.join().unwrap();
}

#[test]
fn a_slow_or_cut_line_is_an_error() {
    let (mut ours, mut lines) = pair();
    ours.write_all(b"half").unwrap();
    let until = Wait::Until(Instant::now() + Duration::from_millis(50));
    assert_eq!(lines.next(until).unwrap_err().kind(), ErrorKind::TimedOut);
    let now = lines.next(Wait::Now).unwrap_err();
    assert_eq!(now.kind(), ErrorKind::WouldBlock);
    drop(ours);
    let cut = lines.next(soon()).unwrap_err();
    assert_eq!(cut.kind(), ErrorKind::InvalidData);
}

/// Sends `text` with `count` copies of one open file, past [`send_line`]'s
/// own checks.
fn send_raw(stream: &UnixStream, text: &[u8], file: &File, count: usize) {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(16))];
    let mut beside = SendAncillaryBuffer::new(&mut space);
    let files = vec![file.as_fd(); count];
    assert!(beside.push(SendAncillaryMessage::ScmRights(&files)));
    sendmsg(
        stream,
        &[IoSlice::new(text)],
        &mut beside,
        SendFlags::empty(),
    )
    .unwrap();
}

#[test]
fn too_many_open_files_are_refused_and_closed() {
    let (reader, writer) = std::io::pipe().unwrap();
    let writer = File::from(OwnedFd::from(writer));
    for (parts, each) in [(1, MAX_DESCRIPTORS + 1), (1, 16), (2, 2)] {
        let (ours, mut lines) = pair();
        for _ in 0..parts {
            send_raw(&ours, b"x", &writer, each);
        }
        let error = lines.next(soon()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData, "{parts} x {each}");
    }
    // The pipe ends only once every copy is closed.
    drop(writer);
    let mut reader = File::from(OwnedFd::from(reader));
    assert_eq!(reader.read(&mut [0]).unwrap(), 0);
}

#[test]
fn open_files_belong_to_one_line() {
    let (ours, mut lines) = pair();
    send_raw(&ours, b"\"a\"\n\"b\"\n", &temp_file(""), 1);
    let error = lines.next(soon()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}
