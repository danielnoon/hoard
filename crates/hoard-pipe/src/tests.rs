//! Each of what the design asks of the pipe (docs/design/windows.md, "The local pipe").
//! They run in CI's `windows` job alone.

use std::os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::Poll;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_SUCCESS};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetSecurityInfo, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl,
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, RevertToSelf, SE_DACL_PROTECTED,
    SECURITY_IMPERSONATION_LEVEL, SecurityIdentification, TOKEN_QUERY, TokenImpersonationLevel,
};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, OpenThreadToken};

use super::*;
use crate::open::owned_by;
use crate::user::{Local, OnlyThisUser, User};

/// A bound that turns a hang into a failure; nothing is measured against it.
const HANG: Duration = Duration::from_secs(60);

/// `ACCESS_ALLOWED_ACE_TYPE`, as an entry's header holds it.
const ALLOWED: u8 = 0;

/// A pipe's name that no other test has.
fn a_name() -> OsString {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{PREFIX}hoard-pipe-test-{}-{n}", std::process::id()).into()
}

async fn open_own(name: &OsStr) -> Client {
    open(name, &PipeServer::SameUser, HANG).await.unwrap()
}

/// A pipe as a program that is not Hoard makes one, with none of `Listener`'s care. An
/// administrator's belongs to the administrators and not to the user.
fn plain_pipe(name: &OsStr) -> NamedPipeServer {
    ServerOptions::new()
        .first_pipe_instance(true)
        .create(name)
        .unwrap()
}

/// This user's pipe, one instance of it, which clients on other machines can reach.
fn own_pipe(name: &OsStr) -> NamedPipeServer {
    let security = OnlyThisUser::new().unwrap();
    let mut attributes = security.attributes();
    // SAFETY: `attributes` and what it points at outlive the call.
    unsafe {
        ServerOptions::new()
            .reject_remote_clients(false)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast())
    }
    .unwrap()
}

/// What `server` reads until its client ends the connection, which it must.
async fn read_until_ended(mut server: impl tokio::io::AsyncRead + Unpin) -> Vec<u8> {
    let mut read = Vec::new();
    let ended = tokio::time::timeout(HANG, server.read_to_end(&mut read));
    // An end and an error are both an end.
    let _ = ended.await.expect("the client ended the connection");
    read
}

#[test]
fn a_librarys_name_is_a_hash_of_its_path_however_it_is_spelled() {
    let root = std::env::temp_dir().join(format!("hoard-pipe-{}", std::process::id()));
    let (one, two) = (root.join("Library One"), root.join("Library Two"));
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(&two).unwrap();
    let name_of = |path: &Path| name(path).unwrap().into_string().unwrap();
    let found = name_of(&one);
    let hash = found.strip_prefix(r"\\.\pipe\hoard-").expect(&found);
    assert_eq!(hash.len(), 32, "{found}");
    assert!(hash.bytes().all(|c| c.is_ascii_hexdigit()), "{found}");
    assert!(is_pipe(found.as_ref()));

    assert_eq!(name_of(&root.join("LIBRARY one")), found);
    assert_eq!(name_of(&two.join("..").join("Library One")), found);
    assert_ne!(name_of(&two), found);
    let missing = name(&root.join("none")).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn only_a_local_pipes_name_is_one() {
    for name in [
        r"\\.\pipe\",
        r"\\.\pipe",
        r"\\server\pipe\x",
        // Windows makes a file's path of the first two.
        r"\\.\pipe\..\C:\file",
        r"\\.\pipe\../C:/file",
        r"\\.\pipe\a\b",
        r"C:\x",
        "x",
        "",
    ] {
        assert!(!is_pipe(name.as_ref()), "{name}");
    }
}

#[tokio::test]
async fn the_pipe_is_its_users_and_open_to_nobody_else() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    // The first instance, and one made after it.
    let _client = open_own(&name).await;
    let first = listener.accept().await;
    let _another = open_own(&name).await;
    let later = listener.accept().await;
    let user = User::current().unwrap();
    for pipe in [&first.pipe, &later.pipe] {
        let mut owner: PSID = null_mut();
        let mut access: *mut ACL = null_mut();
        let mut descriptor = null_mut();
        // SAFETY: the handle is open while `pipe` is borrowed, and the pointers given are
        // places to write what is asked for.
        let result = unsafe {
            GetSecurityInfo(
                pipe.as_raw_handle(),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut access,
                null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(result, ERROR_SUCCESS);
        let descriptor = Local(descriptor);
        // A null list would let everyone in.
        assert!(!owner.is_null() && !access.is_null());
        // SAFETY: `owner` is a SID in `descriptor`, which is not freed yet.
        assert!(unsafe { user.is(owner) });

        let (mut control, mut revision) = (0, 0);
        // SAFETY: `descriptor` is valid, and the others are places to write numbers.
        check(unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) })
            .unwrap();
        assert_ne!(control & SE_DACL_PROTECTED, 0, "it inherits");

        // SAFETY: `access` is an access list in `descriptor`, which is not freed yet.
        assert_eq!(unsafe { (*access).AceCount }, 1);
        let mut entry = null_mut();
        // SAFETY: the list has an entry 0, and `entry` is a place to write a pointer.
        check(unsafe { GetAce(access, 0, &mut entry) }).unwrap();
        let entry: *const ACCESS_ALLOWED_ACE = entry.cast();
        // SAFETY: every entry begins with a header; one of this type is an
        // `ACCESS_ALLOWED_ACE`, whose SID begins at `SidStart`.
        unsafe {
            assert_eq!((*entry).Header.AceType, ALLOWED);
            assert!(user.is((&raw const (*entry).SidStart).cast_mut().cast()));
        }
    }
}

