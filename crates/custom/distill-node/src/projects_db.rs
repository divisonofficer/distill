//! SQLite storage for research projects (`<state>/projects/projects.db`), local to this device.
//! The HTTP layer works on whole `Project` values; this module maps them to rows inside one
//! transaction. Older installs kept one JSON file per project: those files are imported once, by id,
//! and left in place (they are never deleted or renamed, so a rollback to an older build still finds
//! its data as of the swap). A project deleted later is not imported again.
use crate::projects::{Claim, Evidence, Origin, PaperRef, Project, Status};
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};
use std::{path::Path, sync::Mutex};

const MIGRATIONS: &[&str] = &[
    "CREATE TABLE project (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, question TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','archived')),
        created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL DEFAULT 0
     );
     CREATE TABLE claim (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        title TEXT NOT NULL, ord INTEGER NOT NULL
     );
     CREATE INDEX claim_project ON claim(project_id);
     CREATE TABLE evidence (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        claim_id TEXT, seq INTEGER NOT NULL,
        library_paper_id TEXT, arxiv_id TEXT, upload_paper_id TEXT, doi TEXT, title TEXT NOT NULL,
        page INTEGER, quote TEXT, pdf_fingerprint TEXT, pdf_sha256 TEXT, note TEXT,
        origin TEXT NOT NULL, chat_id TEXT, message_id TEXT, added_at INTEGER NOT NULL
     );
     CREATE INDEX evidence_project ON evidence(project_id, seq);
     CREATE INDEX evidence_arxiv ON evidence(arxiv_id);
     CREATE TABLE imported_json (id TEXT PRIMARY KEY);",
    // 2: tickets, sprints, deadlines, chat links and the activity log.
    "ALTER TABLE project ADD COLUMN next_ticket INTEGER NOT NULL DEFAULT 1;
     CREATE TABLE sprint (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        name TEXT NOT NULL, start_date TEXT NOT NULL, end_date TEXT NOT NULL, goal TEXT NOT NULL DEFAULT '',
        closed_at INTEGER, version INTEGER NOT NULL DEFAULT 1, CHECK (end_date >= start_date)
     );
     CREATE INDEX sprint_project ON sprint(project_id, start_date);
     CREATE TABLE ticket (
        project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
        title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '',
        kind TEXT NOT NULL CHECK (kind IN ('read','experiment','analysis','write')),
        status TEXT NOT NULL CHECK (status IN ('todo','doing','review','done')),
        rank TEXT NOT NULL, due TEXT, sprint_id TEXT, claim_id TEXT,
        created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, done_at INTEGER,
        version INTEGER NOT NULL DEFAULT 1, PRIMARY KEY (project_id, seq)
     );
     CREATE INDEX ticket_board ON ticket(project_id, status, rank);
     CREATE INDEX ticket_due ON ticket(project_id, due) WHERE due IS NOT NULL;
     CREATE TABLE ticket_check (
        project_id TEXT NOT NULL, ticket_seq INTEGER NOT NULL, id TEXT NOT NULL, text TEXT NOT NULL,
        done INTEGER NOT NULL DEFAULT 0, ord INTEGER NOT NULL, PRIMARY KEY (project_id, ticket_seq, id),
        FOREIGN KEY (project_id, ticket_seq) REFERENCES ticket(project_id, seq) ON DELETE CASCADE
     );
     CREATE TABLE ticket_evidence (
        project_id TEXT NOT NULL, ticket_seq INTEGER NOT NULL, evidence_id TEXT NOT NULL,
        PRIMARY KEY (project_id, ticket_seq, evidence_id),
        FOREIGN KEY (project_id, ticket_seq) REFERENCES ticket(project_id, seq) ON DELETE CASCADE
     );
     CREATE TABLE deadline (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        name TEXT NOT NULL, at TEXT NOT NULL, tz TEXT NOT NULL
     );
     CREATE TABLE chat_link (
        chat_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        ticket_seq INTEGER, created_at INTEGER NOT NULL
     );
     CREATE TABLE activity (
        id INTEGER PRIMARY KEY AUTOINCREMENT, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        ticket_seq INTEGER, kind TEXT NOT NULL, detail TEXT NOT NULL, at INTEGER NOT NULL
     );
     CREATE INDEX activity_recent ON activity(project_id, id DESC);",
    // 3: project notes (ideas, questions, decisions, pinned memory).
    "ALTER TABLE project ADD COLUMN next_note INTEGER NOT NULL DEFAULT 1;
     CREATE TABLE note (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('idea','question','decision','memory')),
        title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', status TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0,
        ticket_seq INTEGER, date TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
        version INTEGER NOT NULL DEFAULT 1, UNIQUE (project_id, seq)
     );
     CREATE INDEX note_project ON note(project_id, kind, updated_at DESC);
     CREATE TABLE note_link (
        note_id TEXT NOT NULL REFERENCES note(id) ON DELETE CASCADE,
        kind TEXT NOT NULL CHECK (kind IN ('claim','evidence','ticket','chat','note')),
        ref TEXT NOT NULL, PRIMARY KEY (note_id, kind, ref)
     );",
    // 4: decision numbers and replacement chain, question answers, where a note came from,
    // chats started from a note, and the project memory (a short list of facts, not notes).
    "ALTER TABLE project ADD COLUMN next_decision INTEGER NOT NULL DEFAULT 1;
     ALTER TABLE note ADD COLUMN dec_no INTEGER;
     ALTER TABLE note ADD COLUMN superseded_by INTEGER;
     ALTER TABLE note ADD COLUMN answer TEXT;
     ALTER TABLE note ADD COLUMN origin TEXT;
     ALTER TABLE chat_link ADD COLUMN note_seq INTEGER;
     CREATE TABLE memory_line (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        label TEXT NOT NULL, text TEXT NOT NULL, ord INTEGER NOT NULL, updated_at INTEGER NOT NULL
     );
     CREATE INDEX memory_project ON memory_line(project_id, ord);
     CREATE TABLE memory_history (
        id INTEGER PRIMARY KEY AUTOINCREMENT, project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
        action TEXT NOT NULL, label TEXT NOT NULL, text TEXT NOT NULL, at INTEGER NOT NULL
     );
     UPDATE note SET status = 'parked' WHERE kind = 'idea' AND status = 'hold';
     UPDATE note SET status = 'active' WHERE kind = 'decision' AND status = 'recorded';",
    // 5: every chat a ticket came from (a chat can make several tickets; chat_link holds only one).
    "CREATE TABLE ticket_chat (
        project_id TEXT NOT NULL, ticket_seq INTEGER NOT NULL, chat_id TEXT NOT NULL, created_at INTEGER NOT NULL,
        PRIMARY KEY (project_id, ticket_seq, chat_id),
        FOREIGN KEY (project_id, ticket_seq) REFERENCES ticket(project_id, seq) ON DELETE CASCADE
     );",
    // 6: a chat can have a purpose; "memory" marks the chat that keeps the project memory up to date.
    "ALTER TABLE chat_link ADD COLUMN purpose TEXT;",
];

