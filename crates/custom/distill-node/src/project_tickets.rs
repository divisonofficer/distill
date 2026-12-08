//! Tickets, sprints, deadlines, the calendar, chat links and the activity log of a research
//! project, stored in the same SQLite database as the project itself (see `projects_db`).
//! Local to this device. Every write is one transaction; ticket writes carry a `version` so two
//! open tabs cannot silently overwrite each other (`If-Match: <version>`). Merge `router` inside
//! the trusted owner/Origin guard.
use crate::library_pdf::error;
use crate::projects_db::Db;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};

pub const STATUSES: [&str; 4] = ["todo", "doing", "review", "done"];
pub const KINDS: [&str; 4] = ["read", "experiment", "analysis", "write"];
const MAX_TICKETS: i64 = 2000;
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 20_000;
const MAX_CHECKS: usize = 50;
const MAX_LINKS: usize = 100;
const MAX_SPRINTS: i64 = 200;
const MAX_DEADLINES: i64 = 100;

// ---- pure rules ---------------------------------------------------------------------------

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn digit(c: u8) -> usize {
    DIGITS.iter().position(|d| *d == c).unwrap_or(0)
}

/// A key strictly between `a` and `b` (`a` empty = no lower bound, `b` None = no upper bound).
/// Keys are plain strings that sort in byte order, so one moved ticket changes one row.
fn midpoint(a: &str, b: Option<&str>) -> String {
    let a = a.as_bytes();
    if let Some(b) = b {
        let bb = b.as_bytes();
        let mut n = 0;
        while n < bb.len() && a.get(n).copied().unwrap_or(b'0') == bb[n] {
            n += 1;
        }
        if n > 0 {
            let rest = if a.len() > n { std::str::from_utf8(&a[n..]).unwrap_or("") } else { "" };
            return format!("{}{}", &b[..n], midpoint(rest, Some(&b[n..])));
        }
    }
    let da = a.first().map_or(0, |c| digit(*c));
    let db = b.map_or(DIGITS.len(), |b| digit(b.as_bytes()[0]));
    if db - da > 1 {
        return (DIGITS[(da + db + 1) / 2] as char).to_string();
    }
    if let Some(b) = b
        && b.len() > 1
    {
        return b[..1].to_string();
    }
    let rest = if a.len() > 1 { std::str::from_utf8(&a[1..]).unwrap_or("") } else { "" };
    format!("{}{}", DIGITS[da] as char, midpoint(rest, None))
}

pub(crate) fn rank_between(a: Option<&str>, b: Option<&str>) -> String {
    midpoint(a.unwrap_or(""), b)
}

