//! Project memory: a short list of facts every chat of the project must know (setup, data,
//! constraints, terms, people). It is not a set of notes: one list per project, at most 30 lines,
//! attached to chats by default. Changes keep a history. Merge `router` inside the owner/Origin guard.
use crate::library_pdf::error;
use crate::project_tickets::{E, R, clean, exec, exec_empty, new_id, now_ms, project_exists, valid_project_id};
use crate::projects_db::Db;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    response::Response,
    routing::{get, patch},
};
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

pub const LABELS: [&str; 6] = ["셋업", "데이터", "제약", "용어", "사람", "기타"];
const MAX_LINES: i64 = 30;
const MAX_TEXT: usize = 200;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub id: String,
    pub label: String,
    pub text: String,
    pub updated_at: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LineIn {
    label: Option<String>,
    text: Option<String>,
}

pub(crate) fn lines(conn: &Connection, project: &str) -> R<Vec<Line>> {
    let mut stmt = conn.prepare("SELECT id,label,text,updated_at FROM memory_line WHERE project_id = ?1 ORDER BY ord, rowid")?;
    let rows = stmt.query_map([project], |r| Ok(Line { id: r.get(0)?, label: r.get(1)?, text: r.get(2)?, updated_at: r.get(3)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn history(tx: &Connection, project: &str, action: &str, label: &str, text: &str) -> R<()> {
    tx.execute("INSERT INTO memory_history(project_id,action,label,text,at) VALUES (?1,?2,?3,?4,?5)", params![project, action, label, text, now_ms()])?;
    Ok(())
}

fn label_ok(label: &str) -> R<String> {
    LABELS.contains(&label).then(|| label.to_owned()).ok_or(E::Bad("invalid_label"))
}

fn add(conn: &mut Connection, project: &str, input: LineIn) -> R<Line> {
    let text = clean(input.text.as_deref().unwrap_or(""), MAX_TEXT).ok_or(E::Bad("invalid_text"))?;
    let label = label_ok(input.label.as_deref().unwrap_or("기타"))?;
    let tx = conn.transaction()?;
    project_exists(&tx, project)?;
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM memory_line WHERE project_id = ?1", [project], |r| r.get(0))?;
    if count >= MAX_LINES {
        return Err(E::Bad("memory_full"));
    }
    let ord: i64 = tx.query_row("SELECT COALESCE(MAX(ord), 0) + 1 FROM memory_line WHERE project_id = ?1", [project], |r| r.get(0))?;
    let id = new_id();
    tx.execute("INSERT INTO memory_line(id,project_id,label,text,ord,updated_at) VALUES (?1,?2,?3,?4,?5,?6)", params![id, project, label, text, ord, now_ms()])?;
    history(&tx, project, "add", &label, &text)?;
    let line = lines(&tx, project)?.into_iter().find(|l| l.id == id).ok_or(E::Db)?;
    tx.commit()?;
    Ok(line)
}

fn change(conn: &mut Connection, project: &str, id: &str, input: LineIn) -> R<Line> {
    let tx = conn.transaction()?;
    let old = lines(&tx, project)?.into_iter().find(|l| l.id == id).ok_or(E::NotFound("memory_line_not_found"))?;
    let text = match input.text.as_deref() {
        Some(t) => clean(t, MAX_TEXT).ok_or(E::Bad("invalid_text"))?,
        None => old.text.clone(),
    };
    let label = match input.label.as_deref() {
        Some(l) => label_ok(l)?,
        None => old.label.clone(),
    };
    tx.execute("UPDATE memory_line SET label = ?2, text = ?3, updated_at = ?4 WHERE id = ?1", params![id, label, text, now_ms()])?;
    history(&tx, project, "change", &old.label, &old.text)?;
    let line = lines(&tx, project)?.into_iter().find(|l| l.id == id).ok_or(E::Db)?;
    tx.commit()?;
    Ok(line)
}

fn remove(conn: &mut Connection, project: &str, id: &str) -> R<()> {
    let tx = conn.transaction()?;
    let old = lines(&tx, project)?.into_iter().find(|l| l.id == id).ok_or(E::NotFound("memory_line_not_found"))?;
    tx.execute("DELETE FROM memory_line WHERE id = ?1", [id])?;
    history(&tx, project, "remove", &old.label, &old.text)?;
    tx.commit()?;
    Ok(())
}

pub fn router(db: Arc<Db>) -> Router {
    let small = DefaultBodyLimit::max(4 * 1024);
    Router::new()
        .route("/api/projects/{id}/memory", get(list).post(add_route).layer(small.clone()))
        .route("/api/projects/{id}/memory/history", get(history_route))
        .route("/api/projects/{id}/memory/chat", get(chat_route))
        .route("/api/projects/{id}/memory/{lid}", patch(change_route).delete(delete_route).layer(small))
        .with_state(db)
}

fn bad() -> Response {
    error(StatusCode::BAD_REQUEST, "invalid_id")
}

async fn list(State(db): State<Arc<Db>>, Path(id): Path<String>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        Ok(json!({"lines": lines(c, &id)?, "labels": LABELS, "max": MAX_LINES}))
    })
    .await
}

async fn history_route(State(db): State<Arc<Db>>, Path(id): Path<String>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        let mut stmt = c.prepare("SELECT action,label,text,at FROM memory_history WHERE project_id = ?1 ORDER BY id DESC LIMIT 50")?;
        let rows: Vec<serde_json::Value> = stmt.query_map([&id], |r| Ok(json!({"action": r.get::<_, String>(0)?, "label": r.get::<_, String>(1)?, "text": r.get::<_, String>(2)?, "at": r.get::<_, i64>(3)?})))?.collect::<Result<_, _>>()?;
        Ok(json!({"history": rows}))
    })
    .await
}

/// The chat that maintains this project's memory, if one was started.
async fn chat_route(State(db): State<Arc<Db>>, Path(id): Path<String>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::OK, move |c| {
        project_exists(c, &id)?;
        let chat: Option<String> = c.query_row("SELECT chat_id FROM chat_link WHERE project_id = ?1 AND purpose = 'memory' ORDER BY created_at LIMIT 1", [&id], |r| r.get(0)).optional()?;
        Ok(json!({"chatId": chat}))
    })
    .await
}

async fn add_route(State(db): State<Arc<Db>>, Path(id): Path<String>, Json(input): Json<LineIn>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::CREATED, move |c| add(c, &id, input)).await
}

async fn change_route(State(db): State<Arc<Db>>, Path((id, lid)): Path<(String, String)>, Json(input): Json<LineIn>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec(&db, StatusCode::OK, move |c| change(c, &id, &lid, input)).await
}

async fn delete_route(State(db): State<Arc<Db>>, Path((id, lid)): Path<(String, String)>) -> Response {
    if !valid_project_id(&id) {
        return bad();
    }
    exec_empty(&db, move |c| remove(c, &id, &lid)).await
}

/// The same lookup for the model tools and the chat context (read-only connection).
pub(crate) fn exists(conn: &Connection, project: &str, id: &str) -> bool {
    conn.query_row("SELECT 1 FROM memory_line WHERE project_id = ?1 AND id = ?2", params![project, id], |_| Ok(())).optional().ok().flatten().is_some()
}
