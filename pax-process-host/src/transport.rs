//! Local workstation transport. Supervision and session ownership live above the stream.
use anyhow::{ensure, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::io::{self, BufRead, BufReader, Read, Write};
#[cfg(unix)]
pub(crate) use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{Listener, Stream};

pub(crate) fn endpoint(home: &std::path::Path) -> io::Result<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    return crate::platform::socket_path(home).map_err(io::Error::other);
    #[cfg(not(target_os = "linux"))]
    Ok(home.join("sessions.sock"))
}

const MAX_FRAME: u64 = 4 * 1024 * 1024;

pub(crate) struct Connection {
    reader: BufReader<Stream>,
}

impl Connection {
    pub fn new(stream: Stream) -> Self {
        Self {
            reader: BufReader::new(stream),
        }
    }

    pub fn set_read_timeout(&self, timeout: Option<std::time::Duration>) -> Result<()> {
        self.reader.get_ref().set_read_timeout(timeout)?;
        Ok(())
    }

    pub fn receive<T: DeserializeOwned>(&mut self) -> Result<T> {
        let mut frame = Vec::new();
        (&mut self.reader)
            .take(MAX_FRAME)
            .read_until(b'\n', &mut frame)?;
        if frame.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Pax Process Host disconnected",
            )
            .into());
        }
        if frame.last() != Some(&b'\n') {
            let kind = if frame.len() as u64 == MAX_FRAME {
                io::ErrorKind::InvalidData
            } else {
                io::ErrorKind::UnexpectedEof
            };
            return Err(
                io::Error::new(kind, "Incomplete or oversized Pax Process Host message").into(),
            );
        }
        Ok(serde_json::from_slice(&frame)?)
    }

    pub fn send(&mut self, value: &impl Serialize) -> Result<()> {
        let mut frame = serde_json::to_vec(value)?;
        ensure!(
            (frame.len() as u64) < MAX_FRAME,
            "Oversized Pax Process Host message"
        );
        frame.push(b'\n');
        // Keep transport failures as io::Error so the caller can reconnect by ID.
        self.reader.get_mut().write_all(&frame)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pipelined_frames_remain_buffered_until_consumed() -> Result<()> {
        let (mut peer, socket) = Stream::pair()?;
        peer.write_all(b"1\n2\n")?;
        drop(peer);
        let mut connection = Connection::new(socket);
        assert_eq!(connection.receive::<u8>()?, 1);
        assert_eq!(connection.receive::<u8>()?, 2);
        assert!(connection.receive::<u8>().is_err());
        Ok(())
    }
}
