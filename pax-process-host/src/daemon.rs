use crate::api::{Command, Cursor, Envelope, Poll, Progress, Reply, Snapshot, VERSION};
use crate::bll::sessions::Sessions;
use crate::transport::{Connection, Listener, Stream};
use anyhow::{ensure, Result};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

struct Updates {
    state: Mutex<Snapshot>,
    changed: Condvar,
}

impl Updates {
    fn watch(&self, after: Option<Cursor>) -> Snapshot {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(20), |s| {
                Some(&s.cursor) == after.as_ref()
            })
            .unwrap();
        state.clone()
    }

    fn publish(&self, sessions: &Sessions) -> Result<()> {
        let projects = sessions.projects()?;
        let mut state = self.state.lock().unwrap();
        if state.projects != projects {
            state.projects = projects;
            state.cursor.sequence += 1;
            self.changed.notify_all();
        }
        Ok(())
    }
}

enum Message {
    Call(Command, u64, mpsc::Sender<Reply>),
    Closed(String, u64),
}

fn call(tx: &mpsc::Sender<Message>, command: Command, connection: u64) -> Result<Reply> {
    let (reply, result) = mpsc::channel();
    tx.send(Message::Call(command, connection, reply))?;
    Ok(result.recv()?)
}

fn progress(updates: &Updates, home: &Path, operation: &str, offset: u64) -> Result<Progress> {
    let project = updates
        .state
        .lock()
        .unwrap()
        .projects
        .iter()
        .find(|p| p.operation == operation)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("The CLI run was replaced"))?;
    let mut output = Vec::new();
    let mut offset = offset;
    match File::open(home.join("logs").join(format!("{operation}.log"))) {
        Ok(mut file) => {
            if offset > file.metadata()?.len() {
                offset = 0;
            }
            file.seek(SeekFrom::Start(offset))?;
            file.take(64 * 1024).read_to_end(&mut output)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(Progress {
        project,
        offset: offset + output.len() as u64,
        output,
    })
}

fn handle_stream(
    stream: Stream,
    id: u64,
    tx: &mpsc::Sender<Message>,
    updates: &Updates,
    home: &Path,
) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut connection = Connection::new(stream);
    let mut attached = None;
    let result = (|| -> Result<()> {
        let envelope: Envelope = connection.receive()?;
        ensure!(
            envelope.version == VERSION,
            "Unsupported Pax Process Host protocol version {}",
            envelope.version
        );
        match envelope.command {
            Command::CliCapabilities => connection.send(&Reply::CliCapabilities(1)),
            Command::AgentVersion => {
                connection.send(&Reply::AgentVersion(crate::api::HOST_VERSION))
            }
            Command::Watch { after } => connection.send(&Reply::Snapshot(updates.watch(after))),
            Command::Acquire { request } => {
                let invocation = request.id.clone();
                let reply = call(tx, Command::Acquire { request }, id)?;
                let operation = match &reply {
                    Reply::Project(p) => p.operation.clone(),
                    _ => return connection.send(&reply),
                };
                attached = Some(invocation);
                connection.send(&reply)?;
                connection.set_read_timeout(None)?;
                loop {
                    let poll: Poll = connection.receive()?;
                    connection.send(&Reply::Progress(progress(
                        updates,
                        home,
                        &operation,
                        poll.offset,
                    )?))?;
                }
            }
            cmd => connection.send(&call(tx, cmd, id)?),
        }
    })();
    if let Some(invocation) = attached {
        let _ = tx.send(Message::Closed(invocation, id));
    }
    if let Err(error) = result {
        let _ = connection.send(&Reply::Error(format!("{error:#}")));
    }
    Ok(())
}

pub fn serve(home: &Path) -> Result<()> {
    let owner = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("sessions.lock"))?;
    owner.try_lock()?;
    fs::create_dir_all(home.join("logs"))?;
    let path = crate::transport::endpoint(home)?;
    #[cfg(unix)]
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let mut sessions = Sessions::open(home)?;
    sessions.tick()?;
    let listener = Listener::bind(&path)?;
    let updates = Arc::new(Updates {
        state: Mutex::new(Snapshot {
            cursor: Cursor {
                epoch: Uuid::new_v4().to_string(),
                sequence: 0,
            },
            projects: sessions.projects()?,
        }),
        changed: Condvar::new(),
    });
    let readers = updates.clone();
    let (tx, rx) = mpsc::channel::<Message>();
    let root = home.to_owned();
    std::thread::spawn(move || {
        for (index, stream) in listener.incoming().flatten().enumerate() {
            let tx = tx.clone();
            let updates = readers.clone();
            let home = root.clone();
            std::thread::spawn(move || {
                let _ = handle_stream(stream, index as u64, &tx, &updates, &home);
            });
        }
    });
    let mut tick = Instant::now();
    loop {
        if Instant::now() >= tick {
            if let Err(e) = sessions.tick() {
                eprintln!("Reconcile sessions: {e:#}");
            }
            updates.publish(&sessions)?;
            tick = Instant::now() + Duration::from_millis(500);
        }
        match rx.recv_timeout(tick.saturating_duration_since(Instant::now())) {
            Ok(Message::Closed(id, connection)) => {
                if let Err(e) = sessions.disconnect(&id, connection) {
                    eprintln!("Release CLI run: {e:#}");
                }
                tick = Instant::now();
            }
            Ok(Message::Call(command, connection, reply)) => {
                let result = match command {
                    Command::Acquire { request } => sessions.acquire(request, connection),
                    cmd => sessions.handle(cmd),
                }
                .unwrap_or_else(|e| Reply::Error(format!("{e:#}")));
                updates.publish(&sessions)?;
                let _ = reply.send(result);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}
