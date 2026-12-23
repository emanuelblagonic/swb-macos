//! Messages and descriptors over a Unix socket pair inside one test
//! process (ADR 0060 section 11; the child process is step 5a2): the
//! round trip of a message with a shared file, and the hostile frames
//! (a header over 64 KiB, a message cut short, too many or too few
//! descriptors, an unknown kind, a file without seals or of another size).

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::thread;

use swb_gpu_ipc::{
    Area, BUILD_ID, Error, Message, PROTOCOL_VERSION, SharedFile, ToBrowser, ToGpu,
    check_received_file, receive, receive_frame, send, send_frame, send_raw,
};

fn pair() -> (UnixStream, UnixStream) {
    UnixStream::pair().expect("a socket pair in tests")
}

#[test]
fn a_message_brings_its_shared_file() {
    let (browser, gpu) = pair();
    let area = SharedFile::create("swb-test", 1 << 20).expect("memfd");
    area.write_at(100, b"swb").expect("in range");
    send(
        &browser,
        &ToGpu::Hello {
            version: PROTOCOL_VERSION,
            build_id: BUILD_ID,
        },
        &[],
    )
    .expect("send");
    let message = ToGpu::NewArea {
        area: Area::Transfer,
        len: 1 << 20,
    };
    send(&browser, &message, &[area.fd()]).expect("send");
    let hello = receive::<ToGpu>(&gpu).expect("receive");
    assert_eq!(
        hello.message,
        ToGpu::Hello {
            version: 1,
            build_id: BUILD_ID
        }
    );
    assert!(hello.files.is_empty());
    let received = receive::<ToGpu>(&gpu).expect("receive");
    assert_eq!(received.message, message);
    let [file]: [OwnedFd; 1] = received.files.try_into().expect("one file");
    check_received_file(&file, 1 << 20).expect("sealed, of the announced size");
    // The received descriptor is closed on exec.
    let flags = rustix::io::fcntl_getfd(&file).expect("flags");
    assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
    let mut out = [0u8; 3];
    #[cfg(not(target_os = "macos"))]
    rustix::io::pread(&file, &mut out, 100).expect("read");
    // macOS: a shared memory object is read through a mapping (ADR 0179).
    #[cfg(target_os = "macos")]
    swb_gl_ffi::SharedMapping::map(file, 1 << 20)
        .expect("map")
        .read(100, &mut out)
        .expect("read");
    assert_eq!(&out, b"swb");
    // The other way.
    send(&gpu, &ToBrowser::Completed { sequence: 9 }, &[]).expect("send");
    assert_eq!(
        receive::<ToBrowser>(&browser).expect("receive").message,
        ToBrowser::Completed { sequence: 9 }
    );
}

#[test]
fn a_full_payload_passes_the_socket_buffer() {
    let (browser, gpu) = pair();
    let log = "x".repeat(30 << 10);
    let message = ToBrowser::ProgramFailed {
        context: 1,
        program: 2,
        shader_log: log.clone(),
        link_log: log,
    };
    let sent = message.clone();
    let writer = thread::spawn(move || {
        for _ in 0..20 {
            send(&gpu, &sent, &[]).expect("send");
        }
    });
    for _ in 0..20 {
        assert_eq!(
            receive::<ToBrowser>(&browser).expect("receive").message,
            message
        );
    }
    writer.join().expect("the writer ends");
}

/// The error of receiving a `ToGpu` after `write` wrote to the other end
/// (and closed it).
fn receive_error(write: impl FnOnce(&UnixStream)) -> Error {
    let (browser, gpu) = pair();
    write(&browser);
    drop(browser);
    match receive::<ToGpu>(&gpu) {
        Ok(received) => panic!("no error: {:?}", received.message),
        Err(error) => error,
    }
}

/// A hostile case: its name, what it writes, and the expected error.
type Case = (
    &'static str,
    Box<dyn FnOnce(&UnixStream)>,
    fn(&Error) -> bool,
);

/// macOS has no memfd: a regular file without a name, which is a file
/// "without seals" there too (its owner can truncate it; ADR 0179).
#[cfg(target_os = "macos")]
fn memfd() -> OwnedFd {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "swb-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let path = std::env::temp_dir().join(name);
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .expect("a temporary file");
    std::fs::remove_file(&path).expect("unlink");
    OwnedFd::from(file)
}

#[cfg(not(target_os = "macos"))]
fn memfd() -> OwnedFd {
    rustix::fs::memfd_create("swb-test", rustix::fs::MemfdFlags::CLOEXEC).expect("memfd")
}