pub struct Db {
    conn: Mutex<Connection>,
}

fn json_word<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}
fn from_word<T: serde::de::DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word.to_owned())).ok()
}

/// Deletes the project's rows of `table` whose id is not in `keep` (the stored set mirrors the aggregate).
fn delete_missing(tx: &rusqlite::Transaction, table: &str, project_id: &str, keep: &[&str]) -> rusqlite::Result<()> {
    let mut stmt = tx.prepare(&format!("SELECT id FROM {table} WHERE project_id = ?1"))?;
    let stored: Vec<String> = stmt.query_map([project_id], |row| row.get(0))?.collect::<Result<_, _>>()?;
    drop(stmt);
    for id in stored.iter().filter(|id| !keep.contains(&id.as_str())) {
        tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
    }
    Ok(())
}

fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let have: usize = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(have) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", index + 1))?;
        tx.commit()?;
    }
    Ok(())
}

impl Db {
    pub fn open(dir: &Path) -> Result<Self, String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| e.to_string())?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join("projects.db");
        let mut conn = Connection::open(&path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA synchronous = FULL;")
            .map_err(|e| e.to_string())?;
        migrate(&mut conn).map_err(|e| e.to_string())?;
        let db = Self { conn: Mutex::new(conn) };
        db.import_json(dir)?;
        Ok(db)
    }

    fn import_json(&self, dir: &Path) -> Result<(), String> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())) else { continue };
            let done: bool = {
                let conn = self.conn.lock().map_err(|_| "poisoned")?;
                conn.query_row("SELECT 1 FROM imported_json WHERE id = ?1", [id], |_| Ok(true)).optional().map_err(|e| e.to_string())?.is_some()
            };
            if done {
                continue;
            }
            let Ok(bytes) = std::fs::read(entry.path()) else { continue };
            let Ok(project) = serde_json::from_slice::<Project>(&bytes) else { continue };
            if project.id != id {
                continue;
            }
            self.put(&project).map_err(|e| e.to_string())?;
            let conn = self.conn.lock().map_err(|_| "poisoned")?;
            conn.execute("INSERT OR IGNORE INTO imported_json(id) VALUES (?1)", [id]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn put(&self, project: &Project) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO project(id,name,question,status,created_at,updated_at,last_used_at) VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(id) DO UPDATE SET name=?2, question=?3, status=?4, updated_at=?6, last_used_at=?7",
            params![project.id, project.name, project.question, json_word(&project.status), project.created_at_unix_ms as i64, project.updated_at_unix_ms as i64, project.last_used_at_unix_ms as i64],
        )?;
        for claim in &project.claims {
            tx.execute(
                "INSERT INTO claim(id,project_id,title,ord) VALUES (?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET title=?3, ord=?4",
                params![claim.id, project.id, claim.title, claim.order],
            )?;
        }
        let claim_ids: Vec<&str> = project.claims.iter().map(|c| c.id.as_str()).collect();
        delete_missing(&tx, "claim", &project.id, &claim_ids)?;
        for (seq, e) in project.evidence.iter().enumerate() {
            tx.execute(
                "INSERT INTO evidence(id,project_id,claim_id,seq,library_paper_id,arxiv_id,upload_paper_id,doi,title,page,quote,pdf_fingerprint,pdf_sha256,note,origin,chat_id,message_id,added_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)
                 ON CONFLICT(id) DO UPDATE SET claim_id=?3, seq=?4, library_paper_id=?5, arxiv_id=?6, upload_paper_id=?7, doi=?8, title=?9, page=?10, quote=?11,
                    pdf_fingerprint=?12, pdf_sha256=?13, note=?14, origin=?15, chat_id=?16, message_id=?17, added_at=?18",
                params![e.id, project.id, e.claim_id, seq as i64, e.paper.library_paper_id, e.paper.arxiv_id, e.paper.upload_paper_id, e.paper.doi, e.paper.title,
                    e.page, e.quote, e.pdf_fingerprint, e.pdf_sha256, e.note, json_word(&e.origin), e.chat_id, e.message_id, e.added_at_unix_ms as i64],
            )?;
        }
        let evidence_ids: Vec<&str> = project.evidence.iter().map(|e| e.id.as_str()).collect();
        delete_missing(&tx, "evidence", &project.id, &evidence_ids)?;
        // Tickets keep their links only to evidence and claims that still exist.
        tx.execute(
            "DELETE FROM ticket_evidence WHERE project_id = ?1 AND evidence_id NOT IN (SELECT id FROM evidence WHERE project_id = ?1)",
            [&project.id],
        )?;
        tx.execute(
            "UPDATE ticket SET claim_id = NULL WHERE project_id = ?1 AND claim_id IS NOT NULL AND claim_id NOT IN (SELECT id FROM claim WHERE project_id = ?1)",
            [&project.id],
        )?;
        tx.commit()
    }

    /// Runs `f` on the single write connection (one statement batch at a time).
    pub fn run<T>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
        let mut conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        f(&mut conn)
    }

    pub fn delete(&self, id: &str) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        Ok(conn.execute("DELETE FROM project WHERE id = ?1", [id])? > 0)
    }

    pub fn get(&self, id: &str) -> rusqlite::Result<Option<Project>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        load(&conn, Some(id)).map(|mut all| all.pop())
    }

    pub fn all(&self) -> rusqlite::Result<Vec<Project>> {
        let conn = self.conn.lock().map_err(|_| rusqlite::Error::InvalidQuery)?;
        load(&conn, None)
    }
}

