use crate::api::{AppleDevice, CliRun, Phase, Project, Target, Toolchain};
use anyhow::{bail, ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(crate) struct Database(Connection);

#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub project: Project,
    pub tools: Toolchain,
    pub activity_ms: u64,
    pub preferred_port: Option<u16>,
    pub attempts: u32,
    pub standalone: bool,
}

const SELECT: &str = "SELECT p.id,p.root,r.id,r.phase,r.external,r.server,r.port,
    r.detail,r.tools,p.preferred_port,r.attempts,p.targets,p.standalone,r.durable,
    (SELECT count(*) FROM cli_requests c WHERE c.run=r.id AND c.active AND NOT c.background), p.activity_ms FROM projects p JOIN runs r ON r.id=p.current_run";

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        match conn.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))? {
            0 => conn.execute_batch("BEGIN;
                CREATE TABLE projects(id TEXT PRIMARY KEY, root TEXT NOT NULL UNIQUE,
                    current_run TEXT, preferred_port INTEGER);
                CREATE TABLE runs(id TEXT PRIMARY KEY, project TEXT NOT NULL REFERENCES projects(id),
                    phase TEXT NOT NULL, external INTEGER NOT NULL DEFAULT 0, server TEXT,
                    port INTEGER, detail TEXT, tools TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);
                PRAGMA user_version=1;
                COMMIT;")?,
            1..=5 => {}
            version => bail!("Unsupported Pax Process Host database version {version}"),
        }
        if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? == 1 {
            conn.execute_batch(
                r#"BEGIN;
                ALTER TABLE projects ADD COLUMN targets TEXT NOT NULL DEFAULT '["web"]';
                ALTER TABLE projects ADD COLUMN standalone INTEGER NOT NULL DEFAULT 0;
                PRAGMA user_version=2; COMMIT;"#,
            )?;
        }
        if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? == 2 {
            conn.execute_batch("BEGIN; CREATE TABLE mobile_launches(run TEXT NOT NULL REFERENCES runs(id), device_id TEXT NOT NULL, selection TEXT NOT NULL, attempt INTEGER NOT NULL DEFAULT 1, PRIMARY KEY(run,device_id)); PRAGMA user_version=3; COMMIT;")?;
        }
        if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? == 3 {
            // Runs created by earlier versions already outlive their launchers.
            conn.execute_batch("BEGIN;
                ALTER TABLE runs ADD COLUMN durable INTEGER NOT NULL DEFAULT 1;
                CREATE TABLE cli_requests(id TEXT PRIMARY KEY, run TEXT NOT NULL REFERENCES runs(id),
                    preview TEXT NOT NULL, background INTEGER NOT NULL, active INTEGER NOT NULL DEFAULT 1);
                CREATE INDEX requests_by_run ON cli_requests(run,preview);
                CREATE TABLE cli_previews(run TEXT NOT NULL REFERENCES runs(id), preview TEXT NOT NULL,
                    PRIMARY KEY(run,preview));
                PRAGMA user_version=4; COMMIT;")?;
        }
        if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? == 4 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "ALTER TABLE projects ADD COLUMN activity_ms INTEGER NOT NULL DEFAULT 0;",
            )?;
            // Older runs have no activity history. A managed log is created at launch,
            // but its modification time can advance on ordinary HTTP requests.
            if let Some(home) = path.parent() {
                let mut stmt =
                    tx.prepare("SELECT current_run FROM projects WHERE current_run IS NOT NULL")?;
                for op in stmt.query_map([], |r| r.get::<_, String>(0))? {
                    let op = op?;
                    if let Ok(created) =
                        std::fs::metadata(home.join("logs").join(format!("{op}.log")))
                            .and_then(|m| m.created())
                    {
                        tx.execute(
                            "UPDATE projects SET activity_ms=?1 WHERE current_run=?2",
                            params![unix_ms(created), op],
                        )?;
                    }
                }
            }
            tx.pragma_update(None, "user_version", 5)?;
            tx.commit()?;
        }
        Ok(Self(conn))
    }

    pub fn request_device(&self, operation: &str, device: &AppleDevice, retry: bool) -> Result<()> {
        self.0.execute("INSERT INTO mobile_launches(run,device_id,selection) VALUES(?1,?2,?3)
            ON CONFLICT(run,device_id) DO UPDATE SET selection=excluded.selection,attempt=attempt+?4",
            params![operation,device.id,serde_json::to_string(device)?,retry])?;
        Ok(())
    }

    pub fn devices(&self, operation: &str) -> Result<Vec<(AppleDevice, u32)>> {
        let mut stmt = self.0.prepare(
            "SELECT selection,attempt FROM mobile_launches WHERE run=?1 ORDER BY device_id",
        )?;
        let rows = stmt.query_map([operation], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?))
        })?;
        rows.map(|row| {
            let (json, attempt) = row?;
            Ok((serde_json::from_str(&json)?, attempt))
        })
        .collect()
    }

    pub fn all(&self) -> Result<Vec<Run>> {
        let mut stmt = self.0.prepare(&format!(
            "{SELECT} ORDER BY p.activity_ms DESC, r.rowid DESC"
        ))?;
        let result = stmt
            .query_map([], read_run)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(result)
    }

    pub fn get(&self, id: &str) -> Result<Run> {
        Ok(self
            .0
            .query_row(&format!("{SELECT} WHERE p.id=?1"), [id], read_run)?)
    }

    pub fn at_root(&self, root: &Path) -> Result<Option<Run>> {
        Ok(self
            .0
            .query_row(
                &format!("{SELECT} WHERE p.root=?1"),
                [path_text(root)?],
                read_run,
            )
            .optional()?)
    }

    pub fn begin(
        &mut self,
        root: &Path,
        tools: &Toolchain,
        external: Option<(&str, u16)>,
        target: Target,
        standalone: bool,
        request: Option<&CliRun>,
    ) -> Result<Run> {
        let root = path_text(root)?;
        let op = Uuid::new_v4().to_string();
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO projects(id,root,targets,standalone) VALUES(?1,?2,?3,?4) ON CONFLICT(root) DO NOTHING",
            params![Uuid::new_v4().to_string(), root, serde_json::to_string(&[target])?, standalone],
        )?;
        let id: String = tx.query_row("SELECT id FROM projects WHERE root=?1", [root], |r| {
            r.get(0)
        })?;
        tx.execute("INSERT INTO runs(id,project,phase,external,server,port,tools) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![op,id, if external.is_some() { "ready" } else { "starting" },external.is_some(),
                external.map(|x| x.0),external.map(|x| x.1),serde_json::to_string(tools)?])?;
        tx.execute(
            "UPDATE projects SET current_run=?1, activity_ms=?3 WHERE id=?2",
            params![op, id, unix_ms(std::time::SystemTime::now())],
        )?;
        if let Some(request) = request {
            tx.execute(
                "UPDATE runs SET durable=?1 WHERE id=?2",
                params![request.background, op],
            )?;
            // A new CLI operation selects its own previews. Historical targets
            // are still retained for an explicit resume.
            tx.execute("UPDATE projects SET targets=?1,standalone=?2,preferred_port=coalesce(?3,preferred_port) WHERE id=?4",
                params![serde_json::to_string(&[target])?,standalone,request.port.filter(|p| *p!=0),id])?;
            Self::claim_on(&tx, &op, request, true)?;
        }
        Self::select_on(&tx, &id, target, standalone, true)?;
        tx.commit()?;
        self.get(&id)
    }

    fn select_on(
        conn: &Connection,
        id: &str,
        target: Target,
        standalone: bool,
        first: bool,
    ) -> Result<()> {
        let raw: String =
            conn.query_row("SELECT targets FROM projects WHERE id=?1", [id], |r| {
                r.get(0)
            })?;
        let mut targets: Vec<Target> = serde_json::from_str(&raw)?;
        if first {
            targets.retain(|t| *t != target);
            targets.insert(0, target);
        } else if !targets.contains(&target) {
            targets.push(target);
        }
        conn.execute(
            "UPDATE projects SET targets=?1,standalone=(standalone OR ?2) WHERE id=?3",
            params![serde_json::to_string(&targets)?, standalone, id],
        )?;
        Ok(())
    }
    pub fn select(
        &mut self,
        run: &Run,
        target: Target,
        standalone: bool,
        request: Option<&CliRun>,
    ) -> Result<Run> {
        let tx = self.0.transaction()?;
        if let Some(req) = request {
            let new_preview = if req.device.is_some() {
                !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mobile_launches WHERE run=?1 AND device_id=?2)",
                    params![run.project.operation, req.preview()],
                    |r| r.get::<_, bool>(0),
                )?
            } else {
                standalone && !run.standalone
            };
            Self::claim_on(&tx, &run.project.operation, req, new_preview)?;
        } else if standalone {
            tx.execute(
                "DELETE FROM cli_previews WHERE run=?1 AND preview=?2",
                params![run.project.operation, target.name()],
            )?;
        }
        Self::select_on(&tx, &run.project.id, target, standalone, false)?;
        tx.execute(
            "UPDATE projects SET activity_ms=MAX(activity_ms,?1) WHERE current_run=?2",
            params![unix_ms(std::time::SystemTime::now()), run.project.operation],
        )?;
        tx.commit()?;
        self.get(&run.project.id)
    }

    fn claim_on(
        tx: &Connection,
        operation: &str,
        request: &CliRun,
        new_preview: bool,
    ) -> Result<()> {
        tx.execute(
            "INSERT INTO cli_requests(id,run,preview,background) VALUES(?1,?2,?3,?4)",
            params![request.id, operation, request.preview(), request.background],
        )?;
        if let Some(device) = &request.device {
            tx.execute(
                "INSERT INTO mobile_launches(run,device_id,selection) VALUES(?1,?2,?3)
                ON CONFLICT(run,device_id) DO UPDATE SET selection=excluded.selection",
                params![operation, device.id, serde_json::to_string(device)?],
            )?;
        }
        if request.background {
            tx.execute("UPDATE runs SET durable=1 WHERE id=?1", [operation])?;
            tx.execute(
                "DELETE FROM cli_previews WHERE run=?1 AND preview=?2",
                params![operation, request.preview()],
            )?;
        } else if new_preview && request.target != Target::Web {
            tx.execute(
                "INSERT OR IGNORE INTO cli_previews(run,preview) VALUES(?1,?2)",
                params![operation, request.preview()],
            )?;
        }
        Ok(())
    }

    pub fn prior_claim(&self, request: &CliRun) -> Result<Option<String>> {
        let row: Option<(String, String, bool)> = self
            .0
            .query_row(
                "SELECT run,preview,background FROM cli_requests WHERE id=?1",
                [&request.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((op, preview, background)) => {
                ensure!(
                    preview == request.preview() && background == request.background,
                    "Attachment ID belongs to a different run request"
                );
                Ok(Some(op))
            }
            None => Ok(None),
        }
    }

    pub fn reattach(&self, id: &str) -> Result<()> {
        self.0
            .execute("UPDATE cli_requests SET active=1 WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn attached_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.0.prepare(
            "SELECT c.id FROM cli_requests c JOIN runs r ON r.id=c.run
            WHERE c.active AND NOT c.background AND r.phase IN ('starting','ready')",
        )?;
        let ids = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    pub fn release(&self, id: &str) -> Result<()> {
        self.0
            .execute("UPDATE cli_requests SET active=0 WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn keep(&mut self, id: &str, operation: &str) -> Result<Run> {
        let run = self.get(id)?;
        ensure!(run.project.operation == operation, "This run was replaced");
        ensure!(
            !run.project.external && matches!(run.project.phase, Phase::Starting | Phase::Ready),
            "This project has no active managed run"
        );
        let tx = self.0.transaction()?;
        tx.execute(
            "UPDATE runs SET durable=1 WHERE id=?1",
            [&run.project.operation],
        )?;
        tx.execute(
            "DELETE FROM cli_previews WHERE run=?1",
            [&run.project.operation],
        )?;
        tx.commit()?;
        self.get(id)
    }

    pub fn retired_previews(&self, op: &str) -> Result<Vec<String>> {
        let mut stmt = self.0.prepare("SELECT preview FROM cli_previews p WHERE run=?1 AND NOT EXISTS(
            SELECT 1 FROM cli_requests c WHERE c.run=p.run AND c.preview=p.preview AND (c.active OR c.background))")?;
        let keys = stmt
            .query_map([op], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(keys)
    }

    pub fn forget_preview(&mut self, run: &Run, preview: &str) -> Result<()> {
        let tx = self.0.transaction()?;
        if matches!(preview, "macos" | "linux" | "windows") {
            tx.execute(
                "UPDATE projects SET standalone=0 WHERE id=?1 AND current_run=?2",
                params![run.project.id, run.project.operation],
            )?;
        } else {
            tx.execute(
                "DELETE FROM mobile_launches WHERE run=?1 AND device_id=?2",
                params![run.project.operation, preview],
            )?;
        }
        tx.execute(
            "DELETE FROM cli_previews WHERE run=?1 AND preview=?2",
            params![run.project.operation, preview],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn keep_device(&self, op: &str, device: &str) -> Result<()> {
        self.0.execute(
            "DELETE FROM cli_previews WHERE run=?1 AND preview=?2",
            params![op, device],
        )?;
        Ok(())
    }

    pub fn phase(&self, run: &Run, phase: Phase, detail: Option<&str>) -> Result<()> {
        let value = serde_json::to_value(phase)?;
        self.0.execute("UPDATE runs SET phase=?1,detail=?2 WHERE id=?3 AND id=(SELECT current_run FROM projects WHERE id=?4)",
            params![value.as_str(),detail,run.project.operation,run.project.id])?;
        Ok(())
    }

    pub fn ready(&mut self, run: &Run, server: &str, port: u16) -> Result<()> {
        let tx = self.0.transaction()?;
        let changed = tx.execute("UPDATE runs SET phase='ready',server=?1,port=?2,detail=NULL,attempts=0
            WHERE id=?3 AND phase IN ('starting','ready') AND id=(SELECT current_run FROM projects WHERE id=?4)",
            params![server,port,run.project.operation,run.project.id])?;
        if changed == 1 && !run.project.external {
            tx.execute(
                "UPDATE projects SET preferred_port=?1 WHERE id=?2",
                params![port, run.project.id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn retry(&self, run: &Run, detail: &str) -> Result<()> {
        self.0.execute(
            "UPDATE runs SET phase='starting',attempts=attempts+1,detail=?1 WHERE id=?2
             AND id=(SELECT current_run FROM projects WHERE id=?3)",
            params![detail, run.project.operation, run.project.id],
        )?;
        Ok(())
    }

    pub fn prefer_port(&self, run: &Run, port: u16) -> Result<()> {
        self.0.execute(
            "UPDATE projects SET preferred_port=?1 WHERE id=?2 AND current_run=?3",
            params![port, run.project.id, run.project.operation],
        )?;
        Ok(())
    }

    pub fn record_activity(&self, run: &Run, ms: u64) -> Result<()> {
        if ms > run.activity_ms {
            self.0.execute(
                "UPDATE projects SET activity_ms=?1 WHERE current_run=?2 AND activity_ms<?1",
                params![ms, run.project.operation],
            )?;
        }
        Ok(())
    }

    pub fn log_exists(&self, operation: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND external=0)",
            [operation],
            |r| r.get(0),
        )?)
    }
}

pub(super) fn unix_ms(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn path_text(root: &Path) -> Result<&str> {
    root.to_str()
        .ok_or_else(|| anyhow::anyhow!("The project path must be UTF-8"))
}

fn read_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    let phase: String = row.get(3)?;
    let tools: String = row.get(8)?;
    let decode =
        |e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e));
    let phase: Phase = serde_json::from_value(serde_json::Value::String(phase)).map_err(decode)?;
    let port: Option<u16> = row.get(6)?;
    Ok(Run {
        project: Project {
            id: row.get(0)?,
            root: PathBuf::from(row.get::<_, String>(1)?),
            operation: row.get(2)?,
            phase,
            durable: row.get(13)?,
            attached: row.get(14)?,
            external: row.get(4)?,
            server_id: row.get(5)?,
            url: port
                .filter(|_| phase == Phase::Ready)
                .map(crate::workstation::preview_url),
            detail: row.get(7)?,
            targets: serde_json::from_str(&row.get::<_, String>(11)?).map_err(decode)?,
            builds: Default::default(),
            instances: Vec::new(),
            standalone: None,
            mobile: Vec::new(),
        },
        tools: serde_json::from_str(&tools).map_err(decode)?,
        activity_ms: row.get(15)?,
        preferred_port: row.get(9)?,
        attempts: row.get(10)?,
        standalone: row.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(root: &Path, target: Target, background: bool) -> CliRun {
        CliRun {
            id: Uuid::new_v4().to_string(),
            root: root.into(),
            tools: Toolchain {
                cli: "/test/pax-cli".into(),
                environment: Default::default(),
            },
            target,
            device: None,
            port: None,
            background,
        }
    }

    #[test]
    fn projects_follow_run_and_edit_order_across_restarts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sessions.sqlite");
        let mut db = Database::open(&path)?;
        let tools = request(temp.path(), Target::Web, true).tools;
        let a = db.begin(
            &temp.path().join("a"),
            &tools,
            None,
            Target::Web,
            false,
            None,
        )?;
        let z = db.begin(
            &temp.path().join("z"),
            &tools,
            None,
            Target::Web,
            false,
            None,
        )?;
        assert_eq!(db.all()?[0].project.id, z.project.id);
        // Give the two launches deterministic historical times before replaying edits.
        db.0.execute("UPDATE projects SET activity_ms=10", [])?;
        let a = db.get(&a.project.id)?;
        db.record_activity(&a, 30)?;
        db.record_activity(&a, 20)?;
        drop(db);
        let mut db = Database::open(&path)?;
        let first = &db.all()?[0];
        assert_eq!(first.project.id, a.project.id);
        assert_eq!(first.activity_ms, 30);
        db.select(&z, Target::Web, false, None)?;
        assert_eq!(db.all()?[0].project.id, z.project.id);
        Ok(())
    }

    #[test]
    fn active_claims_and_background_promotion_survive_reopen() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sessions.sqlite");
        let root = temp.path();
        let attached = request(root, Target::Web, false);
        let peer = request(root, Target::Web, false);
        let background = request(root, Target::Web, true);
        let mut db = Database::open(&path)?;
        let run = db.begin(
            root,
            &attached.tools,
            None,
            Target::Web,
            false,
            Some(&attached),
        )?;
        assert_eq!(run.project.attached, 1);
        assert!(!run.project.durable);
        db.select(&run, peer.target, false, Some(&peer))?;
        db.release(&attached.id)?;
        drop(db);
        let mut db = Database::open(&path)?;
        assert_eq!(db.attached_ids()?, [peer.id.clone()]);
        assert_eq!(
            db.prior_claim(&peer)?.as_deref(),
            Some(run.project.operation.as_str())
        );
        let pin = db.select(&run, Target::Web, false, Some(&background))?;
        assert_eq!(pin.project.operation, run.project.operation);
        assert!(pin.project.durable);
        db.release(&background.id)?;
        db.release(&peer.id)?;
        let recovered = Database::open(&path)?.get(&run.project.id)?;
        assert_eq!(recovered.project.attached, 0);
        assert!(recovered.project.durable);
        Ok(())
    }

    #[test]
    fn ending_a_desktop_claim_only_retires_its_own_window() -> Result<()> {
        for target in [Target::Macos, Target::Linux, Target::Windows] {
            let temp = tempfile::tempdir()?;
            let mut db = Database::open(&temp.path().join("db"))?;
            let web = request(temp.path(), Target::Web, false);
            let desktop = request(temp.path(), target, false);
            let run = db.begin(temp.path(), &web.tools, None, web.target, false, Some(&web))?;
            db.select(&run, desktop.target, true, Some(&desktop))?;
            db.release(&desktop.id)?;
            assert_eq!(
                db.retired_previews(&run.project.operation)?,
                [target.name()]
            );
            db.forget_preview(&run, target.name())?;
            let active = db.get(&run.project.id)?;
            assert!(!active.standalone);
            assert_eq!(active.project.attached, 1);
            let desktop = request(temp.path(), target, false);
            db.select(&active, desktop.target, true, Some(&desktop))?;
            assert!(db.keep(&run.project.id, "replaced").is_err());
            db.keep(&run.project.id, &run.project.operation)?;
            db.release(&desktop.id)?;
            db.release(&web.id)?;
            assert!(db.retired_previews(&run.project.operation)?.is_empty());
            assert!(db.get(&run.project.id)?.project.durable);
        }
        Ok(())
    }

    #[test]
    fn migrating_a_web_session_keeps_separate_durable_device_attempts() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("db");
        let tools = Toolchain {
            cli: "/test/pax-cli".into(),
            environment: Default::default(),
        };
        let mut db = Database::open(&path)?;
        let run = db.begin(directory.path(), &tools, None, Target::Web, false, None)?;
        db.0.execute_batch("ALTER TABLE projects DROP COLUMN activity_ms; DROP TABLE cli_previews; DROP TABLE cli_requests; ALTER TABLE runs DROP COLUMN durable; DROP TABLE mobile_launches; PRAGMA user_version=2;")?;
        drop(db);
        let db = Database::open(&path)?;
        let iphone = AppleDevice {
            id: "phone".into(),
            name: "Phone".into(),
            simulator: true,
            os: "iOS".into(),
            target: crate::api::MobileFamily::Ios,
        };
        let other = AppleDevice {
            id: "phone-2".into(),
            ..iphone.clone()
        };
        let op = &run.project.operation;
        db.request_device(op, &iphone, false)?;
        db.request_device(op, &iphone, false)?;
        db.request_device(op, &other, false)?;
        db.request_device(op, &iphone, true)?;
        drop(db);
        let mut db = Database::open(&path)?;
        assert_eq!(db.get(&run.project.id)?.project.targets, vec![Target::Web]);
        assert_eq!(db.devices(op)?, vec![(iphone, 2), (other, 1)]);
        db.phase(&run, Phase::Stopped, None)?;
        let resumed = db.begin(directory.path(), &tools, None, Target::Web, false, None)?;
        assert!(db.devices(&resumed.project.operation)?.is_empty());
        Ok(())
    }

    #[test]
    fn stop_and_replacement_reject_late_readiness_and_preserve_identity() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("db");
        let root = directory.path();
        let tools = Toolchain {
            cli: "/test/pax-cli".into(),
            environment: Default::default(),
        };
        let mut db = Database::open(&path)?;
        let first = db.begin(root, &tools, None, Target::Web, false, None)?;
        db.ready(&first, "first-server", 5100)?;
        db.phase(&first, Phase::Stopped, None)?;
        db.ready(&first, "late-server", 5101)?;
        drop(db);
        let mut db = Database::open(&path)?;
        let stopped = db.at_root(root)?.unwrap();
        assert_eq!(stopped.project.phase, Phase::Stopped);
        assert!(stopped.project.url.is_none());
        let second = db.begin(root, &tools, None, Target::Web, false, None)?;
        assert_eq!(second.project.id, first.project.id);
        assert_ne!(second.project.operation, first.project.operation);
        assert_eq!(second.preferred_port, Some(5100));
        db.ready(&first, "superseded", 5102)?;
        db.prefer_port(&first, 5102)?;
        db.phase(&first, Phase::Failed, Some("late failure"))?;
        let current = db.get(&second.project.id)?;
        assert_eq!(current.project.phase, Phase::Starting);
        assert_eq!(current.preferred_port, Some(5100));
        assert!(db.log_exists(&first.project.operation)?);
        Ok(())
    }
}