#[test]
#[allow(clippy::too_many_lines, reason = "one block per hostile case")]
fn hostile_frames_give_their_errors() {
    let open = ToGpu::Open { channel: 1 }.encode().expect("encodes");
    let open_kind = ToGpu::Open { channel: 1 }.kind();
    let flush = ToGpu::Flush {
        buffer: 0,
        len: 0,
        sequence: 0,
    };
    let flush_bytes = flush.encode().expect("encodes");
    let cases: Vec<Case> = vec![
        (
            "nothing: the socket closed between messages",
            Box::new(|_| {}),
            |e| matches!(e, Error::Closed),
        ),
        (
            "a header that announces 64 KiB + 1",
            Box::new(|s| send_raw(s, 6, (64 << 10) + 1, &[], &[]).expect("send")),
            |e| matches!(e, Error::PayloadTooLarge(65537)),
        ),
        (
            "a header that announces 4 GiB",
            Box::new(|s| send_raw(s, 6, u32::MAX, &[], &[]).expect("send")),
            |e| matches!(e, Error::PayloadTooLarge(_)),
        ),
        (
            "a message cut short",
            Box::new(|s| send_raw(s, 6, 13, &[0; 5], &[]).expect("send")),
            |e| {
                matches!(
                    e,
                    Error::Truncated {
                        needed: 13,
                        available: 5
                    }
                )
            },
        ),
        (
            "a header cut short",
            Box::new(|s| rustix::io::write(s, &[6, 0, 0]).map(drop).expect("write")),
            |e| {
                matches!(
                    e,
                    Error::Truncated {
                        needed: 8,
                        available: 3
                    }
                )
            },
        ),
        (
            "an unknown kind",
            Box::new(|s| send_frame(s, 4242, &[], &[]).expect("send")),
            |e| matches!(e, Error::UnknownMessage(4242)),
        ),
        (
            "a payload that does not decode",
            Box::new(|s| send_frame(s, 6, &[0, 1], &[]).expect("send")),
            |e| matches!(e, Error::Truncated { .. }),
        ),
        (
            "a descriptor with a message that has none",
            Box::new(move |s| {
                let file = memfd();
                send_frame(s, 6, &flush_bytes, &[file.as_fd()]).expect("send");
            }),
            |e| {
                matches!(
                    e,
                    Error::Descriptors {
                        expected: 0,
                        received: 1
                    }
                )
            },
        ),
        (
            "no descriptor with a message that has one",
            Box::new({
                let open = open.clone();
                move |s| send_frame(s, open_kind, &open, &[]).expect("send")
            }),
            |e| {
                matches!(
                    e,
                    Error::Descriptors {
                        expected: 1,
                        received: 0
                    }
                )
            },
        ),
        (
            "two descriptors with a message that has one",
            Box::new({
                let open = open.clone();
                move |s| {
                    let (a, b) = (memfd(), memfd());
                    send_frame(s, open_kind, &open, &[a.as_fd(), b.as_fd()]).expect("send");
                }
            }),
            |e| {
                matches!(
                    e,
                    Error::Descriptors {
                        expected: 1,
                        received: 2
                    }
                )
            },
        ),
        (
            "more descriptors than the receive buffer holds",
            Box::new({
                let open = open.clone();
                move |s| {
                    let files: Vec<OwnedFd> = (0..32).map(|_| memfd()).collect();
                    let borrowed: Vec<BorrowedFd<'_>> = files.iter().map(AsFd::as_fd).collect();
                    send_frame(s, open_kind, &open, &borrowed).expect("send");
                }
            }),
            |e| matches!(e, Error::TooManyDescriptors),
        ),
    ];
    for (name, write, expected) in cases {
        let error = receive_error(write);
        assert!(expected(&error), "{name}: {error:?}");
    }
    // The sender refuses what the receiver would.
    let (browser, _gpu) = pair();
    assert!(matches!(
        send(&browser, &ToGpu::Open { channel: 1 }, &[]),
        Err(Error::Descriptors { .. })
    ));
    assert!(matches!(
        send_frame(&browser, 6, &vec![0; (64 << 10) + 1], &[]),
        Err(Error::PayloadTooLarge(_))
    ));
}

#[test]
fn a_stream_goes_on_after_a_frame_with_extra_descriptors() {
    // The frame layer gives the frame and its descriptors; the message
    // layer rejects them. The descriptors are closed when dropped.
    let (browser, gpu) = pair();
    let file = memfd();
    send_frame(
        &browser,
        7,
        &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[file.as_fd()],
    )
    .expect("send");
    send(&browser, &ToGpu::DestroyContext { context: 3 }, &[]).expect("send");
    let (kind, payload, files) = receive_frame(&gpu).expect("a frame");
    assert_eq!((kind, payload.len(), files.len()), (7, 12, 1));
    assert_eq!(
        receive::<ToGpu>(&gpu).expect("the next message").message,
        ToGpu::DestroyContext { context: 3 }
    );
}

#[test]
fn received_files_without_seals_or_of_another_size_are_refused() {
    let (browser, gpu) = pair();
    let unsealed = memfd();
    rustix::fs::ftruncate(&unsealed, 1 << 20).expect("size");
    let small = SharedFile::create("swb-test", 1 << 20).expect("memfd");
    for file in [unsealed.as_fd(), small.fd()] {
        send(
            &browser,
            &ToGpu::NewArea {
                area: Area::Read,
                len: 2 << 20,
            },
            &[file],
        )
        .expect("send");
    }
    let first = receive::<ToGpu>(&gpu).expect("a message");
    assert!(matches!(
        check_received_file(&first.files[0], 2 << 20),
        Err(Error::NotSealed)
    ));
    let second = receive::<ToGpu>(&gpu).expect("a message");
    assert!(matches!(
        check_received_file(&second.files[0], 2 << 20),
        Err(Error::FileSize {
            expected: 0x20_0000,
            actual: 0x10_0000
        })
    ));
}
