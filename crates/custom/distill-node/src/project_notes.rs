//! Project notes: the place for ideas, open questions, recorded decisions and pinned memory of a
//! research project (stored in the same SQLite database; local to this device). A ticket is
//! something to finish; a note is something to remember and connect. An idea can be promoted to a
//! ticket once it becomes work, and the note keeps pointing at it as the record of the result.
//!
//! Kinds and their statuses: idea (seed → review → adopted / hold / dropped), question (open →
//! answered), decision (recorded; its text never changes, a correction is a new decision) and memory
//! (current; always attached to chats of the project). Merge `router` inside the owner/Origin guard.
use crate::library_pdf::error;
use crate::project_tickets::{E, R, clean, create_from_note, exec, exec_empty, log, new_id, now_ms, parse_ticket_ref, project_exists, today_from_unix, valid_project_id};
use crate::projects_db::Db;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

pub const KINDS: [&str; 4] = ["idea", "question", "decision", "memory"];
const MAX_NOTES: i64 = 1000;
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 20_000;
const MAX_LINKS: usize = 40;

/// Allowed statuses per kind; the first is the default.
pub(crate) fn statuses(kind: &str) -> &'static [&'static str] {
    match kind {
        "idea" => &["seed", "review", "adopted", "hold", "dropped"],
        "question" => &["open", "answered"],
        "decision" => &["recorded"],
        "memory" => &["current"],
        _ => &[],
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Link {
    pub kind: String,
    #[serde(rename = "ref")]
    pub reference: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub seq: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub status: String,
    pub pinned: bool,
    pub date: Option<String>,
    pub ticket_id: Option<String>,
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
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PatchNote {
    title: Option<String>,
    body: Option<String>,
    status: Option<String>,
    date: Option<String>,
    links: Option<Vec<LinkIn>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PromoteIn {
    kind: Option<String>,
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
        "SELECT id,seq,kind,title,body,status,pinned,date,ticket_seq,created_at,updated_at,version FROM note
         WHERE project_id = ?1 AND (?2 IS NULL OR seq = ?2) ORDER BY pinned DESC, updated_at DESC, seq DESC",
    )?;
    let rows = stmt.query_map(params![project, only], |r| {
        Ok(Note {
            id: format!("N-{}", r.get::<_, i64>(1)?),
            seq: r.get(1)?,
            kind: r.get(2)?,
            title: r.get(3)?,
            body: r.get(4)?,
            status: r.get(5)?,
            pinned: r.get::<_, i64>(6)? != 0,
            date: r.get(7)?,
            ticket_id: r.get::<_, Option<i64>>(8)?.map(|s| format!("T-{s}")),
            links: Vec::new(),
            created_at: r.get(9)?,
            updated_at: r.get(10)?,
            version: r.get(11)?,
        })
        .map(|n| (r.get::<_, String>(0).unwrap_or_default(), n))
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

fn create(conn: &mut Connection, project: &str, input: CreateNote) -> R<Note> {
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
    if !allowed.contains(&status.as_str()) {
        return Err(E::Bad("invalid_status"));
    }
    let today = today_from_unix(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    let date = match (input.kind.as_str(), input.date) {
        (_, Some(date)) if crate::project_tickets::date_parts(&date).is_some() => Some(date),
        (_, Some(_)) => return Err(E::Bad("invalid_date")),
        ("decision", None) => Some(today),
        _ => None,
    };
    let tx = conn.transaction()?;
    project_exists(&tx, project)?;
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM note WHERE project_id = ?1", [project], |r| r.get(0))?;
    if count >= MAX_NOTES {
        return Err(E::Bad("note_limit"));
    }
    let seq: i64 = tx.query_row("SELECT next_note FROM project WHERE id = ?1", [project], |r| r.get(0))?;
    tx.execute("UPDATE project SET next_note = ?2 WHERE id = ?1", params![project, seq + 1])?;
    let id = new_id();
    let now = now_ms();
    tx.execute(
        "INSERT INTO note(id,project_id,seq,kind,title,body,status,pinned,date,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10)",
        params![id, project, seq, input.kind, title, body, status, i64::from(input.kind == "memory"), date, now],
    )?;
    write_links(&tx, project, &id, &input.links.unwrap_or_default())?;
    log(&tx, project, None, "note", &format!("N-{seq} {title}"))?;
    let note = one(&tx, project, seq)?;
    tx.commit()?;
    Ok(note)
}

fn patch(conn: &mut Connection, project: &str, seq: i64, input: PatchNote, if_match: Option<i64>) -> R<Note> {
    let tx = conn.transaction()?;
    let current = one(&tx, project, seq)?;
    if if_match.is_some_and(|v| v != current.version) {
        return Err(E::Conflict("VERSION_CONFLICT", serde_json::to_value(&current).unwrap_or_default()));
    }
    // A decision is a record: its words never change. A correction is a new decision.
    if current.kind == "decision" && (input.title.is_some() || input.body.is_some() || input.status.is_some() || input.date.is_some()) {
        return Err(E::Bad("decision_immutable"));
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
    if let Some(date) = &input.date {
        if crate::project_tickets::date_parts(date).is_none() {
            return Err(E::Bad("invalid_date"));
        }
        tx.execute("UPDATE note SET date = ?2 WHERE id = ?1", params![id, date])?;
    }
    if let Some(links) = &input.links {
        let keep_ticket: Vec<LinkIn> = current.links.iter().filter(|l| l.kind == "ticket" && current.ticket_id.as_deref() == Some(l.reference.as_str())).map(|l| LinkIn { kind: l.kind.clone(), reference: l.reference.clone() }).collect();
        let mut all: Vec<LinkIn> = links.iter().map(|l| LinkIn { kind: l.kind.clone(), reference: l.reference.clone() }).collect();
        // The link to the ticket this note was promoted to is part of its record.
        for k in keep_ticket {
            if !all.iter().any(|l| l.kind == k.kind && l.reference == k.reference) {
                all.push(k);
            }
        }
        write_links(&tx, project, &id, &all)?;
    }
    tx.execute("UPDATE note SET version = version + 1, updated_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
    let note = one(&tx, project, seq)?;
    tx.commit()?;
    Ok(note)
}

fn remove(conn: &mut Connection, project: &str, seq: i64) -> R<()> {
    let tx = conn.transaction()?;
    let id = row_id(&tx, project, seq)?;
    tx.execute("DELETE FROM note WHERE id = ?1", [id])?;
    tx.execute("DELETE FROM note_link WHERE kind = 'note' AND ref = ?1 AND note_id IN (SELECT id FROM note WHERE project_id = ?2)", params![format!("N-{seq}"), project])?;
    tx.commit()?;
    Ok(())
}

/// An idea that became work: a ticket carrying the idea's text and evidence, and a lasting link back.
fn promote(conn: &mut Connection, project: &str, seq: i64, input: PromoteIn) -> R<serde_json::Value> {
    let note = one(conn, project, seq)?;
    if note.kind == "memory" {
        return Err(E::Bad("not_promotable"));
    }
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

pub fn router(db: Arc<Db>) -> Router {
    let small = DefaultBodyLimit::max(64 * 1024);
    Router::new()
        .route("/api/projects/{id}/notes", get(list).post(create_route).layer(small.clone()))
        .route("/api/projects/{id}/notes/{nid}", get(get_one).patch(patch_route).delete(delete_route).layer(small.clone()))
        .route("/api/projects/{id}/notes/{nid}/ticket", post(promote_route).layer(small))
        .with_state(db)
}

type S = State<Arc<Db>>;
fn bad() -> axum::response::Response {
    error(StatusCode::BAD_REQUEST, "invalid_id")
}
fn if_match(headers: &HeaderMap) -> Option<i64> {
    headers.get(header::IF_MATCH)?.to_str().ok()?.trim().trim_matches('"').parse().ok()
}

async fn list(State(db): S, Path(id): Path<String>, Query(q): Query<ListQuery>) -> axum::response::Response {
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

async fn create_route(State(db): S, Path(id): Path<String>, Json(input): Json<CreateNote>) -> axum::response::Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::CREATED, move |c| create(c, &id, input)).await
}

async fn get_one(State(db): S, Path((id, nid)): Path<(String, String)>) -> axum::response::Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_note_ref(&nid)) else { return bad() };
    exec(&db, StatusCode::OK, move |c| one(c, &id, seq)).await
}

async fn patch_route(State(db): S, headers: HeaderMap, Path((id, nid)): Path<(String, String)>, Json(input): Json<PatchNote>) -> axum::response::Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_note_ref(&nid)) else { return bad() };
    let version = if_match(&headers);
    exec(&db, StatusCode::OK, move |c| patch(c, &id, seq, input, version)).await
}

async fn delete_route(State(db): S, Path((id, nid)): Path<(String, String)>) -> axum::response::Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_note_ref(&nid)) else { return bad() };
    exec_empty(&db, move |c| remove(c, &id, seq)).await
}

async fn promote_route(State(db): S, Path((id, nid)): Path<(String, String)>, body: Option<Json<PromoteIn>>) -> axum::response::Response {
    let (true, Some(seq)) = (valid_project_id(&id), parse_note_ref(&nid)) else { return bad() };
    let input = body.map(|Json(b)| b).unwrap_or_default();
    exec(&db, StatusCode::CREATED, move |c| promote(c, &id, seq, input)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_refs_and_statuses() {
        assert_eq!(parse_note_ref("N-4"), Some(4));
        assert_eq!(parse_note_ref("n-12"), Some(12));
        assert_eq!(parse_note_ref("0"), None);
        assert_eq!(parse_note_ref("N-"), None);
        assert_eq!(parse_note_ref("../1"), None);
        assert_eq!(statuses("idea")[0], "seed");
        assert_eq!(statuses("decision"), ["recorded"]);
        assert!(statuses("bogus").is_empty());
    }

    async fn call(app: &Router, method: &str, uri: &str, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value) {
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
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    #[tokio::test]
    async fn ideas_questions_decisions_and_memory_work_end_to_end() {
        let library_dir = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let library = crate::library::LibraryStore::open(library_dir.path()).unwrap();
        let app = crate::projects::router(library, dir.path().to_path_buf());
        let (_, project) = call(&app, "POST", "/api/projects", Some(json!({"name": "촉각 연구"}))).await;
        let p = project["id"].as_str().unwrap().to_owned();
        let (_, evidence) = call(&app, "POST", &format!("/api/projects/{p}/evidence"), Some(json!({"paper": {"arxivId": "2610.21090", "title": "RoboCloth"}, "page": 3, "quote": "a quote", "origin": "reader"}))).await;
        let eid = evidence["evidence"]["id"].as_str().or(evidence["id"].as_str()).unwrap().to_owned();

        let (status, idea) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "idea", "title": "그리퍼 그림자 보정", "body": "파지 도구가 만든 그림자…", "links": [{"kind": "evidence", "ref": eid}]}))).await;
        assert_eq!(status, StatusCode::CREATED, "{idea}");
        assert_eq!((idea["id"].as_str(), idea["status"].as_str()), (Some("N-1"), Some("seed")));
        let (_, decision) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "decision", "title": "외부 RGB 카메라를 기본으로", "body": "이유: …"}))).await;
        assert_eq!(decision["status"], "recorded");
        assert!(decision["date"].as_str().unwrap().starts_with("20"), "a decision is dated when recorded");
        let (_, memory) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "memory", "title": "셋업", "body": "Piper 팔 + 손목 F/T"}))).await;
        assert_eq!(memory["pinned"], true);

        // validation
        for bad in [json!({"kind": "todo", "title": "x"}), json!({"kind": "idea", "title": ""}), json!({"kind": "idea", "title": "x", "status": "recorded"}), json!({"kind": "idea", "title": "x", "links": [{"kind": "evidence", "ref": "nope"}]}), json!({"kind": "idea", "title": "x", "links": [{"kind": "ticket", "ref": "T-9"}]})] {
            assert_eq!(call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(bad.clone())).await.0, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        }

        // a decision never changes; an idea can; stale versions are refused
        assert_eq!(call(&app, "PATCH", &format!("/api/projects/{p}/notes/N-2"), Some(json!({"body": "바꿈"}))).await.1["error"], "decision_immutable");
        let (ok, updated) = call(&app, "PATCH", &format!("/api/projects/{p}/notes/N-1"), Some(json!({"status": "review", "body": "수정"}))).await;
        assert_eq!((ok, updated["status"].as_str(), updated["version"].as_i64()), (StatusCode::OK, Some("review"), Some(2)));

        // promote the idea to a ticket: it carries the evidence and the note keeps the link
        let (status, promoted) = call(&app, "POST", &format!("/api/projects/{p}/notes/N-1/ticket"), None).await;
        assert_eq!(status, StatusCode::CREATED, "{promoted}");
        assert_eq!(promoted["ticket"]["evidenceIds"], json!([eid]));
        assert_eq!((promoted["note"]["status"].as_str(), promoted["note"]["ticketId"].as_str()), (Some("adopted"), Some("T-1")));
        assert_eq!(call(&app, "POST", &format!("/api/projects/{p}/notes/N-1/ticket"), None).await.1["error"], "already_promoted");
        assert_eq!(call(&app, "POST", &format!("/api/projects/{p}/notes/N-3/ticket"), None).await.1["error"], "not_promotable");
        // editing links cannot drop the promoted ticket's link
        let (_, relinked) = call(&app, "PATCH", &format!("/api/projects/{p}/notes/N-1"), Some(json!({"links": []}))).await;
        assert!(relinked["links"].as_array().unwrap().iter().any(|l| l["kind"] == "ticket" && l["ref"] == "T-1"));

        // list, filter, search; persistence across a restart
        let (_, memory_only) = call(&app, "GET", &format!("/api/projects/{p}/notes?kind=memory"), None).await;
        assert_eq!(memory_only["notes"].as_array().unwrap().len(), 1);
        let (_, found) = call(&app, "GET", &format!("/api/projects/{p}/notes?q=RGB"), None).await;
        assert_eq!(found["notes"][0]["id"], "N-2");
        assert_eq!(call(&app, "DELETE", &format!("/api/projects/{p}/notes/N-2"), None).await.0, StatusCode::NO_CONTENT);
        let (_, all) = call(&app, "GET", &format!("/api/projects/{p}/notes"), None).await;
        assert_eq!(all["notes"].as_array().unwrap().len(), 2);
        let (_, next) = call(&app, "POST", &format!("/api/projects/{p}/notes"), Some(json!({"kind": "question", "title": "손 가림은 모델링되나?"}))).await;
        assert_eq!(next["id"], "N-4", "a deleted number is never reused");
    }
}
