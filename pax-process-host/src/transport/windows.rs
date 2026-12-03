use crate::platform::security::{
    check, current_sid, owned, verify_pipe_owner, with_private_pipe_acl,
};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, WaitNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_UNLIMITED_INSTANCES,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE};
use windows_sys::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};

struct Endpoint {
    name: Vec<u16>,
    sid: String,
}

impl Endpoint {
    fn new(path: &Path) -> io::Result<Self> {
        let sid = current_sid()?;
        // A test or a second state directory gets its own endpoint even under the same token.
        let path = path
            .parent()
            .unwrap_or(path)
            .canonicalize()?
            .join(path.file_name().unwrap_or_default());
        let mut hash = Sha256::new();
        for unit in path.as_os_str().encode_wide() {
            hash.update(unit.to_le_bytes());
        }
        let name = format!(r"\\.\pipe\pax-process-host-{sid}-{:x}", hash.finalize())
            .encode_utf16()
            .chain([0])
            .collect();
        Ok(Self { name, sid })
    }

    fn instance(&self, first: bool) -> io::Result<OwnedHandle> {
        with_private_pipe_acl(&self.sid, |acl| unsafe {
            owned(CreateNamedPipeW(
                self.name.as_ptr(),
                PIPE_ACCESS_DUPLEX
                    | FILE_FLAG_OVERLAPPED
                    | if first {
                        FILE_FLAG_FIRST_PIPE_INSTANCE
                    } else {
                        0
                    },
                PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                acl,
            ))
        })
    }
}

// The event, OVERLAPPED, and borrowed read/write buffer must outlive the kernel request,
// including its cancellation if a client disconnects or a deadline expires.
fn operation(
    handle: &OwnedHandle,
    timeout: Option<Duration>,
    start: impl FnOnce(*mut OVERLAPPED) -> i32,
) -> io::Result<usize> {
    let event = unsafe { owned(CreateEventW(null(), 1, 0, null())) }?;
    let mut op = OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..Default::default()
    };
    if start(&mut op) == 0 {
        let error = io::Error::last_os_error();
        match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_PIPE_CONNECTED) => return Ok(0),
            Some(ERROR_IO_PENDING) => {}
            _ => return Err(pipe_error(error)),
        }
    }
    let milliseconds = timeout.map_or(INFINITE, |t| {
        t.as_millis().clamp(1, (INFINITE - 1) as u128) as u32
    });
    let mut bytes = 0;
    unsafe {
        if GetOverlappedResultEx(handle.as_raw_handle(), &op, &mut bytes, milliseconds, 0) != 0 {
            return Ok(bytes as usize);
        }
        let error = io::Error::last_os_error();
        CancelIoEx(handle.as_raw_handle(), &op);
        // Completion can race the timeout. A completed write must only be reported once.
        if GetOverlappedResult(handle.as_raw_handle(), &op, &mut bytes, 1) != 0 {
            return Ok(bytes as usize);
        }
        if error.raw_os_error() == Some(WAIT_TIMEOUT as i32) {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Pax Process Host pipe timed out",
            ))
        } else {
            Err(pipe_error(error))
        }
    }
}

fn pipe_error(error: io::Error) -> io::Error {
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED) => {
            io::Error::new(io::ErrorKind::BrokenPipe, error)
        }
        _ => error,
    }
}

pub(crate) struct Stream {
    handle: OwnedHandle,
    read_timeout: Cell<Option<Duration>>,
    write_timeout: Cell<Option<Duration>>,
}

impl Stream {
    fn new(handle: OwnedHandle) -> Self {
        Self {
            handle,
            read_timeout: Cell::new(None),
            write_timeout: Cell::new(None),
        }
    }

    pub(crate) fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        let endpoint = Endpoint::new(path.as_ref())?;
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let handle = unsafe {
                owned(CreateFileW(
                    endpoint.name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                ))
            };
            match handle {
                Ok(handle) => {
                    verify_pipe_owner(&handle, &endpoint.sid)?;
                    return Ok(Self::new(handle));
                }
                Err(e)
                    if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        && Instant::now() < until =>
                {
                    let wait = until
                        .saturating_duration_since(Instant::now())
                        .as_millis()
                        .max(1) as u32;
                    check(unsafe { WaitNamedPipeW(endpoint.name.as_ptr(), wait) })?;
                }
                Err(e) => return Err(e),
            }
        }
    }

    pub(crate) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout.set(timeout);
        Ok(())
    }

    pub(crate) fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout.set(timeout);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn pair() -> io::Result<(Self, Self)> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sessions.sock");
        let listener = Listener::bind(&path)?;
        let client = Self::connect(path)?;
        Ok((client, listener.incoming().next().unwrap()?))
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let result = operation(&self.handle, self.read_timeout.get(), |op| unsafe {
            ReadFile(
                self.handle.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                null_mut(),
                op,
            )
        });
        match result {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            other => other,
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        operation(&self.handle, self.write_timeout.get(), |op| unsafe {
            WriteFile(
                self.handle.as_raw_handle(),
                buf.as_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                null_mut(),
                op,
            )
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) struct Listener {
    endpoint: Endpoint,
    pending: OwnedHandle,
}

impl Listener {
    pub(crate) fn bind(path: impl AsRef<Path>) -> io::Result<Self> {
        let endpoint = Endpoint::new(path.as_ref())?;
        let pending = endpoint.instance(true)?;
        Ok(Self { endpoint, pending })
    }

    pub(crate) fn incoming(mut self) -> impl Iterator<Item = io::Result<Stream>> {
        std::iter::from_fn(move || {
            let connection = operation(&self.pending, None, |op| unsafe {
                ConnectNamedPipe(self.pending.as_raw_handle(), op)
            });
            // Reserve the next instance before releasing the current one so clients
            // connecting during handoff always find a pipe owned by this server.
            Some(self.endpoint.instance(false).and_then(|next| {
                let accepted = std::mem::replace(&mut self.pending, next);
                connection.map(|_| Stream::new(accepted))
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_cancels_only_its_read_and_the_stream_remains_usable() -> io::Result<()> {
        let (mut client, mut server) = Stream::pair()?;
        server.set_read_timeout(Some(Duration::from_millis(20)))?;
        let mut byte = [0];
        assert_eq!(
            server.read(&mut byte).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        client.write_all(b"x")?;
        server.read_exact(&mut byte)?;
        assert_eq!(&byte, b"x");
        Ok(())
    }

    #[test]
    fn only_one_listener_can_claim_an_endpoint_and_it_accepts_two_clients() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let path = home.path().join("sessions.sock");
        let listener = Listener::bind(&path)?;
        assert!(Listener::bind(&path).is_err());
        let mut incoming = listener.incoming();
        let mut a = Stream::connect(&path)?;
        let mut first = incoming.next().unwrap()?;
        let mut b = Stream::connect(&path)?;
        let mut second = incoming.next().unwrap()?;
        a.write_all(b"a")?;
        b.write_all(b"b")?;
        let mut byte = [0];
        second.read_exact(&mut byte)?;
        assert_eq!(&byte, b"b");
        first.read_exact(&mut byte)?;
        assert_eq!(&byte, b"a");
        Ok(())
    }
}