/// A read-only connection for the model's tools: `query_only` makes any write fail.
pub fn open_read(dir: &Path) -> Option<Connection> {
    let conn = Connection::open_with_flags(dir.join("projects.db"), OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    conn.execute_batch("PRAGMA busy_timeout = 2000; PRAGMA query_only = ON;").ok()?;
    Some(conn)
}

/// A separate read-only connection, for the model's context and tools: it cannot write.
pub fn read_all(dir: &Path) -> Vec<Project> {
    let Ok(conn) = Connection::open_with_flags(dir.join("projects.db"), OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Vec::new();
    };
    let _ = conn.execute_batch("PRAGMA busy_timeout = 2000;");
    load(&conn, None).unwrap_or_default()
}

fn load(conn: &Connection, only: Option<&str>) -> rusqlite::Result<Vec<Project>> {
    let mut projects = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id,name,question,status,created_at,updated_at,last_used_at FROM project WHERE (?1 IS NULL OR id = ?1) ORDER BY created_at, id")?;
        let rows = stmt.query_map([only], |row| {
            Ok(Project {
                id: row.get(0)?,
                name: row.get(1)?,
                question: row.get(2)?,
                status: from_word::<Status>(&row.get::<_, String>(3)?).unwrap_or_default(),
                created_at_unix_ms: row.get::<_, i64>(4)? as u64,
                updated_at_unix_ms: row.get::<_, i64>(5)? as u64,
                last_used_at_unix_ms: row.get::<_, i64>(6)? as u64,
                claims: Vec::new(),
                evidence: Vec::new(),
            })
        })?;
        for row in rows {
            projects.push(row?);
        }
    }
    for project in &mut projects {
        let mut claims = conn.prepare("SELECT id,title,ord FROM claim WHERE project_id = ?1 ORDER BY ord, rowid")?;
        project.claims = claims
            .query_map([&project.id], |row| Ok(Claim { id: row.get(0)?, title: row.get(1)?, order: row.get(2)? }))?
            .collect::<Result<_, _>>()?;
        let mut evidence = conn.prepare(
            "SELECT id,claim_id,library_paper_id,arxiv_id,upload_paper_id,doi,title,page,quote,pdf_fingerprint,pdf_sha256,note,origin,chat_id,message_id,added_at
             FROM evidence WHERE project_id = ?1 ORDER BY seq",
        )?;
        project.evidence = evidence
            .query_map([&project.id], |row| {
                Ok(Evidence {
                    id: row.get(0)?,
                    claim_id: row.get(1)?,
                    paper: PaperRef { library_paper_id: row.get(2)?, arxiv_id: row.get(3)?, upload_paper_id: row.get(4)?, doi: row.get(5)?, title: row.get(6)? },
                    page: row.get(7)?,
                    quote: row.get(8)?,
                    pdf_fingerprint: row.get(9)?,
                    pdf_sha256: row.get(10)?,
                    note: row.get(11)?,
                    origin: from_word::<Origin>(&row.get::<_, String>(12)?).unwrap_or(Origin::Reader),
                    chat_id: row.get(13)?,
                    message_id: row.get(14)?,
                    added_at_unix_ms: row.get::<_, i64>(15)? as u64,
                })
            })?
            .collect::<Result<_, _>>()?;
    }
    Ok(projects)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str) -> Project {
        Project {
            id: id.into(), name: "촉각".into(), question: "가능할까?".into(), status: Status::Active,
            created_at_unix_ms: 10, updated_at_unix_ms: 20, last_used_at_unix_ms: 30,
            claims: vec![Claim { id: "c".repeat(32), title: "주장".into(), order: 0 }],
            evidence: vec![Evidence {
                id: "e".repeat(32), claim_id: Some("c".repeat(32)),
                paper: PaperRef { library_paper_id: None, arxiv_id: Some("2610.21090".into()), upload_paper_id: None, doi: None, title: "Paper".into() },
                page: Some(3), quote: Some("a quote".into()), pdf_fingerprint: None, pdf_sha256: None, note: Some("n".into()),
                origin: Origin::Chat, chat_id: Some("chat".into()), message_id: None, added_at_unix_ms: 40,
            }],
        }
    }

    #[test]
    fn a_project_round_trips_in_order_and_replaces_children() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path()).unwrap();
        let mut p = project(&"a".repeat(32));
        db.put(&p).unwrap();
        assert_eq!(db.get(&p.id).unwrap(), Some(p.clone()));
        p.evidence.clear();
        p.name = "새 이름".into();
        db.put(&p).unwrap();
        assert_eq!(db.get(&p.id).unwrap(), Some(p.clone()));
        assert_eq!(read_all(dir.path()), vec![p.clone()]);
        assert!(db.delete(&p.id).unwrap());
        assert!(!db.delete(&p.id).unwrap());
        assert!(db.all().unwrap().is_empty());
    }

    #[test]
    fn json_files_are_imported_once_kept_in_place_and_not_resurrected() {
        let dir = tempfile::tempdir().unwrap();
        let p = project(&"b".repeat(32));
        let file = dir.path().join(format!("{}.json", p.id));
        std::fs::write(&file, serde_json::to_vec(&p).unwrap()).unwrap();
        std::fs::write(dir.path().join("junk.json"), b"{}").unwrap();
        {
            let db = Db::open(dir.path()).unwrap();
            assert_eq!(db.all().unwrap(), vec![p.clone()]);
            assert!(db.delete(&p.id).unwrap());
        }
        assert!(file.exists(), "the JSON file stays for a rollback");
        let db = Db::open(dir.path()).unwrap();
        assert!(db.all().unwrap().is_empty(), "a deleted project is not imported again");
    }
}
