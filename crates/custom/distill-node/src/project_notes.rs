//! Project notes: ideas, open questions and recorded decisions of a research project (SQLite,
//! local to this device). A ticket is something to finish; a note is something to remember and
//! connect. An idea can be promoted to a ticket once it becomes work; the note then keeps pointing at
//! it as the record of the result. The short list of facts a chat must always know lives in
//! `project_memory`, not here.
//!
//! Kinds and statuses: idea (seed → review → adopted / parked / dropped), question (open → answered,
//! with a one-line answer) and decision (active / superseded). A decision is a record: its words do
//! not change (only a typo fix within 24 hours); a change is a new decision that supersedes it.
//! Merge `router` inside the owner/Origin guard.
use crate::library_pdf::error;
use crate::project_tickets::{E, R, clean, create_from_note, date_parts, exec, exec_empty, log, new_id, now_ms, parse_ticket_ref, project_exists, today_from_unix, valid_project_id};
use crate::projects_db::Db;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::Response,
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

pub const KINDS: [&str; 3] = ["idea", "question", "decision"];
const MAX_NOTES: i64 = 1000;
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 20_000;
const MAX_ANSWER: usize = 500;
const MAX_LINKS: usize = 40;
const TYPO_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

/// Allowed statuses per kind; the first is the default.
pub(crate) fn statuses(kind: &str) -> &'static [&'static str] {
    match kind {
        "idea" => &["seed", "review", "adopted", "parked", "dropped"],
        "question" => &["open", "answered"],
        "decision" => &["active", "superseded"],
        _ => &[],
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub kind: String,
    #[serde(rename = "ref")]
    pub reference: String,
}

/// Where a note came from: a chat, a quote, a ticket, another note (a replaced decision) or a quick capture.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub kind: String,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub seq: i64,
    pub kind: String,
    pub no: Option<i64>,
    pub title: String,
    pub body: String,
    pub status: String,
    pub answer: Option<String>,
    pub date: Option<String>,
    pub ticket_id: Option<String>,
    pub superseded_by: Option<String>,
    pub origin: Option<Origin>,
    pub links: Vec<Link>,
    pub created_at: i64,
    pub updated_at: i64,
    pub version: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkIn {
    kind: String,
    #[serde(rename = "ref")]
    reference: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateNote {
    kind: String,
    title: String,
    body: Option<String>,
    status: Option<String>,
    date: Option<String>,
    links: Option<Vec<LinkIn>>,
    origin: Option<Origin>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PatchNote {
    title: Option<String>,
    body: Option<String>,
    status: Option<String>,
    answer: Option<String>,
    links: Option<Vec<LinkIn>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SupersedeIn {
    title: String,
    body: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PromoteIn {
    kind: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DraftIn {
    #[serde(default)]
    include: Vec<String>,
}

#[derive(Deserialize, Default)]
struct ListQuery {
    kind: Option<String>,
    q: Option<String>,
}

/// `N-12` → 12 (also a bare number).
pub(crate) fn parse_note_ref(value: &str) -> Option<i64> {
    let digits = value.strip_prefix("N-").or_else(|| value.strip_prefix("n-")).unwrap_or(value);
    (!digits.is_empty() && digits.len() <= 9 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok()).flatten().filter(|n| *n > 0)
}

fn origin_ok(conn: &Connection, project: &str, origin: &Origin) -> R<Origin> {
    let how = origin.how.as_deref().map(|h| clean(h, 60).ok_or(E::Bad("invalid_origin"))).transpose()?;
    let reference = origin.reference.as_deref().map(str::trim).filter(|r| !r.is_empty());
    let exists = |sql: &str, arg: &dyn rusqlite::ToSql| -> R<bool> { Ok(conn.query_row(sql, params![project, arg], |_| Ok(())).optional()?.is_some()) };
    let reference = match (origin.kind.as_str(), reference) {
        ("quick", None) => None,
        ("chat", Some(r)) if (8..=64).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => Some(r.to_owned()),
        ("evidence", Some(r)) if exists("SELECT 1 FROM evidence WHERE project_id = ?1 AND id = ?2", &r)? => Some(r.to_owned()),
        ("ticket", Some(r)) => {
            let seq = parse_ticket_ref(r).ok_or(E::Bad("invalid_origin"))?;
            if !exists("SELECT 1 FROM ticket WHERE project_id = ?1 AND seq = ?2", &seq)? {
                return Err(E::Bad("invalid_origin"));
            }
            Some(format!("T-{seq}"))
        }
        ("note", Some(r)) => {
            let seq = parse_note_ref(r).ok_or(E::Bad("invalid_origin"))?;
            if !exists("SELECT 1 FROM note WHERE project_id = ?1 AND seq = ?2", &seq)? {
                return Err(E::Bad("invalid_origin"));
            }
            Some(format!("N-{seq}"))
        }
        _ => return Err(E::Bad("invalid_origin")),
    };
    Ok(Origin { kind: origin.kind.clone(), reference, how })
}

fn link_ok(conn: &Connection, project: &str, link: &LinkIn) -> R<Link> {
    let reference = link.reference.trim();
    let exists = |sql: &str, arg: &dyn rusqlite::ToSql| -> R<bool> { Ok(conn.query_row(sql, params![project, arg], |_| Ok(())).optional()?.is_some()) };
    let normalized = match link.kind.as_str() {
        "claim" if exists("SELECT 1 FROM claim WHERE project_id = ?1 AND id = ?2", &reference)? => reference.to_owned(),
        "evidence" if exists("SELECT 1 FROM evidence WHERE project_id = ?1 AND id = ?2", &reference)? => reference.to_owned(),
        "ticket" => {
            let seq = parse_ticket_ref(reference).ok_or(E::Bad("invalid_link"))?;
            if !exists("SELECT 1 FROM ticket WHERE project_id = ?1 AND seq = ?2", &seq)? {
                return Err(E::Bad("invalid_link"));
            }
            format!("T-{seq}")
        }
        "note" => {
            let seq = parse_note_ref(reference).ok_or(E::Bad("invalid_link"))?;
            if !exists("SELECT 1 FROM note WHERE project_id = ?1 AND seq = ?2", &seq)? {
                return Err(E::Bad("invalid_link"));
            }
            format!("N-{seq}")
        }
        "chat" if (8..=64).contains(&reference.len()) && reference.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => reference.to_owned(),
        _ => return Err(E::Bad("invalid_link")),
    };
    Ok(Link { kind: link.kind.clone(), reference: normalized })
}

fn write_links(tx: &Connection, project: &str, note_id: &str, links: &[LinkIn]) -> R<()> {
    if links.len() > MAX_LINKS {
        return Err(E::Bad("too_many_links"));
    }
    tx.execute("DELETE FROM note_link WHERE note_id = ?1", [note_id])?;
    for link in links {
        let ok = link_ok(tx, project, link)?;
        tx.execute("INSERT OR IGNORE INTO note_link(note_id,kind,ref) VALUES (?1,?2,?3)", params![note_id, ok.kind, ok.reference])?;
    }
    Ok(())
}

pub(crate) fn notes(conn: &Connection, project: &str, only: Option<i64>) -> R<Vec<Note>> {
    let mut links: std::collections::HashMap<String, Vec<Link>> = std::collections::HashMap::new();
    let mut stmt = conn.prepare("SELECT note_id,kind,ref FROM note_link WHERE note_id IN (SELECT id FROM note WHERE project_id = ?1) ORDER BY rowid")?;
    for row in stmt.query_map([project], |r| Ok((r.get::<_, String>(0)?, Link { kind: r.get(1)?, reference: r.get(2)? })))? {
        let (id, link) = row?;
        links.entry(id).or_default().push(link);
    }
    let mut stmt = conn.prepare(
        "SELECT id,seq,kind,dec_no,title,body,status,answer,date,ticket_seq,superseded_by,origin,created_at,updated_at,version FROM note
         WHERE project_id = ?1 AND kind IN ('idea','question','decision') AND (?2 IS NULL OR seq = ?2) ORDER BY updated_at DESC, seq DESC",
    )?;
    let rows = stmt.query_map(params![project, only], |r| {
        let origin: Option<String> = r.get(11)?;
        Ok((
            r.get::<_, String>(0)?,
            Note {
                id: format!("N-{}", r.get::<_, i64>(1)?),
                seq: r.get(1)?,
                kind: r.get(2)?,
                no: r.get(3)?,
                title: r.get(4)?,
                body: r.get(5)?,
                status: r.get(6)?,
                answer: r.get(7)?,
                date: r.get(8)?,
                ticket_id: r.get::<_, Option<i64>>(9)?.map(|s| format!("T-{s}")),
                superseded_by: r.get::<_, Option<i64>>(10)?.map(|s| format!("N-{s}")),
                origin: origin.and_then(|o| serde_json::from_str(&o).ok()),
                links: Vec::new(),
                created_at: r.get(12)?,
                updated_at: r.get(13)?,
                version: r.get(14)?,
            },
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, mut note) = row?;
        note.links = links.remove(&id).unwrap_or_default();
        out.push(note);
    }
    Ok(out)
}

fn one(conn: &Connection, project: &str, seq: i64) -> R<Note> {
    notes(conn, project, Some(seq))?.pop().ok_or(E::NotFound("note_not_found"))
}

fn row_id(conn: &Connection, project: &str, seq: i64) -> R<String> {
    conn.query_row("SELECT id FROM note WHERE project_id = ?1 AND seq = ?2", params![project, seq], |r| r.get(0)).optional()?.ok_or(E::NotFound("note_not_found"))
}

/// Creates a note inside the caller's transaction.
fn create_in(tx: &Connection, project: &str, input: CreateNote) -> R<Note> {
    if !KINDS.contains(&input.kind.as_str()) {
        return Err(E::Bad("invalid_kind"));
    }
    let title = clean(&input.title, MAX_TITLE).ok_or(E::Bad("invalid_title"))?;
    let body = input.body.unwrap_or_default();
    if body.chars().count() > MAX_BODY {
        return Err(E::Bad("invalid_body"));
    }
    let allowed = statuses(&input.kind);
    let status = input.status.unwrap_or_else(|| allowed[0].to_owned());
    if !allowed.contains(&status.as_str()) || (input.kind == "decision" && status != "active") {
        return Err(E::Bad("invalid_status"));
    }
    let today = today_from_unix(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    let date = match (input.kind.as_str(), input.date) {
        (_, Some(date)) if date_parts(&date).is_some() => Some(date),
        (_, Some(_)) => return Err(E::Bad("invalid_date")),
        ("decision", None) => Some(today),
        _ => None,
    };
    project_exists(tx, project)?;
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM note WHERE project_id = ?1", [project], |r| r.get(0))?;
    if count >= MAX_NOTES {
        return Err(E::Bad("note_limit"));
    }
    let origin = match &input.origin {
        Some(origin) => Some(origin_ok(tx, project, origin)?),
        None => None,
    };
    let seq: i64 = tx.query_row("SELECT next_note FROM project WHERE id = ?1", [project], |r| r.get(0))?;
    tx.execute("UPDATE project SET next_note = ?2 WHERE id = ?1", params![project, seq + 1])?;
    let dec_no = if input.kind == "decision" {
        let no: i64 = tx.query_row("SELECT next_decision FROM project WHERE id = ?1", [project], |r| r.get(0))?;
        tx.execute("UPDATE project SET next_decision = ?2 WHERE id = ?1", params![project, no + 1])?;
        Some(no)
    } else {
        None
    };
    let id = new_id();
    let now = now_ms();
    tx.execute(
        "INSERT INTO note(id,project_id,seq,kind,dec_no,title,body,status,pinned,date,origin,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,0,?9,?10,?11,?11)",
        params![id, project, seq, input.kind, dec_no, title, body, status, date, origin.as_ref().and_then(|o| serde_json::to_string(o).ok()), now],
    )?;
    write_links(tx, project, &id, &input.links.unwrap_or_default())?;
    log(tx, project, None, "note", &format!("N-{seq} {title}"))?;
    one(tx, project, seq)
}

fn create(conn: &mut Connection, project: &str, input: CreateNote) -> R<Note> {
    let tx = conn.transaction()?;
    let note = create_in(&tx, project, input)?;
    tx.commit()?;
    Ok(note)
}

fn patch(conn: &mut Connection, project: &str, seq: i64, input: PatchNote, if_match: Option<i64>) -> R<Note> {
    let tx = conn.transaction()?;
    let current = one(&tx, project, seq)?;
    if if_match.is_some_and(|v| v != current.version) {
        return Err(E::Conflict("VERSION_CONFLICT", serde_json::to_value(&current).unwrap_or_default()));
    }
    // A decision is a record: its words are fixed except for a typo fix within 24 hours, and it only
    // becomes superseded through a new decision.
    if current.kind == "decision" {
        if input.status.is_some() || input.answer.is_some() {
            return Err(E::Bad("decision_immutable"));
        }
        if (input.title.is_some() || input.body.is_some()) && now_ms() - current.created_at > TYPO_WINDOW_MS {
            return Err(E::Bad("decision_immutable"));
        }
    }
    let id = row_id(&tx, project, seq)?;
    if let Some(title) = &input.title {
        let title = clean(title, MAX_TITLE).ok_or(E::Bad("invalid_title"))?;
        tx.execute("UPDATE note SET title = ?2 WHERE id = ?1", params![id, title])?;
    }
    if let Some(body) = &input.body {
        if body.chars().count() > MAX_BODY {
            return Err(E::Bad("invalid_body"));
        }
        tx.execute("UPDATE note SET body = ?2 WHERE id = ?1", params![id, body])?;
    }
    if let Some(status) = &input.status {
        if !statuses(&current.kind).contains(&status.as_str()) {
            return Err(E::Bad("invalid_status"));
        }
        tx.execute("UPDATE note SET status = ?2 WHERE id = ?1", params![id, status])?;
    }
    if let Some(answer) = &input.answer {
        if current.kind != "question" || answer.chars().count() > MAX_ANSWER {
            return Err(E::Bad("invalid_answer"));
        }
        tx.execute("UPDATE note SET answer = ?2 WHERE id = ?1", params![id, answer.trim()])?;
    }
    if let Some(links) = &input.links {
        let mut all: Vec<LinkIn> = links.iter().map(|l| LinkIn { kind: l.kind.clone(), reference: l.reference.clone() }).collect();
        // The links that record a promotion or a replacement belong to the note's history.
        for keep in current.links.iter().filter(|l| (l.kind == "ticket" && current.ticket_id.as_deref() == Some(l.reference.as_str())) || (l.kind == "note" && current.kind == "decision" && is_replacement(&tx, project, &current, &l.reference))) {
            if !all.iter().any(|l| l.kind == keep.kind && l.reference == keep.reference) {
                all.push(LinkIn { kind: keep.kind.clone(), reference: keep.reference.clone() });
            }
        }
        write_links(&tx, project, &id, &all)?;
    }
    tx.execute("UPDATE note SET version = version + 1, updated_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
    let note = one(&tx, project, seq)?;
    tx.commit()?;
    Ok(note)
}

/// Whether `reference` (an `N-x`) is the decision this one replaced.
fn is_replacement(conn: &Connection, project: &str, note: &Note, reference: &str) -> bool {
    parse_note_ref(reference)
        .and_then(|seq| conn.query_row("SELECT superseded_by FROM note WHERE project_id = ?1 AND seq = ?2", params![project, seq], |r| r.get::<_, Option<i64>>(0)).ok().flatten())
        .is_some_and(|by| by == note.seq)
}

fn remove(conn: &mut Connection, project: &str, seq: i64) -> R<()> {
    let tx = conn.transaction()?;
    let id = row_id(&tx, project, seq)?;
    tx.execute("DELETE FROM note WHERE id = ?1", [id])?;
    tx.execute("DELETE FROM note_link WHERE kind = 'note' AND ref = ?1 AND note_id IN (SELECT id FROM note WHERE project_id = ?2)", params![format!("N-{seq}"), project])?;
    tx.execute("UPDATE note SET superseded_by = NULL, status = CASE WHEN kind = 'decision' THEN 'active' ELSE status END WHERE project_id = ?1 AND superseded_by = ?2", params![project, seq])?;
    tx.execute("UPDATE chat_link SET note_seq = NULL WHERE project_id = ?1 AND note_seq = ?2", params![project, seq])?;
    tx.commit()?;
    Ok(())
}

/// A decision replaced by a new one: the old record stays, marked superseded, and the new decision
/// carries the same links plus a link back to what it replaced.
fn supersede(conn: &mut Connection, project: &str, seq: i64, input: SupersedeIn) -> R<Value> {
    let tx = conn.transaction()?;
    let old = one(&tx, project, seq)?;
    if old.kind != "decision" || old.status != "active" {
        return Err(E::Bad("not_supersedable"));
    }
    let links: Vec<LinkIn> = old.links.iter().filter(|l| l.kind != "note").map(|l| LinkIn { kind: l.kind.clone(), reference: l.reference.clone() }).chain(std::iter::once(LinkIn { kind: "note".into(), reference: old.id.clone() })).collect();
    let new = create_in(&tx, project, CreateNote { kind: "decision".into(), title: input.title, body: Some(input.body.unwrap_or_default()), status: None, date: None, links: Some(links), origin: Some(Origin { kind: "note".into(), reference: Some(old.id.clone()), how: Some("대체".into()) }) })?;
    let old_id = row_id(&tx, project, seq)?;
    tx.execute("UPDATE note SET status = 'superseded', superseded_by = ?2, version = version + 1, updated_at = ?3 WHERE id = ?1", params![old_id, new.seq, now_ms()])?;
    let old = one(&tx, project, seq)?;
    tx.commit()?;
    Ok(json!({"note": new, "superseded": old}))
}

/// An idea that became work: a ticket carrying the idea's text and evidence, and a lasting link back.
fn promote(conn: &mut Connection, project: &str, seq: i64, input: PromoteIn) -> R<Value> {
    let note = one(conn, project, seq)?;
    if note.ticket_id.is_some() {
        return Err(E::Bad("already_promoted"));
    }
    let evidence: Vec<String> = note.links.iter().filter(|l| l.kind == "evidence").map(|l| l.reference.clone()).collect();
    let body = format!("{}\n\n— 노트 {}에서 만들었어요.", note.body.trim(), note.id);
    let ticket = create_from_note(conn, project, note.title.clone(), body, input.kind, evidence)?;
    let tx = conn.transaction()?;
    let id = row_id(&tx, project, seq)?;
    tx.execute("UPDATE note SET ticket_seq = ?2, version = version + 1, updated_at = ?3, status = CASE WHEN kind = 'idea' THEN 'adopted' ELSE status END WHERE id = ?1", params![id, ticket.seq, now_ms()])?;
    tx.execute("INSERT OR IGNORE INTO note_link(note_id,kind,ref) VALUES (?1,'ticket',?2)", params![id, ticket.id])?;
    log(&tx, project, Some(ticket.seq), "note", &format!("{} → {}", note.id, ticket.id))?;
    let updated = one(&tx, project, seq)?;
    tx.commit()?;
    Ok(json!({"note": updated, "ticket": ticket}))
}

fn how_out(note: &Note, link: &Link) -> &'static str {
    match link.kind.as_str() {
        "ticket" if note.ticket_id.as_deref() == Some(link.reference.as_str()) => "여기서 만든 티켓",
        "note" if note.origin.as_ref().is_some_and(|o| o.kind == "note" && o.reference.as_deref() == Some(link.reference.as_str())) => "대체함",
        _ => "연결",
    }
}

/// What this note points at and what points at it, from the stores that already hold the links.
fn links_of(conn: &Connection, project: &str, seq: i64) -> R<Value> {
    let note = one(conn, project, seq)?;
    let out: Vec<Value> = note.links.iter().map(|l| json!({"kind": l.kind, "ref": l.reference, "how": how_out(&note, l)})).collect();
    let mut incoming: Vec<Value> = Vec::new();
    for other in notes(conn, project, None)?.into_iter().filter(|n| n.seq != seq && n.links.iter().any(|l| l.kind == "note" && l.reference == note.id)) {
        let how = if other.origin.as_ref().is_some_and(|o| o.kind == "note" && o.reference.as_deref() == Some(note.id.as_str())) { "가 대체" } else { "에서 언급" };
        incoming.push(json!({"kind": "note", "ref": other.id, "how": how}));
    }
    let mut stmt = conn.prepare("SELECT chat_id FROM chat_link WHERE project_id = ?1 AND note_seq = ?2 ORDER BY created_at")?;
    for chat in stmt.query_map(params![project, seq], |r| r.get::<_, String>(0))? {
        incoming.push(json!({"kind": "chat", "ref": chat?, "how": "이 노트에서 시작"}));
    }
    Ok(json!({"out": out, "in": incoming}))
}

/// Walks up from a note: where it came from, then where that came from (at most 8 steps).
fn trace_of(conn: &Connection, project: &str, seq: i64) -> R<Value> {
    let note = one(conn, project, seq)?;
    let mut path: Vec<Value> = Vec::new();
    let mut current = note.origin.clone();
    let mut seen = std::collections::HashSet::new();
    while let Some(origin) = current.take() {
        if path.len() >= 8 || origin.kind == "quick" {
            break;
        }
        let Some(reference) = origin.reference.clone() else { break };
        if !seen.insert(format!("{}:{reference}", origin.kind)) {
            break;
        }
        let how = origin.how.clone().unwrap_or_else(|| match origin.kind.as_str() {
            "chat" => "여기서 남김".into(),
            "evidence" => "이 구절에서 인용".into(),
            "ticket" => "이 티켓에서".into(),
            _ => "에서".into(),
        });
        path.push(json!({"kind": origin.kind, "ref": reference, "how": how}));
        current = match origin.kind.as_str() {
            "chat" => crate::project_tickets::chat_link(conn, &reference).and_then(|(p, t)| (p == project).then_some(t).flatten()).map(|t| Origin { kind: "ticket".into(), reference: Some(format!("T-{t}")), how: Some("이 티켓에서 채팅 시작".into()) }),
            "ticket" => parse_ticket_ref(&reference).and_then(|t| {
                conn.query_row("SELECT evidence_id FROM ticket_evidence WHERE project_id = ?1 AND ticket_seq = ?2 ORDER BY rowid LIMIT 1", params![project, t], |r| r.get::<_, String>(0)).optional().ok().flatten()
            }).map(|e| Origin { kind: "evidence".into(), reference: Some(e), how: Some("이 구절에서 티켓 만듦".into()) }),
            "note" => parse_note_ref(&reference).and_then(|n| one(conn, project, n).ok()).and_then(|n| n.origin),
            _ => None,
        };
    }
    Ok(json!({"path": path, "origin": note.origin}))
}

/// Context for a chat that starts from this note: memory, the note, what it links to (one step) and
/// the active decisions it links to. Nothing is sent until the first message.
fn chat_draft(conn: &Connection, project: &str, seq: i64, input: DraftIn) -> R<Value> {
    let note = one(conn, project, seq)?;
    let wants = |key: &str| input.include.is_empty() || input.include.iter().any(|i| i == key);
    let (name, question): (String, String) = conn.query_row("SELECT name,question FROM project WHERE id = ?1", [project], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|_| E::NotFound("project_not_found"))?;
    let mut text = String::new();
    let mut chips = Vec::new();
    if wants("project") {
        text.push_str(&format!("[프로젝트] {name}\n연구 질문: {question}\n\n"));
        chips.push(json!({"kind": "project", "key": "project", "label": name}));
    }
    let lines = crate::project_memory::lines(conn, project)?;
    if wants("memory") && !lines.is_empty() {
        text.push_str("[메모리]\n");
        for l in &lines {
            text.push_str(&format!("- {}: {}\n", l.label, l.text));
        }
        text.push('\n');
        chips.push(json!({"kind": "memory", "key": "memory", "label": format!("메모리 {}줄", lines.len())}));
    }
    if wants("note") {
        text.push_str(&format!("[노트 {}] {}{}\n{}\n", note.id, note.title, note.no.map(|n| format!(" (결정 #{n})")).unwrap_or_default(), note.body.trim()));
        if let Some(answer) = &note.answer {
            text.push_str(&format!("답: {answer}\n"));
        }
        text.push('\n');
        chips.push(json!({"kind": "note", "key": "note", "label": format!("{} {}", note.id, note.title)}));
    }
    for link in &note.links {
        let key = format!("{}:{}", link.kind, link.reference);
        if !wants(&key) {
            continue;
        }
        match link.kind.as_str() {
            "evidence" => {
                let row: Option<(String, Option<i64>, Option<String>)> = conn.query_row("SELECT title,page,quote FROM evidence WHERE id = ?1 AND project_id = ?2", params![link.reference, project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
                if let Some((title, page, quote)) = row {
                    let page = page.map(|p| format!(" p.{p}")).unwrap_or_default();
                    text.push_str(&format!("❝ {title}{page}: {}\n", quote.unwrap_or_default().chars().take(400).collect::<String>()));
                    chips.push(json!({"kind": "evidence", "key": key, "label": format!("{title}{page}")}));
                }
            }
            "ticket" => {
                if let Some(t) = parse_ticket_ref(&link.reference).and_then(|n| crate::project_tickets::tickets(conn, project, Some(n)).ok()).and_then(|mut v| v.pop()) {
                    text.push_str(&format!("[티켓 {}] {} ({})\n", t.id, t.title, t.status));
                    chips.push(json!({"kind": "ticket", "key": key, "label": format!("{} {}", t.id, t.title)}));
                }
            }
            "note" => {
                if let Some(d) = parse_note_ref(&link.reference).and_then(|n| one(conn, project, n).ok()).filter(|d| d.kind == "decision" && d.status == "active") {
                    text.push_str(&format!("[결정 #{}] {}\n{}\n", d.no.unwrap_or(0), d.title, d.body.trim().chars().take(600).collect::<String>()));
                    chips.push(json!({"kind": "decision", "key": key, "label": format!("결정 #{}", d.no.unwrap_or(0))}));
                }
            }
            _ => {}
        }
    }
    let truncated = text.chars().count() > 12_000;
    let text: String = text.chars().take(12_000).collect();
    Ok(json!({
        "chips": chips,
        "files": [{"name": format!("postudio-note-{}.txt", note.id), "text": text}],
        "prompt": if note.kind == "question" { note.title.clone() } else { format!("{} “{}”에 대해 이야기해 보자.", note.id, note.title) },
        "truncated": truncated,
    }))
}

pub fn router(db: Arc<Db>) -> Router {
    let small = DefaultBodyLimit::max(64 * 1024);
    Router::new()
        .route("/api/projects/{id}/notes", get(list).post(create_route).layer(small.clone()))
        .route("/api/projects/{id}/notes/{nid}", get(get_one).patch(patch_route).delete(delete_route).layer(small.clone()))
        .route("/api/projects/{id}/notes/{nid}/ticket", post(promote_route).layer(small.clone()))
        .route("/api/projects/{id}/notes/{nid}/supersede", post(supersede_route).layer(small.clone()))
        .route("/api/projects/{id}/notes/{nid}/links", get(links_route))
        .route("/api/projects/{id}/notes/{nid}/trace", get(trace_route))
        .route("/api/projects/{id}/notes/{nid}/chat-draft", post(draft_route).layer(small))
        .with_state(db)
}

type S = State<Arc<Db>>;
fn bad() -> Response {
    error(StatusCode::BAD_REQUEST, "invalid_id")
}
fn if_match(headers: &HeaderMap) -> Option<i64> {
    headers.get(header::IF_MATCH)?.to_str().ok()?.trim().trim_matches('"').parse().ok()
}

async fn list(State(db): S, Path(id): Path<String>, Query(q): Query<ListQuery>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
        let list: Vec<Note> = notes(c, &id, None)?
            .into_iter()
            .filter(|n| q.kind.as_deref().is_none_or(|k| n.kind == k))
            .filter(|n| needle.as_ref().is_none_or(|w| n.title.to_lowercase().contains(w) || n.body.to_lowercase().contains(w)))
            .collect();
        Ok(json!({"notes": list}))
    })
    .await
}

async fn create_route(State(db): S, Path(id): Path<String>, Json(input): Json<CreateNote>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::CREATED, move |c| create(c, &id, input)).await
}

macro_rules! with_ids {
    ($id:ident, $nid:ident, $seq:ident) => {
        let (true, Some($seq)) = (valid_project_id(&$id), parse_note_ref(&$nid)) else { return bad() };
    };
}

async fn get_one(State(db): S, Path((id, nid)): Path<(String, String)>) -> Response {
    with_ids!(id, nid, seq);
    exec(&db, StatusCode::OK, move |c| one(c, &id, seq)).await
}

async fn patch_route(State(db): S, headers: HeaderMap, Path((id, nid)): Path<(String, String)>, Json(input): Json<PatchNote>) -> Response {
    with_ids!(id, nid, seq);
    let version = if_match(&headers);
    exec(&db, StatusCode::OK, move |c| patch(c, &id, seq, input, version)).await
}

async fn delete_route(State(db): S, Path((id, nid)): Path<(String, String)>) -> Response {
    with_ids!(id, nid, seq);
    exec_empty(&db, move |c| remove(c, &id, seq)).await
}

async fn promote_route(State(db): S, Path((id, nid)): Path<(String, String)>, body: Option<Json<PromoteIn>>) -> Response {
    with_ids!(id, nid, seq);
    let input = body.map(|Json(b)| b).unwrap_or_default();
    exec(&db, StatusCode::CREATED, move |c| promote(c, &id, seq, input)).await
}

async fn supersede_route(State(db): S, Path((id, nid)): Path<(String, String)>, Json(input): Json<SupersedeIn>) -> Response {
    with_ids!(id, nid, seq);
    exec(&db, StatusCode::CREATED, move |c| supersede(c, &id, seq, input)).await
}

async fn links_route(State(db): S, Path((id, nid)): Path<(String, String)>) -> Response {
    with_ids!(id, nid, seq);
    exec(&db, StatusCode::OK, move |c| links_of(c, &id, seq)).await
}

async fn trace_route(State(db): S, Path((id, nid)): Path<(String, String)>) -> Response {
    with_ids!(id, nid, seq);
    exec(&db, StatusCode::OK, move |c| trace_of(c, &id, seq)).await
}

async fn draft_route(State(db): S, Path((id, nid)): Path<(String, String)>, body: Option<Json<DraftIn>>) -> Response {
    with_ids!(id, nid, seq);
    let input = body.map(|Json(b)| b).unwrap_or_default();
    exec(&db, StatusCode::OK, move |c| chat_draft(c, &id, seq, input)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_refs_and_statuses() {
        assert_eq!(parse_note_ref("N-4"), Some(4));
        assert_eq!(parse_note_ref("n-12"), Some(12));
        assert_eq!(parse_note_ref("0"), None);
        assert_eq!(parse_note_ref("../1"), None);
        assert_eq!(statuses("idea")[0], "seed");
        assert_eq!(statuses("decision"), ["active", "superseded"]);
        assert!(statuses("memory").is_empty(), "memory is not a note");
    }

    async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        use tower::ServiceExt as _;
        let mut request = axum::http::Request::builder().method(method).uri(uri);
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
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn ideas_questions_and_decisions_work_end_to_end() {
        let library_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let library = crate::library::LibraryStore::open(library_dir.path()).unwrap();
        let app = crate::projects::router(library, dir.path().to_path_buf());
        let (_, project) = call(&app, "POST", "/api/projects", Some(json!({"name": "촉각 연구"}))).await;
        let p = project["id"].as_str().unwrap().to_owned();
        let (_, evidence) = call(&app, "POST", &format!("/api/projects/{p}/evidence"), Some(json!({"paper": {"arxivId": "2610.21090", "title": "RoboCloth"}, "page": 3, "quote": "a quote", "origin": "reader"}))).await;
        let eid = evidence["evidence"]["id"].as_str().or(evidence["id"].as_str()).unwrap().to_owned();

        let chat = "AbCdEfGh12345678";
        let (status, idea) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "idea", "title": "그리퍼 그림자 보정", "body": "파지 도구가 만든 그림자…", "links": [{"kind": "evidence", "ref": eid}], "origin": {"kind": "chat", "ref": chat, "how": "여기서 남김"}}))).await;
        assert_eq!(status, StatusCode::CREATED, "{idea}");
        assert_eq!((idea["id"].as_str(), idea["status"].as_str()), (Some("N-1"), Some("seed")));
        let (_, d1) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "decision", "title": "CAD로 무게중심 계산", "body": "이유: …"}))).await;
        assert_eq!((d1["status"].as_str(), d1["no"].as_i64()), (Some("active"), Some(1)));
        // validation
        for bad in [json!({"kind": "memory", "title": "x"}), json!({"kind": "idea", "title": ""}), json!({"kind": "idea", "title": "x", "status": "active"}), json!({"kind": "decision", "title": "x", "status": "superseded"}), json!({"kind": "idea", "title": "x", "links": [{"kind": "evidence", "ref": "nope"}]}), json!({"kind": "idea", "title": "x", "origin": {"kind": "ticket", "ref": "T-9"}})] {
            assert_eq!(call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(bad.clone())).await.0, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        }

        // a decision can be fixed within 24 hours (typos) but never given a status by hand
        assert_eq!(call(&app, "PATCH", &format!("/api/projects/{p}/notes/N-2"), Some(json!({"status": "superseded"}))).await.1["error"], "decision_immutable");
        assert_eq!(call(&app, "PATCH", &format!("/api/projects/{p}/notes/N-2"), Some(json!({"title": "CAD로 무게중심을 계산"}))).await.0, StatusCode::OK);
        // ... and replaced by a new decision, which keeps the old record
        let (status, replaced) = call(&app, "POST", &format!("/api/projects/{p}/notes/N-2/supersede"), Some(json!({"title": "레이저로 실측", "body": "CAD는 밀도 불균일을 반영 못 함"}))).await;
        assert_eq!(status, StatusCode::CREATED, "{replaced}");
        assert_eq!((replaced["note"]["no"].as_i64(), replaced["note"]["id"].as_str()), (Some(2), Some("N-3")));
        assert_eq!((replaced["superseded"]["status"].as_str(), replaced["superseded"]["supersededBy"].as_str()), (Some("superseded"), Some("N-3")));
        assert_eq!(call(&app, "POST", &format!("/api/projects/{p}/notes/N-2/supersede"), Some(json!({"title": "또"}))).await.1["error"], "not_supersedable");
        let (_, old_links) = call(&app, "GET", &format!("/api/projects/{p}/notes/N-2/links"), None).await;
        assert_eq!(old_links["in"][0], json!({"kind": "note", "ref": "N-3", "how": "가 대체"}));
        let (_, new_links) = call(&app, "GET", &format!("/api/projects/{p}/notes/N-3/links"), None).await;
        assert_eq!(new_links["out"][0]["how"], "대체함");

        // questions carry an answer
        let (_, q) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "question", "title": "오프셋을 매번 다시 잡나?"}))).await;
        assert_eq!(q["id"], "N-4");
        let (ok, answered) = call(&app, "PATCH", &format!("/api/projects/{p}/notes/N-4"), Some(json!({"status": "answered", "answer": "30분마다 영점 조정"}))).await;
        assert_eq!((ok, answered["answer"].as_str()), (StatusCode::OK, Some("30분마다 영점 조정")));
        assert_eq!(call(&app, "PATCH", &format!("/api/projects/{p}/notes/N-1"), Some(json!({"answer": "x"}))).await.1["error"], "invalid_answer");

        // promote the idea; the trace walks chat → ticket it was started from → quote
        let (status, promoted) = call(&app, "POST", &format!("/api/projects/{p}/notes/N-1/ticket"), None).await;
        assert_eq!(status, StatusCode::CREATED, "{promoted}");
        assert_eq!((promoted["note"]["status"].as_str(), promoted["note"]["ticketId"].as_str()), (Some("adopted"), Some("T-1")));
        call(&app, "PUT", &format!("/api/chats/{chat}/project"), Some(json!({"projectId": p, "ticketId": "T-1"}))).await;
        call(&app, "POST", &format!("/api/projects/{p}/tickets/T-1/links"), Some(json!({"evidenceId": eid}))).await;
        let (_, trace) = call(&app, "GET", &format!("/api/projects/{p}/notes/N-1/trace"), None).await;
        let path: Vec<(&str, &str)> = trace["path"].as_array().unwrap().iter().map(|s| (s["kind"].as_str().unwrap(), s["ref"].as_str().unwrap())).collect();
        assert_eq!(path, [("chat", chat), ("ticket", "T-1"), ("evidence", eid.as_str())], "{trace}");

        // a chat started from a note shows up in its incoming links; its draft carries memory, the note and one step of links
        call(&app, "POST", &format!("/api/projects/{p}/memory"), Some(json!({"label": "셋업", "text": "Piper 팔"}))).await;
        let started = "ZyXwVuTs87654321";
        assert_eq!(call(&app, "PUT", &format!("/api/chats/{started}/project"), Some(json!({"projectId": p, "noteId": "N-1"}))).await.0, StatusCode::OK);
        let (_, links) = call(&app, "GET", &format!("/api/projects/{p}/notes/N-1/links"), None).await;
        assert!(links["in"].as_array().unwrap().iter().any(|l| l["kind"] == "chat" && l["ref"] == started && l["how"] == "이 노트에서 시작"), "{links}");
        let (_, draft) = call(&app, "POST", &format!("/api/projects/{p}/notes/N-1/chat-draft"), None).await;
        let text = draft["files"][0]["text"].as_str().unwrap();
        assert!(text.contains("Piper 팔") && text.contains("그리퍼 그림자 보정") && text.contains("a quote"), "{text}");

        // list / filter / delete restores the replaced decision; numbers are never reused
        let (_, only_dec) = call(&app, "GET", &format!("/api/projects/{p}/notes?kind=decision"), None).await;
        assert_eq!(only_dec["notes"].as_array().unwrap().len(), 2);
        assert_eq!(call(&app, "DELETE", &format!("/api/projects/{p}/notes/N-3"), None).await.0, StatusCode::NO_CONTENT);
        let (_, back) = call(&app, "GET", &format!("/api/projects/{p}/notes/N-2"), None).await;
        assert_eq!((back["status"].as_str(), back["supersededBy"].is_null()), (Some("active"), true));
        let (_, next) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "decision", "title": "다음 결정"}))).await;
        assert_eq!((next["id"].as_str(), next["no"].as_i64()), (Some("N-5"), Some(3)));
    }
}
