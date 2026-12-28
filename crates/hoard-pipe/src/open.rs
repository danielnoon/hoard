//! A client's side: opening the pipe, and checking whose it is before anything is sent.

use std::ffi::OsStr;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Duration;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::time::Instant;
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_SUCCESS};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{OWNER_SECURITY_INFORMATION, PSID};
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows_sys::Win32::System::IO::CancelIoEx;
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::GetProcessId;

use crate::check;
use crate::user::{Local, User};

/// How long [`open`] waits between attempts while the pipe is busy.
const RETRY: Duration = Duration::from_millis(10);

/// A client's end of a connection.
pub type Client = NamedPipeClient;

/// Whose pipe a client means to reach.
#[derive(Debug)]
pub enum PipeServer {
    /// One owned by the user this process runs as. Making another user a pipe's owner takes a
    /// privilege that ordinary accounts lack.
    SameUser,
    /// The one of this process, for a client that started the server. Holding the process's
    /// handle is what keeps its number from being given to another.
    Process(OwnedHandle),
}

/// Opens the pipe `name` and checks that it is the `server`'s, before anything can be sent.
/// Must be called inside a tokio runtime.
///
/// While every instance of the pipe is taken this tries again, for up to `within`. A pipe
/// that is another's is [`io::ErrorKind::PermissionDenied`], and one that stayed busy is told
/// by [`is_busy`].
pub async fn open(name: &OsStr, server: &PipeServer, within: Duration) -> io::Result<Client> {
    let deadline = Instant::now() + within;
    loop {
        // The server may learn who its client is, and may not act as them.
        let opened = ClientOptions::new()
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match opened {
            Ok(client) => {
                server.check(&client)?;
                return Ok(client);
            }
            Err(error) if is_busy(&error) && Instant::now() < deadline => {}
            Err(error) => return Err(error),
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: a pipe cannot be waited for without blocking a thread; `within` bounds it"
        )]
        tokio::time::sleep(RETRY).await;
    }
}

/// Whether `error` says that every instance of the pipe is taken.
pub fn is_busy(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
}

/// Cancels the write in progress on `client`, and any read, for a client that is about to be
/// dropped before its exchange is over.
///
/// Closing a pipe does not cancel a write in progress: until the server had read the whole
/// of it, the connection would stay, and the server would read to the end a request that was
/// given up on.
pub fn cancel(client: &Client) {
    // SAFETY: the client's handle is open while it is borrowed, and null means everything in
    // progress on it. What is cancelled still completes, and its memory is kept until then.
    // There is nearly always something to cancel, since mio keeps a read in progress, and a
    // failure changes nothing: the client is dropped all the same.
    //
    // mio 1.2.5 asserts in debug builds that a write that failed moved no bytes (its
    // `write_done`), as a cancelled one had not in CI. Check a mio upgrade against it.
    unsafe { CancelIoEx(client.as_raw_handle(), null()) };
}

impl PipeServer {
    /// Fails unless the pipe `client` is connected to is this server's.
    fn check(&self, client: &Client) -> io::Result<()> {
        match self {
            PipeServer::SameUser => owned_by(client, &User::current()?),
            PipeServer::Process(process) => {
                let mut serving = 0;
                // SAFETY: the client's handle is open while it is borrowed, and `serving` is
                // a place to write a number.
                check(unsafe {
                    GetNamedPipeServerProcessId(client.as_raw_handle(), &mut serving)
                })?;
                // SAFETY: the process's handle is open while it is borrowed.
                let expected = unsafe { GetProcessId(process.as_raw_handle()) };
                if expected == 0 {
                    return Err(io::Error::last_os_error());
                }
                if serving != expected {
                    return Err(refused("the pipe is of another process than the server's"));
                }
                Ok(())
            }
        }
    }
}

/// Fails unless the pipe behind `client` is owned by `user`.
pub(crate) fn owned_by(client: &Client, user: &User) -> io::Result<()> {
    let mut owner: PSID = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the client's handle is open while it is borrowed, `owner` and `descriptor` are
    // places to write pointers, and the call takes null for the parts not asked for.
    let result = unsafe {
        GetSecurityInfo(
            client.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if result != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    // `owner` points into it.
    let _descriptor = Local(descriptor);
    // SAFETY: a non-null `owner` is a valid SID while `_descriptor` is not freed.
    if owner.is_null() || !unsafe { user.is(owner) } {
        return Err(refused("the pipe is another user's"));
    }
    Ok(())
}

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}