/// `n` evenly spread, increasing keys (used to renumber a column whose keys grew long).
fn spread(n: usize) -> Vec<String> {
    let step = 62u64.pow(4) / (n as u64 + 1);
    (1..=n as u64)
        .map(|i| {
            let mut value = (i * step).max(1);
            if value % 62 == 0 {
                value += 1;
            }
            let mut key = [b'0'; 4];
            for slot in key.iter_mut().rev() {
                *slot = DIGITS[(value % 62) as usize];
                value /= 62;
            }
            String::from_utf8_lossy(&key).into_owned()
        })
        .collect()
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// `YYYY-MM-DD` of a real calendar day between 2000 and 2100.
pub(crate) fn date_parts(date: &str) -> Option<(i32, u32, u32)> {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return None;
    }
    let (y, m, d) = (date[..4].parse::<i32>().ok()?, date[5..7].parse::<u32>().ok()?, date[8..].parse::<u32>().ok()?);
    ((2000..=2100).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then_some((y, m, d))
}

fn add_days(date: &str, days: i64) -> Option<String> {
    let (mut y, mut m, mut d) = date_parts(date)?;
    let mut left = days;
    while left > 0 {
        d += 1;
        if d > days_in_month(y, m) {
            d = 1;
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
        left -= 1;
    }
    while left < 0 {
        if d == 1 {
            if m == 1 {
                m = 12;
                y -= 1;
            } else {
                m -= 1;
            }
            d = days_in_month(y, m);
        } else {
            d -= 1;
        }
        left += 1;
    }
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

pub(crate) fn day_number(date: &str) -> Option<i64> {
    let (y, m, d) = date_parts(date)?;
    let mut total = 0i64;
    for year in 2000..y {
        total += if days_in_month(year, 2) == 29 { 366 } else { 365 };
    }
    for month in 1..m {
        total += i64::from(days_in_month(y, month));
    }
    Some(total + i64::from(d))
}

pub(crate) fn today_from_unix(secs: u64) -> String {
    add_days("2000-01-01", secs as i64 / 86_400 - 10_957).unwrap_or_else(|| "2000-01-01".into())
}

fn today_utc() -> String {
    today_from_unix(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// `YYYY-MM-DDTHH:MM`.
fn datetime_parts(at: &str) -> Option<(String, u32, u32)> {
    let (date, time) = at.split_once('T')?;
    date_parts(date)?;
    let (h, m) = time.split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok().filter(|h| *h < 24 && time.len() == 5)?, m.parse::<u32>().ok().filter(|m| *m < 60)?);
    Some((date.to_owned(), h, m))
}

/// Minutes east of UTC for the few zones we can convert without a time zone database.
pub(crate) fn tz_offset_minutes(tz: &str) -> Option<i32> {
    match tz {
        "AoE" => Some(-720),
        "UTC" => Some(0),
        "Asia/Seoul" => Some(540),
        _ => {
            let rest = tz.strip_prefix("UTC")?;
            let (sign, hours) = (rest.chars().next()?, rest.get(1..)?.parse::<i32>().ok()?);
            ((0..=14).contains(&hours) && matches!(sign, '+' | '-')).then_some(if sign == '+' { hours * 60 } else { -hours * 60 })
        }
    }
}

pub(crate) fn clean(value: &str, max: usize) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty() && trimmed.chars().count() <= max && !trimmed.chars().any(|c| c.is_control() && c != '\n' && c != '\t')).then(|| trimmed.to_owned())
}

/// `T-12` → 12 (also accepts a bare number).
pub(crate) fn parse_ticket_ref(value: &str) -> Option<i64> {
    let digits = value.strip_prefix("T-").or_else(|| value.strip_prefix("t-")).unwrap_or(value);
    (digits.len() <= 9 && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok()).flatten().filter(|n| *n > 0)
}

pub(crate) fn valid_project_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn new_id() -> String {
    crate::projects::new_id_public().unwrap_or_default()
}

// ---- wire types ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub id: String,
    pub seq: i64,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub status: String,
    pub due: Option<String>,
    pub sprint_id: Option<String>,
    pub claim_id: Option<String>,
    pub checklist: Vec<Check>,
    pub evidence_ids: Vec<String>,
    pub chat_ids: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub done_at: Option<i64>,
    pub version: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sprint {
    pub id: String,
    pub name: String,
    pub start: String,
    pub end: String,
    pub goal: String,
    pub closed_at: Option<i64>,
    pub version: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Deadline {
    pub id: String,
    pub name: String,
    pub at: String,
    pub tz: String,
}

fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateTicket {
    title: String,
    kind: Option<String>,
    status: Option<String>,
    due: Option<String>,
    sprint_id: Option<String>,
    claim_id: Option<String>,
    body: Option<String>,
    #[serde(default)]
    evidence_ids: Vec<String>,
    after_id: Option<String>,
    /// The chat this ticket was made from (an approval card in that chat), shown on the ticket.
    chat_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CheckIn {
    id: Option<String>,
    text: String,
    #[serde(default)]
    done: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PatchTicket {
    title: Option<String>,
    body: Option<String>,
    kind: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    due: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    sprint_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    claim_id: Option<Option<String>>,
    checklist: Option<Vec<CheckIn>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MoveTicket {
    status: String,
    before_id: Option<String>,
    after_id: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    sprint_id: Option<Option<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LinkBody {
    evidence_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SprintIn {
    name: Option<String>,
    start: Option<String>,
    end: Option<String>,
    goal: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CloseIn {
    carry: String,
    next_sprint_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DeadlineIn {
    name: Option<String>,
    at: Option<String>,
    tz: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChatLinkIn {
    project_id: String,
    ticket_id: Option<String>,
    note_id: Option<String>,
    /// `memory`: the chat that maintains the project memory.
    purpose: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DraftIn {
    #[serde(default)]
    include: Vec<String>,
}

#[derive(Deserialize, Default)]
struct ListQuery {
    sprint: Option<String>,
    kind: Option<String>,
    status: Option<String>,
}

#[derive(Deserialize, Default)]
struct RangeQuery {
    from: Option<String>,
    to: Option<String>,
    today: Option<String>,
    before: Option<i64>,
    limit: Option<i64>,
}

// ---- errors -------------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) enum E {
    NotFound(&'static str),
    Bad(&'static str),
    Conflict(&'static str, Value),
    Db,
}

impl From<rusqlite::Error> for E {
    fn from(_: rusqlite::Error) -> Self {
        E::Db
    }
}

fn respond(e: E) -> Response {
    match e {
        E::NotFound(what) => error(StatusCode::NOT_FOUND, what),
        E::Bad(what) => error(StatusCode::UNPROCESSABLE_ENTITY, what),
        E::Conflict(code, current) => (StatusCode::CONFLICT, Json(json!({"error": code, "code": code, "current": current}))).into_response(),
        E::Db => error(StatusCode::SERVICE_UNAVAILABLE, "projects_unavailable"),
    }
}

pub(crate) type R<T> = Result<T, E>;

pub(crate) async fn exec<T: Serialize + Send + 'static>(db: &Arc<Db>, ok: StatusCode, f: impl FnOnce(&mut Connection) -> R<T> + Send + 'static) -> Response {
    let db = db.clone();
    match tokio::task::spawn_blocking(move || db.run(|conn| Ok(f(conn)))).await {
        Ok(Ok(Ok(value))) => (ok, Json(value)).into_response(),
        Ok(Ok(Err(e))) => respond(e),
        _ => respond(E::Db),
    }
}

pub(crate) async fn exec_empty(db: &Arc<Db>, f: impl FnOnce(&mut Connection) -> R<()> + Send + 'static) -> Response {
    let db = db.clone();
    match tokio::task::spawn_blocking(move || db.run(|conn| Ok(f(conn)))).await {
        Ok(Ok(Ok(()))) => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(Err(e))) => respond(e),
        _ => respond(E::Db),
    }
}

// ---- storage ------------------------------------------------------------------------------

pub(crate) fn project_exists(conn: &Connection, project: &str) -> R<()> {
    conn.query_row("SELECT 1 FROM project WHERE id = ?1", [project], |_| Ok(())).optional()?.ok_or(E::NotFound("project_not_found"))
}

pub(crate) fn log(conn: &Connection, project: &str, seq: Option<i64>, kind: &str, detail: &str) -> R<()> {
    conn.execute(
        "INSERT INTO activity(project_id,ticket_seq,kind,detail,at) VALUES (?1,?2,?3,?4,?5)",
        params![project, seq, kind, detail.chars().take(300).collect::<String>(), now_ms()],
    )?;
    Ok(())
}

pub(crate) fn tickets(conn: &Connection, project: &str, only: Option<i64>) -> R<Vec<Ticket>> {
    let mut checks: HashMap<i64, Vec<Check>> = HashMap::new();
    let mut stmt = conn.prepare("SELECT ticket_seq,id,text,done FROM ticket_check WHERE project_id = ?1 ORDER BY ticket_seq, ord")?;
    for row in stmt.query_map([project], |r| Ok((r.get::<_, i64>(0)?, Check { id: r.get(1)?, text: r.get(2)?, done: r.get::<_, i64>(3)? != 0 })))? {
        let (seq, check) = row?;
        checks.entry(seq).or_default().push(check);
    }
    let mut links: HashMap<i64, Vec<String>> = HashMap::new();
    let mut stmt = conn.prepare("SELECT ticket_seq,evidence_id FROM ticket_evidence WHERE project_id = ?1 ORDER BY rowid")?;
    for row in stmt.query_map([project], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (seq, id) = row?;
        links.entry(seq).or_default().push(id);
    }
    let mut chats: HashMap<i64, Vec<String>> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT ticket_seq,chat_id FROM (
            SELECT ticket_seq,chat_id,created_at FROM chat_link WHERE project_id = ?1 AND ticket_seq IS NOT NULL
            UNION ALL SELECT ticket_seq,chat_id,created_at FROM ticket_chat WHERE project_id = ?1
         ) ORDER BY created_at",
    )?;
    for row in stmt.query_map([project], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (seq, id) = row?;
        let list = chats.entry(seq).or_default();
        if !list.contains(&id) {
            list.push(id);
        }
    }
    let mut stmt = conn.prepare(
        "SELECT seq,title,body,kind,status,due,sprint_id,claim_id,created_at,updated_at,done_at,version FROM ticket
         WHERE project_id = ?1 AND (?2 IS NULL OR seq = ?2)
         ORDER BY CASE status WHEN 'todo' THEN 0 WHEN 'doing' THEN 1 WHEN 'review' THEN 2 ELSE 3 END, rank, seq",
    )?;
    let rows = stmt.query_map(params![project, only], |r| {
        let seq: i64 = r.get(0)?;
        Ok(Ticket {
            id: format!("T-{seq}"),
            seq,
            title: r.get(1)?,
            body: r.get(2)?,
            kind: r.get(3)?,
            status: r.get(4)?,
            due: r.get(5)?,
            sprint_id: r.get(6)?,
            claim_id: r.get(7)?,
            checklist: Vec::new(),
            evidence_ids: Vec::new(),
            chat_ids: Vec::new(),
            created_at: r.get(8)?,
            updated_at: r.get(9)?,
            done_at: r.get(10)?,
            version: r.get(11)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let mut ticket = row?;
        ticket.checklist = checks.remove(&ticket.seq).unwrap_or_default();
        ticket.evidence_ids = links.remove(&ticket.seq).unwrap_or_default();
        ticket.chat_ids = chats.remove(&ticket.seq).unwrap_or_default();
        out.push(ticket);
    }
    Ok(out)
}

fn one_ticket(conn: &Connection, project: &str, seq: i64) -> R<Ticket> {
    tickets(conn, project, Some(seq))?.pop().ok_or(E::NotFound("ticket_not_found"))
}

fn sprint_exists(conn: &Connection, project: &str, id: &str) -> R<()> {
    conn.query_row("SELECT 1 FROM sprint WHERE id = ?1 AND project_id = ?2", params![id, project], |_| Ok(())).optional()?.ok_or(E::Bad("unknown_sprint"))
}

fn claim_exists(conn: &Connection, project: &str, id: &str) -> R<()> {
    conn.query_row("SELECT 1 FROM claim WHERE id = ?1 AND project_id = ?2", params![id, project], |_| Ok(())).optional()?.ok_or(E::Bad("unknown_claim"))
}

fn evidence_exists(conn: &Connection, project: &str, id: &str) -> R<()> {
    conn.query_row("SELECT 1 FROM evidence WHERE id = ?1 AND project_id = ?2", params![id, project], |_| Ok(())).optional()?.ok_or(E::Bad("unknown_evidence"))
}

fn check_status(status: &str) -> R<()> {
    STATUSES.contains(&status).then_some(()).ok_or(E::Bad("invalid_status"))
}
fn check_kind(kind: &str) -> R<()> {
    KINDS.contains(&kind).then_some(()).ok_or(E::Bad("invalid_kind"))
}
fn check_due(due: &str) -> R<()> {
    date_parts(due).map(|_| ()).ok_or(E::Bad("invalid_due"))
}

/// Ranks of a column ordered ascending, optionally leaving one ticket out.
fn column(conn: &Connection, project: &str, status: &str, without: Option<i64>) -> R<Vec<(i64, String)>> {
    let mut stmt = conn.prepare("SELECT seq,rank FROM ticket WHERE project_id = ?1 AND status = ?2 AND (?3 IS NULL OR seq <> ?3) ORDER BY rank, seq")?;
    let rows = stmt.query_map(params![project, status, without], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A rank for a ticket entering `status`, next to the `before`/`after` neighbour (or at the end).
/// A column whose keys have grown long is renumbered first.
fn place(conn: &Connection, project: &str, status: &str, without: Option<i64>, before: Option<i64>, after: Option<i64>) -> R<String> {
    let mut col = column(conn, project, status, without)?;
    if col.iter().any(|(_, rank)| rank.len() > 24) {
        for ((seq, _), key) in col.clone().into_iter().zip(spread(col.len())) {
            conn.execute("UPDATE ticket SET rank = ?1 WHERE project_id = ?2 AND seq = ?3", params![key, project, seq])?;
        }
        col = column(conn, project, status, without)?;
    }
    let (lo, hi) = if let Some(b) = before.and_then(|b| col.iter().position(|(s, _)| *s == b)) {
        (b.checked_sub(1).map(|i| col[i].1.as_str()), Some(col[b].1.as_str()))
    } else if let Some(a) = after.and_then(|a| col.iter().position(|(s, _)| *s == a)) {
        (Some(col[a].1.as_str()), col.get(a + 1).map(|(_, r)| r.as_str()))
    } else {
        (col.last().map(|(_, r)| r.as_str()), None)
    };
    Ok(rank_between(lo, hi))
}

/// A ticket made from a note: title, description and the evidence the note points at.
pub(crate) fn create_from_note(conn: &mut Connection, project: &str, title: String, body: String, kind: Option<String>, evidence_ids: Vec<String>) -> R<Ticket> {
    create_ticket(conn, project, CreateTicket { title, kind, status: None, due: None, sprint_id: None, claim_id: None, body: Some(body), evidence_ids, after_id: None, chat_id: None })
}

fn create_ticket(conn: &mut Connection, project: &str, input: CreateTicket) -> R<Ticket> {
    let title = clean(&input.title, MAX_TITLE).ok_or(E::Bad("invalid_title"))?;
    let kind = input.kind.unwrap_or_else(|| "read".into());
    let status = input.status.unwrap_or_else(|| "todo".into());
    check_kind(&kind)?;
    check_status(&status)?;
    if let Some(due) = &input.due {
        check_due(due)?;
    }
    let body = match &input.body {
        Some(body) if body.chars().count() > MAX_BODY => return Err(E::Bad("invalid_body")),
        Some(body) => body.clone(),
        None => String::new(),
    };
    if input.evidence_ids.len() > MAX_LINKS {
        return Err(E::Bad("too_many_links"));
    }
    let tx = conn.transaction()?;
    project_exists(&tx, project)?;
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM ticket WHERE project_id = ?1", [project], |r| r.get(0))?;
    if count >= MAX_TICKETS {
        return Err(E::Bad("ticket_limit"));
    }
    if let Some(id) = &input.sprint_id {
        sprint_exists(&tx, project, id)?;
    }
    if let Some(id) = &input.claim_id {
        claim_exists(&tx, project, id)?;
    }
    for id in &input.evidence_ids {
        evidence_exists(&tx, project, id)?;
    }
    let seq: i64 = tx.query_row("SELECT next_ticket FROM project WHERE id = ?1", [project], |r| r.get(0))?;
    tx.execute("UPDATE project SET next_ticket = ?2 WHERE id = ?1", params![project, seq + 1])?;
    let after = input.after_id.as_deref().and_then(parse_ticket_ref);
    let rank = place(&tx, project, &status, None, None, after)?;
    let now = now_ms();
    tx.execute(
        "INSERT INTO ticket(project_id,seq,title,body,kind,status,rank,due,sprint_id,claim_id,created_at,updated_at,done_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?11,?12)",
        params![project, seq, title, body, kind, status, rank, input.due, input.sprint_id, input.claim_id, now, (status == "done").then_some(now)],
    )?;
    for id in &input.evidence_ids {
        tx.execute("INSERT OR IGNORE INTO ticket_evidence(project_id,ticket_seq,evidence_id) VALUES (?1,?2,?3)", params![project, seq, id])?;
    }
    log(&tx, project, Some(seq), "created", &title)?;
    if let Some(chat) = &input.chat_id {
        if !(8..=64).contains(&chat.len()) || !chat.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(E::Bad("invalid_chat_id"));
        }
        tx.execute("INSERT OR IGNORE INTO ticket_chat(project_id,ticket_seq,chat_id,created_at) VALUES (?1,?2,?3,?4)", params![project, seq, chat, now])?;
        log(&tx, project, Some(seq), "chat", chat)?;
    }
    let ticket = one_ticket(&tx, project, seq)?;
    tx.commit()?;
    Ok(ticket)
}

fn patch_ticket(conn: &mut Connection, project: &str, seq: i64, patch: PatchTicket, if_match: Option<i64>) -> R<Ticket> {
    let tx = conn.transaction()?;
    let current = one_ticket(&tx, project, seq)?;
    if if_match.is_some_and(|v| v != current.version) {
        return Err(E::Conflict("VERSION_CONFLICT", serde_json::to_value(&current).unwrap_or_default()));
    }
    let mut changed: Vec<&str> = Vec::new();
    if let Some(title) = &patch.title {
        let title = clean(title, MAX_TITLE).ok_or(E::Bad("invalid_title"))?;
        tx.execute("UPDATE ticket SET title = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, title])?;
        changed.push("title");
    }
    if let Some(body) = &patch.body {
        if body.chars().count() > MAX_BODY {
            return Err(E::Bad("invalid_body"));
        }
        tx.execute("UPDATE ticket SET body = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, body])?;
        changed.push("body");
    }
    if let Some(kind) = &patch.kind {
        check_kind(kind)?;
        tx.execute("UPDATE ticket SET kind = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, kind])?;
        changed.push("kind");
    }
    if let Some(due) = &patch.due {
        if let Some(due) = due {
            check_due(due)?;
        }
        tx.execute("UPDATE ticket SET due = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, due])?;
        log(&tx, project, Some(seq), "due", due.as_deref().unwrap_or("없음"))?;
    }
    if let Some(sprint) = &patch.sprint_id {
        if let Some(id) = sprint {
            sprint_exists(&tx, project, id)?;
        }
        tx.execute("UPDATE ticket SET sprint_id = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, sprint])?;
        log(&tx, project, Some(seq), "sprint", sprint.as_deref().unwrap_or("백로그"))?;
    }
    if let Some(claim) = &patch.claim_id {
        if let Some(id) = claim {
            claim_exists(&tx, project, id)?;
        }
        tx.execute("UPDATE ticket SET claim_id = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, claim])?;
        changed.push("claim");
    }
    if let Some(items) = &patch.checklist {
        if items.len() > MAX_CHECKS {
            return Err(E::Bad("too_many_checks"));
        }
        let mut seen = std::collections::HashSet::new();
        tx.execute("DELETE FROM ticket_check WHERE project_id = ?1 AND ticket_seq = ?2", params![project, seq])?;
        for (order, item) in items.iter().enumerate() {
            let text = clean(&item.text, MAX_TITLE).ok_or(E::Bad("invalid_check"))?;
            let id = item.id.clone().filter(|id| !id.is_empty() && id.len() <= 64 && seen.insert(id.clone())).unwrap_or_else(|| loop {
                let id = new_id().chars().take(12).collect::<String>();
                if seen.insert(id.clone()) {
                    break id;
                }
            });
            tx.execute("INSERT INTO ticket_check(project_id,ticket_seq,id,text,done,ord) VALUES (?1,?2,?3,?4,?5,?6)", params![project, seq, id, text, i64::from(item.done), order as i64])?;
        }
        changed.push("checklist");
    }
    if !changed.is_empty() {
        log(&tx, project, Some(seq), "edit", &changed.join(", "))?;
    }
    tx.execute("UPDATE ticket SET version = version + 1, updated_at = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, now_ms()])?;
    let ticket = one_ticket(&tx, project, seq)?;
    tx.commit()?;
    Ok(ticket)
}

fn move_ticket(conn: &mut Connection, project: &str, seq: i64, input: MoveTicket, if_match: Option<i64>) -> R<Ticket> {
    check_status(&input.status)?;
    let tx = conn.transaction()?;
    let current = one_ticket(&tx, project, seq)?;
    if if_match.is_some_and(|v| v != current.version) {
        return Err(E::Conflict("VERSION_CONFLICT", serde_json::to_value(&current).unwrap_or_default()));
    }
    let rank = place(&tx, project, &input.status, Some(seq), input.before_id.as_deref().and_then(parse_ticket_ref), input.after_id.as_deref().and_then(parse_ticket_ref))?;
    let now = now_ms();
    let done_at = match (current.status != input.status, input.status.as_str()) {
        (true, "done") => Some(now),
        (true, _) => None,
        (false, _) => current.done_at,
    };
    tx.execute(
        "UPDATE ticket SET status = ?3, rank = ?4, done_at = ?5, version = version + 1, updated_at = ?6 WHERE project_id = ?1 AND seq = ?2",
        params![project, seq, input.status, rank, done_at, now],
    )?;
    if let Some(sprint) = &input.sprint_id {
        if let Some(id) = sprint {
            sprint_exists(&tx, project, id)?;
        }
        tx.execute("UPDATE ticket SET sprint_id = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, sprint])?;
    }
    if current.status != input.status {
        log(&tx, project, Some(seq), "status", &format!("{}→{}", current.status, input.status))?;
    }
    let ticket = one_ticket(&tx, project, seq)?;
    tx.commit()?;
    Ok(ticket)
}

fn delete_ticket(conn: &mut Connection, project: &str, seq: i64) -> R<()> {
    let tx = conn.transaction()?;
    let ticket = one_ticket(&tx, project, seq)?;
    tx.execute("DELETE FROM ticket WHERE project_id = ?1 AND seq = ?2", params![project, seq])?;
    tx.execute("UPDATE chat_link SET ticket_seq = NULL WHERE project_id = ?1 AND ticket_seq = ?2", params![project, seq])?;
    log(&tx, project, None, "deleted", &format!("T-{seq} {}", ticket.title))?;
    tx.commit()?;
    Ok(())
}

fn link_evidence(conn: &mut Connection, project: &str, seq: i64, evidence: &str, add: bool) -> R<Ticket> {
    let tx = conn.transaction()?;
    let current = one_ticket(&tx, project, seq)?;
    if add {
        evidence_exists(&tx, project, evidence)?;
        if current.evidence_ids.len() >= MAX_LINKS {
            return Err(E::Bad("too_many_links"));
        }
        tx.execute("INSERT OR IGNORE INTO ticket_evidence(project_id,ticket_seq,evidence_id) VALUES (?1,?2,?3)", params![project, seq, evidence])?;
    } else {
        tx.execute("DELETE FROM ticket_evidence WHERE project_id = ?1 AND ticket_seq = ?2 AND evidence_id = ?3", params![project, seq, evidence])?;
    }
    tx.execute("UPDATE ticket SET version = version + 1, updated_at = ?3 WHERE project_id = ?1 AND seq = ?2", params![project, seq, now_ms()])?;
    log(&tx, project, Some(seq), if add { "link" } else { "unlink" }, evidence)?;
    let ticket = one_ticket(&tx, project, seq)?;
    tx.commit()?;
    Ok(ticket)
}

pub(crate) fn sprints(conn: &Connection, project: &str) -> R<Vec<Sprint>> {
    let mut stmt = conn.prepare("SELECT id,name,start_date,end_date,goal,closed_at,version FROM sprint WHERE project_id = ?1 ORDER BY start_date, id")?;
    let rows = stmt.query_map([project], |r| Ok(Sprint { id: r.get(0)?, name: r.get(1)?, start: r.get(2)?, end: r.get(3)?, goal: r.get(4)?, closed_at: r.get(5)?, version: r.get(6)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn overlap(conn: &Connection, project: &str, except: Option<&str>, start: &str, end: &str) -> R<()> {
    let hit: Option<String> = conn
        .query_row(
            "SELECT name FROM sprint WHERE project_id = ?1 AND (?2 IS NULL OR id <> ?2) AND start_date <= ?4 AND end_date >= ?3 LIMIT 1",
            params![project, except, start, end],
            |r| r.get(0),
        )
        .optional()?;
    match hit {
        Some(name) => Err(E::Conflict("SPRINT_OVERLAP", json!({"with": name}))),
        None => Ok(()),
    }
}

fn save_sprint(conn: &mut Connection, project: &str, id: Option<&str>, input: SprintIn) -> R<Sprint> {
    let tx = conn.transaction()?;
    project_exists(&tx, project)?;
    let existing = match id {
        Some(id) => Some(sprints(&tx, project)?.into_iter().find(|s| s.id == id).ok_or(E::NotFound("sprint_not_found"))?),
        None => None,
    };
    let name = match (&input.name, &existing) {
        (Some(name), _) => clean(name, 80).ok_or(E::Bad("invalid_name"))?,
        (None, Some(e)) => e.name.clone(),
        (None, None) => return Err(E::Bad("invalid_name")),
    };
    let start = input.start.clone().or_else(|| existing.as_ref().map(|e| e.start.clone())).ok_or(E::Bad("invalid_date"))?;
    let end = input.end.clone().or_else(|| existing.as_ref().map(|e| e.end.clone())).ok_or(E::Bad("invalid_date"))?;
    if date_parts(&start).is_none() || date_parts(&end).is_none() || end < start {
        return Err(E::Bad("invalid_date"));
    }
    let goal = match &input.goal {
        Some(goal) if goal.chars().count() > 200 => return Err(E::Bad("invalid_goal")),
        Some(goal) => goal.trim().to_owned(),
        None => existing.as_ref().map(|e| e.goal.clone()).unwrap_or_default(),
    };
    overlap(&tx, project, id, &start, &end)?;
    let sprint_id = match id {
        Some(id) => {
            tx.execute("UPDATE sprint SET name=?2,start_date=?3,end_date=?4,goal=?5,version=version+1 WHERE id=?1", params![id, name, start, end, goal])?;
            id.to_owned()
        }
        None => {
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM sprint WHERE project_id = ?1", [project], |r| r.get(0))?;
            if count >= MAX_SPRINTS {
                return Err(E::Bad("sprint_limit"));
            }
            let id = new_id();
            tx.execute("INSERT INTO sprint(id,project_id,name,start_date,end_date,goal) VALUES (?1,?2,?3,?4,?5,?6)", params![id, project, name, start, end, goal])?;
            id
        }
    };
    log(&tx, project, None, "sprint", &format!("{name} {start}~{end}"))?;
    let sprint = sprints(&tx, project)?.into_iter().find(|s| s.id == sprint_id).ok_or(E::Db)?;
    tx.commit()?;
    Ok(sprint)
}

fn close_sprint(conn: &mut Connection, project: &str, id: &str, input: CloseIn) -> R<Value> {
    let tx = conn.transaction()?;
    let all = sprints(&tx, project)?;
    let sprint = all.iter().find(|s| s.id == id).ok_or(E::NotFound("sprint_not_found"))?;
    if sprint.closed_at.is_some() {
        return Err(E::Bad("already_closed"));
    }
    let open: Vec<i64> = {
        let mut stmt = tx.prepare("SELECT seq FROM ticket WHERE project_id = ?1 AND sprint_id = ?2 AND status <> 'done'")?;
        stmt.query_map(params![project, id], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    let done: i64 = tx.query_row("SELECT COUNT(*) FROM ticket WHERE project_id = ?1 AND sprint_id = ?2 AND status = 'done'", params![project, id], |r| r.get(0))?;
    let target: Option<String> = match input.carry.as_str() {
        "next" => {
            let next = match &input.next_sprint_id {
                Some(next) => all.iter().find(|s| s.id == *next && s.id != id && s.closed_at.is_none()),
                None => all.iter().find(|s| s.start > sprint.end && s.closed_at.is_none()),
            };
            Some(next.ok_or(E::Bad("no_next_sprint"))?.id.clone())
        }
        "backlog" | "keep" => None,
        _ => return Err(E::Bad("invalid_carry")),
    };
    if input.carry != "keep" {
        for seq in &open {
            tx.execute("UPDATE ticket SET sprint_id = ?3, version = version + 1, updated_at = ?4 WHERE project_id = ?1 AND seq = ?2", params![project, seq, target, now_ms()])?;
        }
    }
    tx.execute("UPDATE sprint SET closed_at = ?2, version = version + 1 WHERE id = ?1", params![id, now_ms()])?;
    log(&tx, project, None, "sprint", &format!("{} 끝 · {}/{} 완료", sprint.name, done, done + open.len() as i64))?;
    tx.commit()?;
    Ok(json!({"closed": id, "done": done, "carried": if input.carry == "keep" { 0 } else { open.len() }, "carry": input.carry}))
}

fn delete_sprint(conn: &mut Connection, project: &str, id: &str) -> R<()> {
    let tx = conn.transaction()?;
    if tx.execute("DELETE FROM sprint WHERE id = ?1 AND project_id = ?2", params![id, project])? == 0 {
        return Err(E::NotFound("sprint_not_found"));
    }
    tx.execute("UPDATE ticket SET sprint_id = NULL WHERE project_id = ?1 AND sprint_id = ?2", params![project, id])?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn deadlines(conn: &Connection, project: &str) -> R<Vec<Deadline>> {
    let mut stmt = conn.prepare("SELECT id,name,at,tz FROM deadline WHERE project_id = ?1 ORDER BY at, id")?;
    let rows = stmt.query_map([project], |r| Ok(Deadline { id: r.get(0)?, name: r.get(1)?, at: r.get(2)?, tz: r.get(3)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn save_deadline(conn: &mut Connection, project: &str, id: Option<&str>, input: DeadlineIn) -> R<Deadline> {
    let tx = conn.transaction()?;
    project_exists(&tx, project)?;
    let existing = match id {
        Some(id) => Some(deadlines(&tx, project)?.into_iter().find(|d| d.id == id).ok_or(E::NotFound("deadline_not_found"))?),
        None => None,
    };
    let name = match (&input.name, &existing) {
        (Some(name), _) => clean(name, 120).ok_or(E::Bad("invalid_name"))?,
        (None, Some(e)) => e.name.clone(),
        (None, None) => return Err(E::Bad("invalid_name")),
    };
    let at = input.at.clone().or_else(|| existing.as_ref().map(|e| e.at.clone())).ok_or(E::Bad("invalid_date"))?;
    let tz = input.tz.clone().or_else(|| existing.as_ref().map(|e| e.tz.clone())).unwrap_or_else(|| "UTC".into());
    if datetime_parts(&at).is_none() {
        return Err(E::Bad("invalid_date"));
    }
    if tz_offset_minutes(&tz).is_none() {
        return Err(E::Bad("invalid_timezone"));
    }
    let deadline_id = match id {
        Some(id) => {
            tx.execute("UPDATE deadline SET name=?2,at=?3,tz=?4 WHERE id=?1", params![id, name, at, tz])?;
            id.to_owned()
        }
        None => {
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM deadline WHERE project_id = ?1", [project], |r| r.get(0))?;
            if count >= MAX_DEADLINES {
                return Err(E::Bad("deadline_limit"));
            }
            let id = new_id();
            tx.execute("INSERT INTO deadline(id,project_id,name,at,tz) VALUES (?1,?2,?3,?4,?5)", params![id, project, name, at, tz])?;
            id
        }
    };
    log(&tx, project, None, "deadline", &format!("{name} {at} {tz}"))?;
    let deadline = deadlines(&tx, project)?.into_iter().find(|d| d.id == deadline_id).ok_or(E::Db)?;
    tx.commit()?;
    Ok(deadline)
}

pub(crate) fn activity(conn: &Connection, project: &str, before: Option<i64>, limit: i64) -> R<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT id,ticket_seq,kind,detail,at FROM activity WHERE project_id = ?1 AND (?2 IS NULL OR id < ?2) ORDER BY id DESC LIMIT ?3")?;
    let rows = stmt.query_map(params![project, before, limit.clamp(1, 100)], |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "ticketId": r.get::<_, Option<i64>>(1)?.map(|s| format!("T-{s}")), "kind": r.get::<_, String>(2)?, "detail": r.get::<_, String>(3)?, "at": r.get::<_, i64>(4)?}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn calendar(conn: &Connection, project: &str, from: &str, to: &str) -> R<Value> {
    let (a, b) = (day_number(from).ok_or(E::Bad("invalid_date"))?, day_number(to).ok_or(E::Bad("invalid_date"))?);
    if b < a || b - a > 62 {
        return Err(E::Bad("invalid_range"));
    }
    project_exists(conn, project)?;
    let ts: Vec<Ticket> = tickets(conn, project, None)?.into_iter().filter(|t| t.due.as_deref().is_some_and(|d| d >= from && d <= to)).collect();
    let ss: Vec<Sprint> = sprints(conn, project)?.into_iter().filter(|s| s.start.as_str() <= to && s.end.as_str() >= from).collect();
    let ds: Vec<Deadline> = deadlines(conn, project)?.into_iter().filter(|d| d.at.get(..10).is_some_and(|day| day >= from && day <= to)).collect();
    Ok(json!({"tickets": ts, "sprints": ss, "deadlines": ds}))
}

fn overview(conn: &Connection, project: &str, today: &str) -> R<Value> {
    project_exists(conn, project)?;
    let all = tickets(conn, project, None)?;
    let mut counts = json!({"todo": 0, "doing": 0, "review": 0, "done": 0});
    for t in &all {
        counts[t.status.as_str()] = json!(counts[t.status.as_str()].as_i64().unwrap_or(0) + 1);
    }
    let spr = sprints(conn, project)?;
    let current = spr.iter().find(|s| s.closed_at.is_none() && s.start.as_str() <= today && s.end.as_str() >= today);
    let current_json = current.map(|s| {
        let mine: Vec<&Ticket> = all.iter().filter(|t| t.sprint_id.as_deref() == Some(s.id.as_str())).collect();
        json!({"sprint": s, "total": mine.len(), "done": mine.iter().filter(|t| t.status == "done").count()})
    });
    let overdue_sprint = spr.iter().find(|s| s.closed_at.is_none() && s.end.as_str() < today).map(|s| s.id.clone());
    let mut upcoming: Vec<Value> = all
        .iter()
        .filter(|t| t.status != "done")
        .filter_map(|t| t.due.as_ref().map(|d| json!({"kind": "ticket", "id": t.id, "title": t.title, "date": d, "ticketKind": t.kind})))
        .collect();
    for d in deadlines(conn, project)? {
        if let Some(day) = d.at.get(..10).filter(|day| *day >= today) {
            upcoming.push(json!({"kind": "deadline", "id": d.id, "title": d.name, "date": day, "at": d.at, "tz": d.tz}));
        }
    }
    upcoming.sort_by(|x, y| x["date"].as_str().cmp(&y["date"].as_str()));
    upcoming.truncate(5);
    let mut stmt = conn.prepare("SELECT id,title,(SELECT COUNT(*) FROM evidence WHERE claim_id = claim.id) FROM claim WHERE project_id = ?1 ORDER BY ord, rowid")?;
    let claims: Vec<Value> = stmt
        .query_map([project], |r| Ok(json!({"id": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "evidenceCount": r.get::<_, i64>(2)?})))?
        .collect::<Result<_, _>>()?;
    Ok(json!({"projectId": project, "counts": counts, "currentSprint": current_json, "overdueSprintId": overdue_sprint, "upcoming": upcoming, "recent": activity(conn, project, None, 10)?, "claims": claims}))
}

fn set_chat_link(conn: &mut Connection, chat_id: &str, input: ChatLinkIn) -> R<Value> {
    if !(8..=64).contains(&chat_id.len()) || !chat_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(E::Bad("invalid_chat_id"));
    }
    if !valid_project_id(&input.project_id) {
        return Err(E::Bad("invalid_project_id"));
    }
    let tx = conn.transaction()?;
    project_exists(&tx, &input.project_id)?;
    let seq = match &input.ticket_id {
        Some(t) => {
            let seq = parse_ticket_ref(t).ok_or(E::Bad("invalid_ticket"))?;
            one_ticket(&tx, &input.project_id, seq)?;
            Some(seq)
        }
        None => None,
    };
    let note_seq = match &input.note_id {
        Some(n) => {
            let seq = crate::project_notes::parse_note_ref(n).ok_or(E::Bad("invalid_note"))?;
            let known = tx.query_row("SELECT 1 FROM note WHERE project_id = ?1 AND seq = ?2", params![input.project_id, seq], |_| Ok(())).optional()?.is_some();
            if !known {
                return Err(E::Bad("invalid_note"));
            }
            Some(seq)
        }
        None => None,
    };
    let purpose = match input.purpose.as_deref() {
        None => None,
        Some("memory") => Some("memory"),
        Some(_) => return Err(E::Bad("invalid_purpose")),
    };
    tx.execute(
        "INSERT INTO chat_link(chat_id,project_id,ticket_seq,note_seq,purpose,created_at) VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(chat_id) DO UPDATE SET project_id=?2, ticket_seq=?3, note_seq=?4, purpose=?5",
        params![chat_id, input.project_id, seq, note_seq, purpose, now_ms()],
    )?;
    if let Some(seq) = seq {
        log(&tx, &input.project_id, Some(seq), "chat", chat_id)?;
    }
    tx.commit()?;
    Ok(json!({"chatId": chat_id, "projectId": input.project_id, "ticketId": seq.map(|s| format!("T-{s}")), "noteId": note_seq.map(|s| format!("N-{s}")), "purpose": purpose}))
}

/// The link of one chat, for the node's prompt and the chat screen.
pub(crate) fn chat_link(conn: &Connection, chat_id: &str) -> Option<(String, Option<i64>)> {
    conn.query_row("SELECT project_id,ticket_seq FROM chat_link WHERE chat_id = ?1", [chat_id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten()
}

fn chat_draft(conn: &Connection, project: &str, seq: i64, input: DraftIn) -> R<Value> {
    let ticket = one_ticket(conn, project, seq)?;
    let (name, question): (String, String) = conn.query_row("SELECT name,question FROM project WHERE id = ?1", [project], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|_| E::NotFound("project_not_found"))?;
    let wants = |key: &str| input.include.is_empty() || input.include.iter().any(|i| i == key);
    let mut text = String::new();
    let mut chips = Vec::new();
    if wants("project") {
        text.push_str(&format!("[프로젝트] {name}\n연구 질문: {question}\n\n"));
        chips.push(json!({"kind": "project", "label": name}));
    }
    if wants("ticket") {
        text.push_str(&format!("[티켓 {}] {} ({} · {})\n", ticket.id, ticket.title, ticket.kind, ticket.status));
        if let Some(due) = &ticket.due {
            text.push_str(&format!("마감: {due}\n"));
        }
        if !ticket.body.trim().is_empty() {
            text.push_str(&format!("{}\n", ticket.body.trim()));
        }
        for c in &ticket.checklist {
            text.push_str(&format!("- [{}] {}\n", if c.done { "x" } else { " " }, c.text));
        }
        text.push('\n');
        chips.push(json!({"kind": "ticket", "label": format!("{} {}", ticket.id, ticket.title)}));
    }
    for id in &ticket.evidence_ids {
        if !wants(&format!("evidence:{id}")) {
            continue;
        }
        let row: Option<(String, Option<i64>, Option<String>)> = conn.query_row("SELECT title,page,quote FROM evidence WHERE id = ?1 AND project_id = ?2", params![id, project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        if let Some((title, page, quote)) = row {
            let page = page.map(|p| format!(" p.{p}")).unwrap_or_default();
            text.push_str(&format!("❝ {title}{page}: {}\n", quote.unwrap_or_default().chars().take(400).collect::<String>()));
            chips.push(json!({"kind": "evidence", "id": id, "label": format!("{title}{page}")}));
        }
    }
    let truncated = text.chars().count() > 12_000;
    let text: String = text.chars().take(12_000).collect();
    Ok(json!({
        "chips": chips,
        "files": [{"name": format!("postudio-ticket-{}.txt", ticket.id), "text": text}],
        "prompt": format!("{} “{}” 작업을 이어서 도와줘.", ticket.id, ticket.title),
        "truncated": truncated,
    }))
}

// ---- calendar export ----------------------------------------------------------------------

fn ics_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\n', "\\n").replace('\r', "")
}

/// Content lines are folded at 75 octets, continuation lines start with one space.
fn ics_fold(line: &str) -> String {
    let mut out = String::new();
    let mut width = 0;
    for ch in line.chars() {
        let len = ch.len_utf8();
        if width + len > 74 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(ch);
        width += len;
    }
    out
}

fn compact_date(date: &str) -> String {
    date.replace('-', "")
}

/// UTC `YYYYMMDDTHHMMSSZ` for a wall-clock deadline in a zone with a fixed offset.
fn deadline_utc(at: &str, tz: &str) -> Option<String> {
    let (date, h, m) = datetime_parts(at)?;
    let total = h as i64 * 60 + m as i64 - i64::from(tz_offset_minutes(tz)?);
    let day = total.div_euclid(1440);
    let minutes = total.rem_euclid(1440);
    Some(format!("{}T{:02}{:02}00Z", compact_date(&add_days(&date, day)?), minutes / 60, minutes % 60))
}

pub(crate) fn build_ics(project_id: &str, project_name: &str, tickets: &[Ticket], deadlines: &[Deadline], sprints: &[Sprint], stamp: &str) -> String {
    let mut lines = vec!["BEGIN:VCALENDAR".to_owned(), "VERSION:2.0".into(), "PRODID:-//Postudio//Research Project//KO".into(), "CALSCALE:GREGORIAN".into(), format!("X-WR-CALNAME:{}", ics_escape(project_name))];
    let mut event = |uid: String, summary: String, start: String, end: Option<String>, date_only: bool| {
        lines.push("BEGIN:VEVENT".into());
        lines.push(format!("UID:{uid}@postudio"));
        lines.push(format!("DTSTAMP:{stamp}"));
        if date_only {
            lines.push(format!("DTSTART;VALUE=DATE:{start}"));
            if let Some(end) = end {
                lines.push(format!("DTEND;VALUE=DATE:{end}"));
            }
        } else {
            lines.push(format!("DTSTART:{start}"));
        }
        lines.push(format!("SUMMARY:{}", ics_escape(&summary)));
        lines.push("END:VEVENT".into());
    };
    for t in tickets.iter().filter(|t| t.status != "done") {
        if let Some(due) = &t.due
            && let Some(next) = add_days(due, 1)
        {
            event(format!("{project_id}-{}", t.id), format!("{} {}", t.id, t.title), compact_date(due), Some(compact_date(&next)), true);
        }
    }
    for d in deadlines {
        if let Some(start) = deadline_utc(&d.at, &d.tz) {
            event(format!("{project_id}-deadline-{}", d.id), format!("⚑ {}", d.name), start, None, false);
        }
    }
    for s in sprints {
        if let Some(next) = add_days(&s.end, 1) {
            event(format!("{project_id}-sprint-{}", s.id), s.name.clone(), compact_date(&s.start), Some(compact_date(&next)), true);
        }
    }
    lines.push("END:VCALENDAR".into());
    lines.iter().map(|l| ics_fold(l)).collect::<Vec<_>>().join("\r\n") + "\r\n"
}

// ---- routes -------------------------------------------------------------------------------

pub fn router(db: Arc<Db>) -> Router {
    let small = DefaultBodyLimit::max(64 * 1024);
    Router::new()
        .route("/api/projects/{id}/tickets", get(list_tickets).post(post_ticket).layer(small.clone()))
        .route("/api/projects/{id}/tickets/{tid}", get(get_ticket).patch(patch_ticket_route).delete(delete_ticket_route).layer(small.clone()))
        .route("/api/projects/{id}/tickets/{tid}/move", post(move_ticket_route).layer(small.clone()))
        .route("/api/projects/{id}/tickets/{tid}/links", post(add_link).layer(small.clone()))
        .route("/api/projects/{id}/tickets/{tid}/links/{eid}", axum::routing::delete(remove_link))
        .route("/api/projects/{id}/tickets/{tid}/chat-draft", post(post_chat_draft).layer(small.clone()))
        .route("/api/projects/{id}/sprints", get(list_sprints).post(post_sprint).layer(small.clone()))
        .route("/api/projects/{id}/sprints/{sid}", axum::routing::patch(patch_sprint).delete(remove_sprint).layer(small.clone()))
        .route("/api/projects/{id}/sprints/{sid}/close", post(post_close).layer(small.clone()))
        .route("/api/projects/{id}/deadlines", get(list_deadlines).post(post_deadline).layer(small.clone()))
        .route("/api/projects/{id}/deadlines/{did}", axum::routing::patch(patch_deadline).delete(remove_deadline).layer(small.clone()))
        .route("/api/projects/{id}/calendar", get(get_calendar))
        .route("/api/projects/{id}/calendar.ics", get(get_ics))
        .route("/api/projects/{id}/overview", get(get_overview))
        .route("/api/projects/{id}/activity", get(get_activity))
        .route("/api/chats/{chat_id}/project", get(get_chat_link).put(put_chat_link).delete(delete_chat_link).layer(small))
        .with_state(db)
}

type Db_ = State<Arc<Db>>;

fn bad_project() -> Response {
    error(StatusCode::BAD_REQUEST, "invalid_project_id")
}
fn bad_ticket() -> Response {
    error(StatusCode::BAD_REQUEST, "invalid_ticket_id")
}
fn if_match(headers: &HeaderMap) -> Option<i64> {
    headers.get(header::IF_MATCH)?.to_str().ok()?.trim().trim_matches('"').parse().ok()
}

async fn list_tickets(State(db): Db_, Path(id): Path<String>, Query(q): Query<ListQuery>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    let today = today_utc();
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        let sprint_filter = match q.sprint.as_deref() {
            None | Some("all") | Some("") => None,
            Some("backlog") => Some(None),
            Some("current") => Some(sprints(c, &id)?.into_iter().find(|s| s.closed_at.is_none() && s.start <= today && s.end >= today).map(|s| s.id)),
            Some(other) => Some(Some(other.to_owned())),
        };
        let list: Vec<Ticket> = tickets(c, &id, None)?
            .into_iter()
            .filter(|t| q.kind.as_deref().is_none_or(|k| t.kind == k) && q.status.as_deref().is_none_or(|s| t.status == s))
            .filter(|t| sprint_filter.as_ref().is_none_or(|f| t.sprint_id == *f))
            .collect();
        Ok(json!({"tickets": list}))
    })
    .await
}

async fn post_ticket(State(db): Db_, Path(id): Path<String>, Json(input): Json<CreateTicket>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::CREATED, move |c| create_ticket(c, &id, input)).await
}

async fn get_ticket(State(db): Db_, Path((id, tid)): Path<(String, String)>) -> Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_ticket_ref(&tid)) else { return bad_ticket() };
    exec(&db, StatusCode::OK, move |c| one_ticket(c, &id, seq)).await
}

async fn patch_ticket_route(State(db): Db_, headers: HeaderMap, Path((id, tid)): Path<(String, String)>, Json(patch): Json<PatchTicket>) -> Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_ticket_ref(&tid)) else { return bad_ticket() };
    let version = if_match(&headers);
    exec(&db, StatusCode::OK, move |c| patch_ticket(c, &id, seq, patch, version)).await
}

async fn move_ticket_route(State(db): Db_, headers: HeaderMap, Path((id, tid)): Path<(String, String)>, Json(input): Json<MoveTicket>) -> Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_ticket_ref(&tid)) else { return bad_ticket() };
    let version = if_match(&headers);
    exec(&db, StatusCode::OK, move |c| move_ticket(c, &id, seq, input, version)).await
}

async fn delete_ticket_route(State(db): Db_, Path((id, tid)): Path<(String, String)>) -> Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_ticket_ref(&tid)) else { return bad_ticket() };
    exec_empty(&db, move |c| delete_ticket(c, &id, seq)).await
}

async fn add_link(State(db): Db_, Path((id, tid)): Path<(String, String)>, Json(body): Json<LinkBody>) -> Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_ticket_ref(&tid)) else { return bad_ticket() };
    exec(&db, StatusCode::OK, move |c| link_evidence(c, &id, seq, &body.evidence_id, true)).await
}

async fn remove_link(State(db): Db_, Path((id, tid, eid)): Path<(String, String, String)>) -> Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_ticket_ref(&tid)) else { return bad_ticket() };
    exec(&db, StatusCode::OK, move |c| link_evidence(c, &id, seq, &eid, false)).await
}

async fn post_chat_draft(State(db): Db_, Path((id, tid)): Path<(String, String)>, body: Option<Json<DraftIn>>) -> Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_ticket_ref(&tid)) else { return bad_ticket() };
    let input = body.map(|Json(b)| b).unwrap_or_default();
    exec(&db, StatusCode::OK, move |c| chat_draft(c, &id, seq, input)).await
}

async fn list_sprints(State(db): Db_, Path(id): Path<String>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        Ok(json!({"sprints": sprints(c, &id)?}))
    })
    .await
}

async fn post_sprint(State(db): Db_, Path(id): Path<String>, Json(input): Json<SprintIn>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::CREATED, move |c| save_sprint(c, &id, None, input)).await
}

async fn patch_sprint(State(db): Db_, Path((id, sid)): Path<(String, String)>, Json(input): Json<SprintIn>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::OK, move |c| save_sprint(c, &id, Some(&sid), input)).await
}

async fn remove_sprint(State(db): Db_, Path((id, sid)): Path<(String, String)>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec_empty(&db, move |c| delete_sprint(c, &id, &sid)).await
}

async fn post_close(State(db): Db_, Path((id, sid)): Path<(String, String)>, Json(input): Json<CloseIn>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::OK, move |c| close_sprint(c, &id, &sid, input)).await
}

async fn list_deadlines(State(db): Db_, Path(id): Path<String>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        Ok(json!({"deadlines": deadlines(c, &id)?}))
    })
    .await
}

async fn post_deadline(State(db): Db_, Path(id): Path<String>, Json(input): Json<DeadlineIn>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::CREATED, move |c| save_deadline(c, &id, None, input)).await
}

async fn patch_deadline(State(db): Db_, Path((id, did)): Path<(String, String)>, Json(input): Json<DeadlineIn>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::OK, move |c| save_deadline(c, &id, Some(&did), input)).await
}

async fn remove_deadline(State(db): Db_, Path((id, did)): Path<(String, String)>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec_empty(&db, move |c| {
        if c.execute("DELETE FROM deadline WHERE id = ?1 AND project_id = ?2", params![did, id])? == 0 {
            return Err(E::NotFound("deadline_not_found"));
        }
        Ok(())
    })
    .await
}

async fn get_calendar(State(db): Db_, Path(id): Path<String>, Query(q): Query<RangeQuery>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    let (Some(from), Some(to)) = (q.from, q.to) else { return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_range") };
    exec(&db, StatusCode::OK, move |c| calendar(c, &id, &from, &to)).await
}

async fn get_ics(State(db): Db_, Path(id): Path<String>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    let dbc = db.clone();
    let result = tokio::task::spawn_blocking(move || {
        dbc.run(|c| {
            Ok((|| -> R<String> {
                let name: String = c.query_row("SELECT name FROM project WHERE id = ?1", [&id], |r| r.get(0)).map_err(|_| E::NotFound("project_not_found"))?;
                let today = today_utc();
                let stamp = format!("{}T000000Z", compact_date(&today));
                Ok(build_ics(&id, &name, &tickets(c, &id, None)?, &deadlines(c, &id)?, &sprints(c, &id)?, &stamp))
            })())
        })
    })
    .await;
    match result {
        Ok(Ok(Ok(text))) => (StatusCode::OK, [(header::CONTENT_TYPE, "text/calendar; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"project.ics\"")], text).into_response(),
        Ok(Ok(Err(e))) => respond(e),
        _ => respond(E::Db),
    }
}

async fn get_overview(State(db): Db_, Path(id): Path<String>, Query(q): Query<RangeQuery>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    let today = q.today.filter(|d| date_parts(d).is_some()).unwrap_or_else(today_utc);
    exec(&db, StatusCode::OK, move |c| overview(c, &id, &today)).await
}

async fn get_activity(State(db): Db_, Path(id): Path<String>, Query(q): Query<RangeQuery>) -> Response {
    if !valid_project_id(&id) {
        return bad_project();
    }
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        Ok(json!({"activity": activity(c, &id, q.before, q.limit.unwrap_or(30))?}))
    })
    .await
}

async fn get_chat_link(State(db): Db_, Path(chat_id): Path<String>) -> Response {
    exec(&db, StatusCode::OK, move |c| {
        let row: Option<(String, Option<i64>, Option<i64>, Option<String>)> = c
            .query_row("SELECT project_id,ticket_seq,note_seq,purpose FROM chat_link WHERE chat_id = ?1", [&chat_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        Ok(match row {
            Some((project, ticket, note, purpose)) => json!({"projectId": project, "ticketId": ticket.map(|s| format!("T-{s}")), "noteId": note.map(|s| format!("N-{s}")), "purpose": purpose}),
            None => json!({"projectId": null, "ticketId": null, "noteId": null, "purpose": null}),
        })
    })
    .await
}

async fn put_chat_link(State(db): Db_, Path(chat_id): Path<String>, Json(input): Json<ChatLinkIn>) -> Response {
    exec(&db, StatusCode::OK, move |c| set_chat_link(c, &chat_id, input)).await
}

async fn delete_chat_link(State(db): Db_, Path(chat_id): Path<String>) -> Response {
    exec_empty(&db, move |c| {
        c.execute("DELETE FROM chat_link WHERE chat_id = ?1", [&chat_id])?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_keys_stay_ordered_under_many_insertions() {
        let mut keys: Vec<String> = vec![rank_between(None, None)];
        let mut seed = 12345u64;
        for _ in 0..400 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let at = (seed >> 33) as usize % (keys.len() + 1);
            let lo = at.checked_sub(1).map(|i| keys[i].as_str());
            let hi = keys.get(at).map(String::as_str);
            let key = rank_between(lo, hi);
            assert!(lo.is_none_or(|l| l < key.as_str()) && hi.is_none_or(|h| key.as_str() < h), "{lo:?} {key} {hi:?}");
            assert!(!key.ends_with('0'));
            keys.insert(at, key);
        }
        let spread = spread(300);
        assert!(spread.windows(2).all(|w| w[0] < w[1]) && spread.iter().all(|k| k.len() == 4 && !k.ends_with('0')));
    }

    #[test]
    fn dates_are_real_days_and_arithmetic_crosses_months_and_years() {
        assert!(date_parts("2026-12-22").is_some() && date_parts("2028-02-29").is_some());
        for bad in ["2026-02-29", "2026-13-01", "2026-1-01", "2026/12/22", "1999-12-31", "2026-12-32", ""] {
            assert!(date_parts(bad).is_none(), "{bad}");
        }
        assert_eq!(add_days("2026-12-31", 1).as_deref(), Some("2027-01-01"));
        assert_eq!(add_days("2027-03-01", -1).as_deref(), Some("2027-02-28"));
        assert_eq!(add_days("2028-02-28", 2).as_deref(), Some("2028-03-01"));
        assert_eq!(day_number("2026-12-28").unwrap() - day_number("2026-12-15").unwrap(), 13);
        assert!(today_utc().starts_with("20"));
    }

    #[test]
    fn ticket_references_and_zones() {
        assert_eq!(parse_ticket_ref("T-12"), Some(12));
        assert_eq!(parse_ticket_ref("t-3"), Some(3));
        assert_eq!(parse_ticket_ref("7"), Some(7));
        for bad in ["T-0", "T-", "T-x", "", "T-12345678901", "../1"] {
            assert_eq!(parse_ticket_ref(bad), None, "{bad}");
        }
        assert_eq!(tz_offset_minutes("AoE"), Some(-720));
        assert_eq!(tz_offset_minutes("UTC+9"), Some(540));
        assert_eq!(tz_offset_minutes("UTC-5"), Some(-300));
        assert_eq!(tz_offset_minutes("Mars/Base"), None);
        // 2027-01-03 23:59 AoE is 2027-01-04 11:59 UTC.
        assert_eq!(deadline_utc("2027-01-03T23:59", "AoE").as_deref(), Some("20270104T115900Z"));
    }

    #[test]
    fn the_calendar_export_is_stable_escaped_and_folded() {
        let ticket = Ticket {
            id: "T-5".into(), seq: 5, title: "기울임, 추정; 재현".into(), body: String::new(), kind: "experiment".into(), status: "doing".into(), due: Some("2026-12-31".into()),
            sprint_id: None, claim_id: None, checklist: vec![], evidence_ids: vec![], chat_ids: vec![], created_at: 0, updated_at: 0, done_at: None, version: 1,
        };
        let done = Ticket { id: "T-6".into(), status: "done".into(), ..ticket.clone() };
        let deadline = Deadline { id: "d1".into(), name: "워크숍 제출".into(), at: "2027-01-03T23:59".into(), tz: "AoE".into() };
        let a = build_ics("p".repeat(32).as_str(), "촉각 연구", &[ticket.clone(), done], &[deadline.clone()], &[], "20261218T000000Z");
        let b = build_ics("p".repeat(32).as_str(), "촉각 연구", &[ticket], &[deadline], &[], "20261218T000000Z");
        assert_eq!(a, b, "same input, same file (UIDs are fixed)");
        assert!(a.contains("DTSTART;VALUE=DATE:20261231") && a.contains("DTEND;VALUE=DATE:20270101"));
        assert!(a.contains("DTSTART:20270104T115900Z"));
        assert!(!a.contains("T-6"), "finished tickets are not exported");
        assert!(a.replace("\r\n ", "").contains("기울임\\, 추정\\; 재현"));
        assert!(a.split("\r\n").all(|l| l.len() <= 75), "{a}");
        assert!(a.starts_with("BEGIN:VCALENDAR\r\n") && a.ends_with("END:VCALENDAR\r\n"));
    }

    // ---- the whole HTTP flow on a real database ----
    async fn call(app: &Router, method: &str, uri: &str, headers: &[(&str, &str)], body: Option<Value>) -> (StatusCode, Value) {
        use tower::ServiceExt as _;
        let mut request = axum::http::Request::builder().method(method).uri(uri);
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        let body = match body {
            Some(value) => {
                request = request.header("content-type", "application/json");
                axum::body::Body::from(value.to_string())
            }
            None => axum::body::Body::empty(),
        };
        let response = app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned())))
    }

    #[tokio::test]
    async fn tickets_sprints_deadlines_and_chat_links_work_end_to_end() {
        let library_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let library = crate::library::LibraryStore::open(library_dir.path()).unwrap();
        let app = crate::projects::router(library.clone(), dir.path().to_path_buf());
        let (_, project) = call(&app, "POST", "/api/projects", &[], Some(json!({"name": "촉각 연구"}))).await;
        let p = project["id"].as_str().unwrap().to_owned();
        let (_, evidence) = call(&app, "POST", &format!("/api/projects/{p}/evidence"), &[], Some(json!({"paper": {"arxivId": "2610.21090", "title": "RoboCloth"}, "page": 3, "quote": "a quote", "origin": "reader"}))).await;
        let eid = evidence["evidence"]["id"].as_str().or(evidence["id"].as_str()).unwrap().to_owned();

        // create, order and move
        let mut ids = Vec::new();
        for title in ["첫째", "둘째", "셋째"] {
            let (status, t) = call(&app, "POST", &format!("/api/projects/{p}/tickets"), &[], Some(json!({"title": title}))).await;
            assert_eq!(status, StatusCode::CREATED, "{t}");
            ids.push(t["id"].as_str().unwrap().to_owned());
        }
        assert_eq!(ids, ["T-1", "T-2", "T-3"]);
        let (_, moved) = call(&app, "POST", &format!("/api/projects/{p}/tickets/T-3/move"), &[], Some(json!({"status": "todo", "beforeId": "T-1"}))).await;
        assert_eq!(moved["status"], "todo");
        let (_, listed) = call(&app, "GET", &format!("/api/projects/{p}/tickets"), &[], None).await;
        let order: Vec<&str> = listed["tickets"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
        assert_eq!(order, ["T-3", "T-1", "T-2"], "dropping before T-1 puts T-3 first");
        let (_, done) = call(&app, "POST", &format!("/api/projects/{p}/tickets/T-1/move"), &[], Some(json!({"status": "done"}))).await;
        assert!(done["doneAt"].is_number());
        assert_eq!(call(&app, "POST", &format!("/api/projects/{p}/tickets/T-1/move"), &[], Some(json!({"status": "bogus"}))).await.0, StatusCode::UNPROCESSABLE_ENTITY);

        // versions: the second writer with the old version is refused
        let (_, fresh) = call(&app, "GET", &format!("/api/projects/{p}/tickets/T-2"), &[], None).await;
        let v = fresh["version"].as_i64().unwrap().to_string();
        let (ok, patched) = call(&app, "PATCH", &format!("/api/projects/{p}/tickets/T-2"), &[("if-match", &v)], Some(json!({"title": "둘째 수정", "due": "2026-12-22", "checklist": [{"text": "a"}, {"text": "b", "done": true}]}))).await;
        assert_eq!(ok, StatusCode::OK, "{patched}");
        assert_eq!(patched["checklist"].as_array().unwrap().len(), 2);
        let (stale, body) = call(&app, "PATCH", &format!("/api/projects/{p}/tickets/T-2"), &[("if-match", &v)], Some(json!({"title": "늦은 쓰기"}))).await;
        assert_eq!(stale, StatusCode::CONFLICT);
        assert_eq!(body["code"], "VERSION_CONFLICT");
        assert_eq!(body["current"]["title"], "둘째 수정");
        assert_eq!(call(&app, "PATCH", &format!("/api/projects/{p}/tickets/T-2"), &[], Some(json!({"due": "2026-02-30"}))).await.0, StatusCode::UNPROCESSABLE_ENTITY);

        // evidence links survive project writes and disappear with the evidence
        let (_, linked) = call(&app, "POST", &format!("/api/projects/{p}/tickets/T-2/links"), &[], Some(json!({"evidenceId": eid}))).await;
        assert_eq!(linked["evidenceIds"], json!([eid]));
        call(&app, "POST", &format!("/api/projects/{p}/claims"), &[], Some(json!({"title": "주장"}))).await;
        let (_, still) = call(&app, "GET", &format!("/api/projects/{p}/tickets/T-2"), &[], None).await;
        assert_eq!(still["evidenceIds"], json!([eid]), "a project write does not drop ticket links");
        call(&app, "DELETE", &format!("/api/projects/{p}/evidence/{eid}"), &[], None).await;
        let (_, after) = call(&app, "GET", &format!("/api/projects/{p}/tickets/T-2"), &[], None).await;
        assert_eq!(after["evidenceIds"], json!([]));

        // sprints: overlap refused, close carries open tickets
        let (s1, one) = call(&app, "POST", &format!("/api/projects/{p}/sprints"), &[], Some(json!({"name": "스프린트 1", "start": "2026-12-01", "end": "2026-12-14"}))).await;
        assert_eq!(s1, StatusCode::CREATED, "{one}");
        let (overlap, hit) = call(&app, "POST", &format!("/api/projects/{p}/sprints"), &[], Some(json!({"name": "겹침", "start": "2026-12-14", "end": "2026-12-20"}))).await;
        assert_eq!((overlap, hit["code"].as_str()), (StatusCode::CONFLICT, Some("SPRINT_OVERLAP")));
        let (_, two) = call(&app, "POST", &format!("/api/projects/{p}/sprints"), &[], Some(json!({"name": "스프린트 2", "start": "2026-12-15", "end": "2026-12-28"}))).await;
        let (s1id, s2id) = (one["id"].as_str().unwrap(), two["id"].as_str().unwrap());
        for t in ["T-2", "T-3"] {
            call(&app, "PATCH", &format!("/api/projects/{p}/tickets/{t}"), &[], Some(json!({"sprintId": s1id}))).await;
        }
        let (closed, summary) = call(&app, "POST", &format!("/api/projects/{p}/sprints/{s1id}/close"), &[], Some(json!({"carry": "next"}))).await;
        assert_eq!(closed, StatusCode::OK, "{summary}");
        assert_eq!(summary["carried"], 2);
        let (_, moved_over) = call(&app, "GET", &format!("/api/projects/{p}/tickets?sprint={s2id}"), &[], None).await;
        assert_eq!(moved_over["tickets"].as_array().unwrap().len(), 2);

        // deadlines, calendar and export
        let (_, dl) = call(&app, "POST", &format!("/api/projects/{p}/deadlines"), &[], Some(json!({"name": "워크숍 제출", "at": "2026-12-24T23:59", "tz": "AoE"}))).await;
        assert_eq!(dl["tz"], "AoE");
        assert_eq!(call(&app, "POST", &format!("/api/projects/{p}/deadlines"), &[], Some(json!({"name": "x", "at": "2026-12-24T23:59", "tz": "Mars/Base"}))).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        let (_, cal) = call(&app, "GET", &format!("/api/projects/{p}/calendar?from=2026-12-15&to=2026-12-28"), &[], None).await;
        assert_eq!(cal["tickets"].as_array().unwrap().len(), 1, "T-2 is due 12/22");
        assert_eq!(cal["deadlines"].as_array().unwrap().len(), 1);
        assert_eq!(call(&app, "GET", &format!("/api/projects/{p}/calendar?from=2026-01-01&to=2026-12-31"), &[], None).await.0, StatusCode::UNPROCESSABLE_ENTITY);
        let (_, ics) = call(&app, "GET", &format!("/api/projects/{p}/calendar.ics"), &[], None).await;
        assert!(ics.as_str().unwrap().contains("SUMMARY:T-2 둘째 수정") && ics.as_str().unwrap().contains("DTSTART:20261225T115900Z"));
        let (_, over) = call(&app, "GET", &format!("/api/projects/{p}/overview?today=2026-12-18"), &[], None).await;
        assert_eq!(over["currentSprint"]["sprint"]["name"], "스프린트 2");
        assert_eq!(over["counts"]["done"], 1);
        assert_eq!(over["upcoming"][0]["id"], "T-2");

        // chat links: bind, read back, and the ticket lists the chat
        let chat = "AbCdEfGh12345678";
        assert_eq!(call(&app, "PUT", &format!("/api/chats/{chat}/project"), &[], Some(json!({"projectId": p, "ticketId": "T-2"}))).await.0, StatusCode::OK);
        let (_, link) = call(&app, "GET", &format!("/api/chats/{chat}/project"), &[], None).await;
        assert_eq!(link["ticketId"], "T-2");
        let (_, with_chat) = call(&app, "GET", &format!("/api/projects/{p}/tickets/T-2"), &[], None).await;
        assert_eq!(with_chat["chatIds"], json!([chat]));
        let (_, draft) = call(&app, "POST", &format!("/api/projects/{p}/tickets/T-2/chat-draft"), &[], Some(json!({"include": ["project", "ticket"]}))).await;
        assert!(draft["files"][0]["text"].as_str().unwrap().contains("둘째 수정") && draft["chips"].as_array().unwrap().len() == 2);

        // deleting a ticket keeps the chat but unlinks it; a restart keeps everything
        assert_eq!(call(&app, "DELETE", &format!("/api/projects/{p}/tickets/T-2"), &[], None).await.0, StatusCode::NO_CONTENT);
        let (_, unlinked) = call(&app, "GET", &format!("/api/chats/{chat}/project"), &[], None).await;
        assert_eq!((unlinked["projectId"].as_str(), unlinked["ticketId"].is_null()), (Some(p.as_str()), true));
        let restarted = crate::projects::router(library, dir.path().to_path_buf());
        let (_, after_restart) = call(&restarted, "GET", &format!("/api/projects/{p}/tickets"), &[], None).await;
        assert_eq!(after_restart["tickets"].as_array().unwrap().len(), 2);
        let (_, next) = call(&restarted, "POST", &format!("/api/projects/{p}/tickets"), &[], Some(json!({"title": "새 티켓"}))).await;
        assert_eq!(next["id"], "T-4", "a deleted number is never reused");
        // a ticket made from a chat lists that chat, even when the chat later makes another ticket
        let from_chat = "MadeFromChat0001";
        let (_, a) = call(&restarted, "POST", &format!("/api/projects/{p}/tickets"), &[], Some(json!({"title": "채팅에서 만든 첫째", "chatId": from_chat}))).await;
        let (_, b) = call(&restarted, "POST", &format!("/api/projects/{p}/tickets"), &[], Some(json!({"title": "채팅에서 만든 둘째", "chatId": from_chat}))).await;
        assert_eq!((a["chatIds"].clone(), b["chatIds"].clone()), (json!([from_chat]), json!([from_chat])));
        assert_eq!(call(&restarted, "POST", &format!("/api/projects/{p}/tickets"), &[], Some(json!({"title": "x", "chatId": "bad id"}))).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    }
}
