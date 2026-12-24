//! Hostile messages to the real GPU process (ADR 0060 sections 2 and 11):
//! a raw socket speaks the protocol like a hostile page's channel. Each
//! case ends only what the ADR says (the channel, or the context), the
//! process stays up, and the other channels keep working.
//!
//! The process is `swb --gpu-process` of this test build, on llvmpipe
//! (`HostConfig::for_tests` gives the environment). Run with `just
//! check-webgl`.

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use swb_gpu_ipc::{
    Area, BUILD_ID, COMMAND_BUFFER_SIZE, ContextAttributes, Error, HostConfig, PROTOCOL_VERSION,
    Received, SharedFile, ToBrowser, ToGpu, frame_image_size, receive, send,
};

/// The most contexts and channels of one GPU process.
const LIMIT: u32 = 64;

/// A GPU process with the raw control socket.
struct Gpu {
    child: Child,
    control: UnixStream,
    /// macOS: the GPU process's ends of the channel sockets. macOS damages
    /// a socket in transit whose sender has closed it (ADR 0179 section
    /// 7), so the test keeps them. The GPU process ends a channel with a
    /// shutdown, which these copies do not hide.
    #[cfg(target_os = "macos")]
    sent: std::cell::RefCell<Vec<UnixStream>>,
}

/// The renderer of the tests.
const RENDERER: &str = if cfg!(target_os = "macos") {
    "Apple Software Renderer"
} else {
    "llvmpipe"
};

impl Gpu {
    /// Starts the process (with or without `--gpu-test-commands`) and does
    /// the handshake.
    fn start(test_commands: bool) -> Gpu {
        let mut config = HostConfig::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))));
        config.test_commands = test_commands;
        let (control, theirs) = UnixStream::pair().expect("a socket pair");
        let mut command = Command::new(&config.binary);
        command.args(["--gpu-process", "--ipc-fd", "0"]);
        if test_commands {
            command.arg("--gpu-test-commands");
        }
        let child = command
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .envs(config.env.iter().map(|(k, v)| (k, v)))
            .spawn()
            .expect("the GPU process starts");
        let gpu = Gpu {
            child,
            control,
            #[cfg(target_os = "macos")]
            sent: std::cell::RefCell::default(),
        };
        gpu.control
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("a timeout");
        send(
            &gpu.control,
            &ToGpu::Hello {
                version: PROTOCOL_VERSION,
                build_id: BUILD_ID,
            },
            &[],
        )
        .expect("Hello");
        let hello: Received<ToBrowser> = receive(&gpu.control).expect("its Hello");
        assert!(matches!(hello.message, ToBrowser::Hello { .. }));
        let ready: Received<ToBrowser> = receive(&gpu.control).expect("Ready");
        match ready.message {
            ToBrowser::Ready(ready) => assert!(ready.renderer.contains(RENDERER)),
            other => panic!("{other:?} instead of Ready"),
        }
        gpu
    }

    /// Opens a channel with the id `channel`.
    fn open(&self, channel: u32) -> UnixStream {
        let (mine, theirs) = UnixStream::pair().expect("a socket pair");
        send(&self.control, &ToGpu::Open { channel }, &[theirs.as_fd()]).expect("Open");
        #[cfg(target_os = "macos")]
        self.sent.borrow_mut().push(theirs);
        mine.set_read_timeout(Some(Duration::from_secs(30)))
            .expect("a timeout");
        mine
    }

    /// True while the process runs (and has not ended on its own).
    fn alive(&mut self) -> bool {
        self.child.try_wait().expect("try_wait").is_none()
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// True if the GPU process ended the channel: the next read gives the end
/// of the stream (it shuts the socket down).
fn ended(channel: &UnixStream) -> bool {
    match receive::<ToBrowser>(channel) {
        Err(Error::Closed) => true,
        Err(Error::Io(e)) => e.kind() == std::io::ErrorKind::ConnectionReset,
        Ok(_) | Err(_) => false,
    }
}

/// Makes a context of 1 x 1 and gives the answer's result.
fn create(channel: &UnixStream, context: u32) -> Result<(), String> {
    let frame = SharedFile::create("hostile-frame", frame_image_size(1, 1)).expect("a frame file");
    send(
        channel,
        &ToGpu::CreateContext {
            context,
            attributes: ContextAttributes::default(),
            width: 1,
            height: 1,
        },
        &[frame.fd()],
    )
    .expect("CreateContext");
    let answer: Received<ToBrowser> = receive(channel).expect("ContextCreated");
    match answer.message {
        ToBrowser::ContextCreated { context: c, result } => {
            assert_eq!(c, context);
            result
        }
        other => panic!("{other:?} instead of ContextCreated"),
    }
}

/// True if a present of the context works on the channel.
fn presents(channel: &UnixStream, context: u32, sequence: u64) -> bool {
    send(channel, &ToGpu::Present { context, sequence }, &[]).is_ok()
        && matches!(
            receive::<ToBrowser>(channel).map(|r| r.message),
            Ok(ToBrowser::Presented { sequence: s, .. }) if s == sequence
        )
}

/// A channel that works: a context and a present.
fn works(channel: &UnixStream, context: u32) -> bool {
    create(channel, context).is_ok() && presents(channel, context, 1)
}

/// A memfd with sealing allowed, not sealed.
#[cfg(not(target_os = "macos"))]
fn unsealed(len: u64) -> OwnedFd {
    let fd = rustix::fs::memfd_create(
        "hostile",
        rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
    )
    .expect("a memfd");
    rustix::fs::ftruncate(&fd, len).expect("a size");
    fd
}

/// macOS has no memfd and no seals: a file that its owner can truncate is
/// a regular file (here one without a name), which the GPU process refuses
/// as it refuses a memfd without seals (ADR 0179 section 4).
#[cfg(target_os = "macos")]
fn unsealed(len: u64) -> OwnedFd {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("hostile-unsealed-{}-{len}", std::process::id()));
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .expect("a temporary file");
    std::fs::remove_file(&path).expect("the name goes");
    file.set_len(len).expect("a size");
    file.into()
}