#[tokio::test]
async fn a_client_from_another_machine_is_refused() {
    let remote = |name: &OsStr| {
        let name = name.to_str().unwrap();
        let name = name.replacen(r"\\.\", r"\\127.0.0.1\", 1);
        ClientOptions::new().open(name)
    };
    // The same pipe without the refusal, which shows that this machine can be reached so.
    let open_to_all = a_name();
    let _server = own_pipe(&open_to_all);
    remote(&open_to_all).expect("this machine serves pipes over the network");

    let name = a_name();
    let _listener = Listener::first(&name).unwrap();
    let error = remote(&name).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
    open_own(&name).await;
}

#[tokio::test]
async fn a_name_that_is_taken_is_refused() {
    let name = a_name();
    let _other = plain_pipe(&name);
    let error = Listener::first(&name).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
}

#[tokio::test]
async fn a_second_client_is_answered_while_the_first_is_idle() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    let _idle = open_own(&name).await;
    let _idle_server = listener.accept().await;
    let mut client = open_own(&name).await;
    let mut server = listener.accept().await;
    client.write_all(b"ping").await.unwrap();
    let mut read = [0; 4];
    server.read_exact(&mut read).await.unwrap();
    server.write_all(b"pong").await.unwrap();
    client.read_exact(&mut read).await.unwrap();
    assert_eq!(&read, b"pong");
}