fn command_buffer(len: u64) -> ToGpu {
    ToGpu::NewArea {
        area: Area::CommandBuffer(0),
        len,
    }
}

#[test]
fn bad_files_and_bad_messages_end_their_channel_only() {
    let mut gpu = Gpu::start(false);
    let good = gpu.open(1);
    assert!(works(&good, 1));

    // A file that is not a memfd.
    let channel = gpu.open(2);
    let null = std::fs::File::open("/dev/null").expect("/dev/null");
    send(
        &channel,
        &command_buffer(COMMAND_BUFFER_SIZE),
        &[null.as_fd()],
    )
    .expect("send");
    assert!(ended(&channel), "a file that is not a memfd");

    // A memfd without seals.
    let channel = gpu.open(3);
    let fd = unsealed(COMMAND_BUFFER_SIZE);
    send(
        &channel,
        &command_buffer(COMMAND_BUFFER_SIZE),
        &[fd.as_fd()],
    )
    .expect("send");
    assert!(ended(&channel), "an unsealed memfd");

    // A sealed file of another size than the message says.
    let channel = gpu.open(4);
    let file = SharedFile::create("hostile", COMMAND_BUFFER_SIZE * 2).expect("a file");
    send(&channel, &command_buffer(COMMAND_BUFFER_SIZE), &[file.fd()]).expect("send");
    assert!(ended(&channel), "a file of the wrong size");

    // A flush without a command buffer.
    let channel = gpu.open(5);
    send(
        &channel,
        &ToGpu::Flush {
            buffer: 0,
            len: 16,
            sequence: 1,
        },
        &[],
    )
    .expect("send");
    assert!(ended(&channel), "a flush without an area");

    // A context id that does not exist.
    let channel = gpu.open(6);
    send(
        &channel,
        &ToGpu::Present {
            context: 7,
            sequence: 1,
        },
        &[],
    )
    .expect("send");
    assert!(ended(&channel), "an unknown context");

    // The id of another channel's context.
    let channel = gpu.open(7);
    send(
        &channel,
        &ToGpu::Present {
            context: 1,
            sequence: 1,
        },
        &[],
    )
    .expect("send");
    assert!(ended(&channel), "a context of another channel");

    // Context id 0 ("every context" in ContextLost).
    let channel = gpu.open(8);
    let frame = SharedFile::create("hostile-frame", frame_image_size(1, 1)).expect("a frame file");
    send(
        &channel,
        &ToGpu::CreateContext {
            context: 0,
            attributes: ContextAttributes::default(),
            width: 1,
            height: 1,
        },
        &[frame.fd()],
    )
    .expect("send");
    assert!(ended(&channel), "context id 0");

    // A test command without --gpu-test-commands.
    let channel = gpu.open(9);
    send(&channel, &ToGpu::TestCrash, &[]).expect("send");
    assert!(ended(&channel), "TestCrash without --gpu-test-commands");

    // Nothing of that touched the process or the good channel.
    assert!(gpu.alive(), "the process stays up");
    assert!(presents(&good, 1, 2), "the good channel still works");
    let fresh = gpu.open(10);
    assert!(works(&fresh, 1));
}

#[test]
fn the_context_limit_ends_the_context_only() {
    let mut gpu = Gpu::start(false);
    let first = gpu.open(1);
    let second = gpu.open(2);
    for context in 1..=LIMIT / 2 {
        assert_eq!(create(&first, context), Ok(()));
        assert_eq!(create(&second, context), Ok(()));
    }
    // The 65th context fails; its channel and the others go on.
    let refused = create(&first, LIMIT / 2 + 1);
    assert!(refused.is_err(), "{refused:?}");
    assert!(presents(&first, 1, 1), "the channel of the refused context");
    assert!(presents(&second, 1, 1));
    assert!(gpu.alive());
}

#[test]
fn a_second_open_of_an_id_does_not_end_the_first_channel() {
    let mut gpu = Gpu::start(false);
    let original = gpu.open(5);
    assert!(works(&original, 1));
    let duplicate = gpu.open(5);
    assert!(ended(&duplicate), "the duplicate ends");
    assert!(presents(&original, 1, 2), "the original goes on");
    assert!(gpu.alive());
}

#[test]
fn the_channel_limit_ends_the_new_channel_only() {
    let mut gpu = Gpu::start(false);
    let channels: Vec<UnixStream> = (1..=LIMIT).map(|id| gpu.open(id)).collect();
    let extra = gpu.open(LIMIT + 1);
    assert!(ended(&extra), "the 65th channel ends");
    assert!(works(&channels[0], 1), "the first channel works");
    assert!(works(&channels[LIMIT as usize - 1], 1), "the last one too");
    assert!(gpu.alive());
    // A channel that ends makes room for a new one.
    drop(channels);
    let mut again = None;
    for _ in 0..100 {
        let channel = gpu.open(LIMIT + 2);
        if create(&channel, 1).is_ok() {
            again = Some(channel);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(again.is_some(), "closed channels free their place");
}

/// A page that does not read its answers while the process presents in a
/// loop: its channel ends alone (the GL thread never blocks on its socket),
/// and the other channel keeps working.
#[test]
fn a_channel_that_does_not_read_ends_alone() {
    let mut gpu = Gpu::start(false);
    let deaf = gpu.open(1);
    let other = gpu.open(2);
    assert_eq!(create(&deaf, 1), Ok(()));
    assert!(works(&other, 1));
    // Both channels answered: the GPU process holds its ends, and the
    // copies go, as in the browser (`Link::peer_has_its_end` of
    // `swb-gpu-ipc`). While a copy of the GPU process's end is open, macOS
    // does not fail a send to a socket that the GPU process shut down.
    #[cfg(target_os = "macos")]
    gpu.sent.borrow_mut().clear();
    let mut ended_at = None;
    for sequence in 1..=500_000u64 {
        let sent = send(
            &deaf,
            &ToGpu::Present {
                context: 1,
                sequence,
            },
            &[],
        );
        if sent.is_err() {
            ended_at = Some(sequence);
            break;
        }
        if sequence % 1000 == 0 {
            assert!(presents(&other, 1, sequence), "the other channel works");
        }
    }
    assert!(ended_at.is_some(), "the GPU process ended the deaf channel");
    assert!(gpu.alive());
    assert!(presents(&other, 1, 3), "the other channel works");
}