#[tokio::test]
async fn a_wait_for_a_client_that_is_given_up_loses_none() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    {
        let mut accepting = std::pin::pin!(listener.accept());
        std::future::poll_fn(|cx| {
            assert!(accepting.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    let mut client = open_own(&name).await;
    client.write_all(b"here").await.unwrap();
    let mut server = tokio::time::timeout(HANG, listener.accept()).await.unwrap();
    let mut read = [0; 4];
    server.read_exact(&mut read).await.unwrap();
    assert_eq!(&read, b"here");
}

#[tokio::test]
async fn a_client_that_came_and_went_does_not_stop_the_listening() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    drop(open_own(&name).await);
    assert!(read_until_ended(listener.accept().await).await.is_empty());
    let _client = open_own(&name).await;
    tokio::time::timeout(HANG, listener.accept()).await.unwrap();
}

/// Counts what is logged.
struct Logged(Arc<AtomicU32>);

impl tracing::Subscriber for Logged {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.target().starts_with("hoard_pipe")
    }
    fn event(&self, _: &tracing::Event<'_>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test(start_paused = true)]
async fn a_run_of_refusals_is_logged_once() {
    let logged = Arc::new(AtomicU32::new(0));
    let _logging = tracing::subscriber::set_default(Logged(logged.clone()));
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    for run in 1..=2 {
        let _client = open_own(&name).await;
        // No instance can be made of a name that is no pipe's. Many tries, on the paused
        // clock, over two waits as the server's loop makes them.
        listener.name = "not a pipe".into();
        for _ in 0..2 {
            tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap_err();
        }
        assert_eq!(logged.load(Ordering::Relaxed), run);
        listener.name.clone_from(&name);
        listener.accept().await;
    }
}

#[tokio::test]
async fn a_busy_pipe_is_tried_again_up_to_the_limit() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    // Takes the one instance, until the listener accepts it and makes another.
    let _first = open_own(&name).await;
    let busy = open(&name, &PipeServer::SameUser, Duration::ZERO)
        .await
        .unwrap_err();
    assert_eq!(busy.raw_os_error(), Some(ERROR_PIPE_BUSY as i32), "{busy}");
    let (_server, _second) = tokio::join!(listener.accept(), open_own(&name));
}

/// The name is free again only when no connection is left.
async fn freed(name: &OsStr) {
    let freed = async {
        while Listener::first(name).is_err() {
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that a pipe's name is free; HANG bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(HANG, freed)
        .await
        .expect("the name is free");
}

#[tokio::test]
async fn a_connection_dropped_before_its_end_is_ended_though_nobody_reads_it() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    let mut client = open_own(&name).await;
    let mut server = listener.accept().await;
    // More than the pipe holds, so that the write is still in progress.
    server.write_all(&[7; 1 << 20]).await.unwrap();
    drop(server);
    drop(listener);
    // What was not read is gone.
    client.read_to_end(&mut Vec::new()).await.unwrap_err();
    drop(client);
    freed(&name).await;
}

#[tokio::test]
async fn a_connection_dropped_after_its_end_leaves_the_rest_to_read() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    let mut client = open_own(&name).await;
    let mut server = listener.accept().await;
    // As much as the pipe holds, so that the end waits for nobody.
    server.write_all(b"the rest").await.unwrap();
    server.shutdown().await.unwrap();
    drop(server);
    let mut read = Vec::new();
    tokio::time::timeout(HANG, client.read_to_end(&mut read))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read, b"the rest");
}

/// Else the process could exit with the write in progress, which would lose what is left.
#[tokio::test]
async fn an_end_waits_until_the_pipe_has_taken_every_byte() {
    let name = a_name();
    let mut listener = Listener::first(&name).unwrap();
    let mut client = open_own(&name).await;
    let mut server = listener.accept().await;
    // More than the pipe holds.
    let sent = vec![7; 1 << 20];
    server.write_all(&sent).await.unwrap();
    std::future::poll_fn(|cx| {
        assert!(Pin::new(&mut server).poll_shutdown(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    let end = async {
        server.shutdown().await.unwrap();
        drop(server);
    };
    let mut read = Vec::new();
    let both = async { tokio::join!(end, client.read_to_end(&mut read)) };
    tokio::time::timeout(HANG, both).await.unwrap().1.unwrap();
    assert!(read == sent, "{} bytes of {}", read.len(), sent.len());
}

#[tokio::test]
async fn a_client_lets_the_server_identify_it_and_no_more() {
    let name = a_name();
    let mut server = own_pipe(&name);
    let mut client = open_own(&name).await;
    server.connect().await.unwrap();
    // A server may act as its client only once it has read from it.
    client.write_all(b"x").await.unwrap();
    server.read_exact(&mut [0]).await.unwrap();
    assert_eq!(level_given_to(&server), SecurityIdentification);
}

/// How far the server at `pipe` may act as its client.
fn level_given_to(pipe: &NamedPipeServer) -> SECURITY_IMPERSONATION_LEVEL {
    use std::os::windows::io::FromRawHandle;
    // SAFETY: the handle is open while `pipe` is borrowed. This thread acts as the client
    // until `RevertToSelf` below, which nothing between them returns or panics before.
    check(unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) }).unwrap();
    let mut token = null_mut();
    // SAFETY: the pseudo-handle of this thread needs no closing, and `token` is a place to
    // write a handle. Opened as the process, since the client's level may not open it.
    let opened = check(unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) });
    // SAFETY: takes nothing, and ends what began above.
    let reverted = check(unsafe { RevertToSelf() });
    reverted.unwrap();
    opened.unwrap();
    // SAFETY: the call succeeded, so `token` is an open handle, and it is this one's to close.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut level: SECURITY_IMPERSONATION_LEVEL = 0;
    let mut size = 0;
    // SAFETY: `level` has the size the call is told and is what it writes for this class.
    check(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenImpersonationLevel,
            (&raw mut level).cast(),
            size_of_val(&level) as u32,
            &mut size,
        )
    })
    .unwrap();
    level
}

/// A handle to this process.
fn this_process() -> OwnedHandle {
    // SAFETY: the pseudo-handle of this process is always valid; the clone is a real one.
    unsafe { BorrowedHandle::borrow_raw(GetCurrentProcess()) }
        .try_clone_to_owned()
        .unwrap()
}

#[tokio::test]
async fn the_pipe_of_the_process_expected_is_accepted() {
    let name = a_name();
    let _listener = Listener::first(&name).unwrap();
    open(&name, &PipeServer::Process(this_process()), HANG)
        .await
        .unwrap();
}

#[tokio::test]
async fn the_pipe_of_another_process_is_refused_before_a_byte_is_sent() {
    let name = a_name();
    let server = plain_pipe(&name);
    // A process that waits for its input, which ends with the test.
    let mut other = Command::new("cmd")
        .args(["/c", "set /p line="])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let input = other.stdin.take();
    let expected = PipeServer::Process(OwnedHandle::from(other));
    let error = open(&name, &expected, HANG).await.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
    server.connect().await.unwrap();
    assert!(read_until_ended(server).await.is_empty());
    drop(input);
}

#[tokio::test]
async fn a_pipe_of_the_same_users_is_accepted_and_anothers_refused() {
    let name = a_name();
    let _listener = Listener::first(&name).unwrap();
    let client = open_own(&name).await;
    // The refusal is of the comparison alone: there is no second user here.
    owned_by(&client, &User::current().unwrap()).unwrap();
    let system: Vec<u16> = "S-1-5-18\0".encode_utf16().collect();
    let mut sid: PSID = null_mut();
    // SAFETY: the text ends in a NUL, and `sid` is a place to write a pointer.
    check(unsafe { ConvertStringSidToSidW(system.as_ptr(), &mut sid) }).unwrap();
    let sid = Local(sid);
    // SAFETY: `sid` is a valid SID, not freed yet.
    assert!(!unsafe { User::current().unwrap().is(sid.0) });
}
