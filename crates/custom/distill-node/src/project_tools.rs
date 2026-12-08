//! Read-only tools that let the chat model look at the owner's research projects: overview,
//! search, evidence, one ticket, and the calendar. They run on a read-only database connection that
//! cannot write, take no path or host from the model, and never fail the whole answer: a wrong id or
//! argument comes back as `{"error": ...}` so the model can correct itself.
//!
//! Everything returned is the owner's own data but still untrusted text for the model: strings are
//! bounded, control characters become spaces, and `[[`/`]]` are broken up so stored text cannot forge
//! the page-link or project-proposal markers.
use crate::project_notes;
use crate::project_tickets::{self, Ticket};
use crate::projects_db;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

const TOOLS: [&str; 7] = ["project_overview", "project_search", "project_evidence", "ticket_get", "calendar_list", "note_search", "note_get"];

pub(crate) fn handles(name: &str) -> bool {
    TOOLS.contains(&name)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Overview {
    project_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Search {
    query: String,
    kind: Option<String>,
    limit: Option<usize>,
    project_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EvidenceArgs {
    claim_id: Option<String>,
    ticket_id: Option<String>,
    limit: Option<usize>,
    project_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TicketArgs {
    ticket_id: String,
    project_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoteSearch {
    query: Option<String>,
    kind: Option<String>,
    status: Option<String>,
    limit: Option<usize>,
    project_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoteArgs {
    note_id: String,
    project_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CalendarArgs {
    from: String,
    to: String,
    project_id: Option<String>,
}

fn fail(code: &str, hint: &str) -> Value {
    json!({"error": code, "hint": hint})
}

/// Bounded plain text with the proposal/link markers defused.
fn s(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .replace("[[", "[ [")
        .replace("]]", "] ]")
}

fn hex32(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Which project a call is about: the one named, else the one bound to this chat, else the most
/// recently used active one. The second value is the ticket this chat is bound to.
fn resolve(conn: &Connection, chat_id: &str, given: Option<&str>) -> Result<(String, Option<i64>), Value> {
    let bound = project_tickets::chat_link(conn, chat_id);
    if let Some(id) = given {
        if !hex32(id) {
            return Err(fail("invalid_project_id", "Use the 32-character project id from the project context."));
        }
        let exists = conn.query_row("SELECT 1 FROM project WHERE id = ?1", [id], |_| Ok(())).optional().ok().flatten().is_some();
        if !exists {
            return Err(fail("project_not_found", "No project has this id. Call project_overview without projectId to see the available projects."));
        }
        let ticket = bound.filter(|(p, _)| p == id).and_then(|(_, t)| t);
        return Ok((id.to_owned(), ticket));
    }
    if let Some((project, ticket)) = bound {
        return Ok((project, ticket));
    }
    conn.query_row("SELECT id FROM project WHERE status = 'active' ORDER BY MAX(last_used_at, updated_at) DESC, id LIMIT 1", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .map(|id| (id, None))
        .ok_or_else(|| fail("no_project", "The owner has no active research project yet."))
}

fn ticket_json(t: &Ticket, with_body: bool) -> Value {
    let done = t.checklist.iter().filter(|c| c.done).count();
    let mut value = json!({
        "id": t.id, "title": s(&t.title, 200), "kind": t.kind, "status": t.status, "due": t.due, "sprintId": t.sprint_id, "claimId": t.claim_id,
        "checklist": format!("{done}/{}", t.checklist.len()), "evidenceCount": t.evidence_ids.len(), "chatCount": t.chat_ids.len(),
    });
    if with_body {
        value["body"] = s(&t.body, 4000).into();
        value["checklistItems"] = t.checklist.iter().map(|c| json!({"text": s(&c.text, 200), "done": c.done})).collect();
    }
    value
}

fn evidence_rows(conn: &Connection, project: &str, ids: Option<&[String]>, claim: Option<&str>, limit: usize) -> Vec<Value> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT id,claim_id,arxiv_id,doi,title,page,quote,note,origin FROM evidence WHERE project_id = ?1 AND (?2 IS NULL OR claim_id = ?2) ORDER BY seq DESC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(params![project, claim], |r| {
        Ok((
            r.get::<_, String>(0)?,
            json!({
                "id": r.get::<_, String>(0)?, "claimId": r.get::<_, Option<String>>(1)?, "arxivId": r.get::<_, Option<String>>(2)?, "doi": r.get::<_, Option<String>>(3)?,
                "paper": s(&r.get::<_, String>(4)?, 200), "page": r.get::<_, Option<i64>>(5)?,
                "quote": r.get::<_, Option<String>>(6)?.map(|q| s(&q, 600)), "note": r.get::<_, Option<String>>(7)?.map(|n| s(&n, 300)), "origin": r.get::<_, String>(8)?,
            }),
        ))
    }) else {
        return Vec::new();
    };
    rows.flatten().filter(|(id, _)| ids.is_none_or(|ids| ids.contains(id))).map(|(_, v)| v).take(limit).collect()
}

fn overview(conn: &Connection, chat_id: &str, args: Overview) -> Value {
    let (project, bound_ticket) = match resolve(conn, chat_id, args.project_id.as_deref()) {
        Ok(found) => found,
        Err(e) => return e,
    };
    let today = {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        project_tickets::today_from_unix(secs)
    };
    let Ok(Some((name, question, status))) = conn
        .query_row("SELECT name,question,status FROM project WHERE id = ?1", [&project], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .optional()
    else {
        return fail("project_not_found", "The project no longer exists.");
    };
    let all = project_tickets::tickets(conn, &project, None).unwrap_or_default();
    let mut counts = json!({"todo": 0, "doing": 0, "review": 0, "done": 0});
    for t in &all {
        counts[t.status.as_str()] = json!(counts[t.status.as_str()].as_i64().unwrap_or(0) + 1);
    }
    let sprints = project_tickets::sprints(conn, &project).unwrap_or_default();
    let current = sprints.iter().find(|sp| sp.closed_at.is_none() && sp.start.as_str() <= today.as_str() && sp.end.as_str() >= today.as_str());
    let current_json = current.map(|sp| {
        let mine: Vec<&Ticket> = all.iter().filter(|t| t.sprint_id.as_deref() == Some(sp.id.as_str())).collect();
        json!({"id": sp.id, "name": s(&sp.name, 80), "goal": s(&sp.goal, 200), "start": sp.start, "end": sp.end, "tickets": mine.len(), "done": mine.iter().filter(|t| t.status == "done").count()})
    });
    let open: Vec<Value> = all.iter().filter(|t| t.status != "done").take(15).map(|t| ticket_json(t, false)).collect();
    let deadlines: Vec<Value> = project_tickets::deadlines(conn, &project)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.at.get(..10).is_some_and(|day| day >= today.as_str()))
        .take(5)
        .map(|d| json!({"id": d.id, "name": s(&d.name, 120), "at": d.at, "tz": d.tz}))
        .collect();
    let claims: Vec<Value> = conn
        .prepare("SELECT id,title,(SELECT COUNT(*) FROM evidence WHERE claim_id = claim.id) FROM claim WHERE project_id = ?1 ORDER BY ord, rowid LIMIT 30")
        .ok()
        .map(|mut stmt| {
            stmt.query_map([&project], |r| Ok(json!({"id": r.get::<_, String>(0)?, "title": s(&r.get::<_, String>(1)?, 200), "evidenceCount": r.get::<_, i64>(2)?})))
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let evidence_total: i64 = conn.query_row("SELECT COUNT(*) FROM evidence WHERE project_id = ?1", [&project], |r| r.get(0)).unwrap_or(0);
    let unsorted: i64 = conn.query_row("SELECT COUNT(*) FROM evidence WHERE project_id = ?1 AND claim_id IS NULL", [&project], |r| r.get(0)).unwrap_or(0);
    let others: Vec<Value> = conn
        .prepare("SELECT id,name FROM project WHERE status = 'active' AND id <> ?1 ORDER BY MAX(last_used_at, updated_at) DESC LIMIT 9")
        .ok()
        .map(|mut stmt| {
            stmt.query_map([&project], |r| Ok(json!({"id": r.get::<_, String>(0)?, "name": s(&r.get::<_, String>(1)?, 120)})))
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let bound = bound_ticket.and_then(|seq| all.iter().find(|t| t.seq == seq)).map(|t| ticket_json(t, true));
    let project_notes = project_notes::notes(conn, &project, None).unwrap_or_default();
    let mut note_counts = json!({"idea": 0, "question": 0, "decision": 0});
    for n in &project_notes {
        note_counts[n.kind.as_str()] = json!(note_counts[n.kind.as_str()].as_i64().unwrap_or(0) + 1);
    }
    let memory: Vec<Value> = crate::project_memory::lines(conn, &project).unwrap_or_default().iter().map(|l| json!({"label": l.label, "text": s(&l.text, 200)})).collect();
    let bound_note = conn
        .query_row("SELECT note_seq FROM chat_link WHERE chat_id = ?1 AND project_id = ?2", params![chat_id, project], |r| r.get::<_, Option<i64>>(0))
        .optional()
        .ok()
        .flatten()
        .flatten()
        .and_then(|seq| project_notes.iter().find(|n| n.seq == seq))
        .map(|n| note_brief(n, None));
    json!({
        "project": {"id": project, "name": s(&name, 120), "question": s(&question, 500), "status": status},
        "today": today, "claims": claims, "evidence": {"total": evidence_total, "unsorted": unsorted},
        "tickets": {"counts": counts, "open": open, "openShown": open.len(), "total": all.len()},
        "currentSprint": current_json, "upcomingDeadlines": deadlines,
        "recentActivity": project_tickets::activity(conn, &project, None, 8).unwrap_or_default(),
        "boundTicket": bound, "otherProjects": others,
        "notes": {"counts": note_counts, "boundNote": bound_note}, "memory": memory,
    })
}

/// `%`/`_`/`\` in the model's words are literals, not wildcards.
fn like(query: &str) -> String {
    let escaped: String = query.chars().flat_map(|c| if matches!(c, '%' | '_' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
    format!("%{escaped}%")
}

fn search(conn: &Connection, chat_id: &str, args: Search) -> Value {
    let query = args.query.trim().to_owned();
    if query.is_empty() || query.chars().count() > 200 || query.chars().any(char::is_control) {
        return fail("invalid_query", "Give 1 to 200 characters of plain text.");
    }
    let kind = args.kind.as_deref().unwrap_or("any");
    if !matches!(kind, "any" | "evidence" | "ticket") {
        return fail("invalid_kind", "kind is any, evidence or ticket.");
    }
    let limit = args.limit.unwrap_or(8).clamp(1, 12);
    let (project, _) = match resolve(conn, chat_id, args.project_id.as_deref()) {
        Ok(found) => found,
        Err(e) => return e,
    };
    let pattern = like(&query);
    let mut evidence = Vec::new();
    if kind != "ticket"
        && let Ok(mut stmt) = conn.prepare(
            "SELECT id,title,page,quote,note FROM evidence WHERE project_id = ?1 AND (quote LIKE ?2 ESCAPE '\\' OR note LIKE ?2 ESCAPE '\\' OR title LIKE ?2 ESCAPE '\\') ORDER BY seq DESC LIMIT ?3",
        )
        && let Ok(rows) = stmt.query_map(params![project, pattern, limit as i64], |r| {
            Ok(json!({"id": r.get::<_, String>(0)?, "paper": s(&r.get::<_, String>(1)?, 160), "page": r.get::<_, Option<i64>>(2)?,
                "quote": r.get::<_, Option<String>>(3)?.map(|q| s(&q, 240)), "note": r.get::<_, Option<String>>(4)?.map(|n| s(&n, 160))}))
        })
    {
        evidence = rows.flatten().collect();
    }
    let mut tickets = Vec::new();
    if kind != "evidence"
        && let Ok(mut stmt) = conn.prepare(
            "SELECT seq,title,status,kind,due FROM ticket WHERE project_id = ?1 AND (title LIKE ?2 ESCAPE '\\' OR body LIKE ?2 ESCAPE '\\') ORDER BY seq DESC LIMIT ?3",
        )
        && let Ok(rows) = stmt.query_map(params![project, pattern, limit as i64], |r| {
            Ok(json!({"id": format!("T-{}", r.get::<_, i64>(0)?), "title": s(&r.get::<_, String>(1)?, 160), "status": r.get::<_, String>(2)?, "kind": r.get::<_, String>(3)?, "due": r.get::<_, Option<String>>(4)?}))
        })
    {
        tickets = rows.flatten().collect();
    }
    json!({"projectId": project, "query": s(&query, 200), "evidence": evidence, "tickets": tickets})
}

fn evidence_list(conn: &Connection, chat_id: &str, args: EvidenceArgs) -> Value {
    let (project, bound_ticket) = match resolve(conn, chat_id, args.project_id.as_deref()) {
        Ok(found) => found,
        Err(e) => return e,
    };
    let limit = args.limit.unwrap_or(12).clamp(1, 20);
    if let Some(claim) = &args.claim_id {
        let known = conn.query_row("SELECT 1 FROM claim WHERE id = ?1 AND project_id = ?2", params![claim, project], |_| Ok(())).optional().ok().flatten().is_some();
        if !known {
            return fail("claim_not_found", "Use a claim id from project_overview.");
        }
    }
    let ids = match args.ticket_id.as_deref() {
        Some(reference) => {
            let Some(seq) = project_tickets::parse_ticket_ref(reference) else { return fail("invalid_ticket", "Use an id like T-5.") };
            match project_tickets::tickets(conn, &project, Some(seq)).ok().and_then(|mut t| t.pop()) {
                Some(ticket) => Some(ticket.evidence_ids),
                None => return fail("ticket_not_found", "No ticket has this id in the project."),
            }
        }
        None => None,
    };
    let _ = bound_ticket;
    let list = evidence_rows(conn, &project, ids.as_deref(), args.claim_id.as_deref(), limit);
    json!({"projectId": project, "count": list.len(), "evidence": list})
}

fn ticket_get(conn: &Connection, chat_id: &str, args: TicketArgs) -> Value {
    let (project, _) = match resolve(conn, chat_id, args.project_id.as_deref()) {
        Ok(found) => found,
        Err(e) => return e,
    };
    let Some(seq) = project_tickets::parse_ticket_ref(&args.ticket_id) else {
        return fail("invalid_ticket", "Use an id like T-5.");
    };
    let Some(ticket) = project_tickets::tickets(conn, &project, Some(seq)).ok().and_then(|mut t| t.pop()) else {
        return fail("ticket_not_found", "No ticket has this id in the project. Use project_overview or project_search to find ids.");
    };
    let evidence = evidence_rows(conn, &project, Some(&ticket.evidence_ids), None, 20);
    let activity: Vec<Value> = project_tickets::activity(conn, &project, None, 60)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a["ticketId"] == json!(ticket.id))
        .take(6)
        .collect();
    json!({"projectId": project, "ticket": ticket_json(&ticket, true), "chats": ticket.chat_ids, "evidence": evidence, "recentActivity": activity})
}

fn note_brief(n: &project_notes::Note, needle: Option<&str>) -> Value {
    let body = n.body.to_lowercase();
    let at = needle.and_then(|w| body.find(w)).map(|byte| body[..byte].chars().count().saturating_sub(40)).unwrap_or(0);
    json!({
        "id": n.id, "kind": n.kind, "decisionNo": n.no, "title": s(&n.title, 160), "status": n.status, "answer": n.answer.as_deref().map(|a| s(a, 300)), "supersededBy": n.superseded_by, "date": n.date, "ticketId": n.ticket_id,
        "snippet": s(&n.body.chars().skip(at).collect::<String>(), 240),
        "links": n.links.iter().take(10).map(|l| json!({"kind": l.kind, "ref": l.reference})).collect::<Vec<_>>(),
    })
}

fn note_search(conn: &Connection, chat_id: &str, args: NoteSearch) -> Value {
    let (project, _) = match resolve(conn, chat_id, args.project_id.as_deref()) {
        Ok(found) => found,
        Err(e) => return e,
    };
    if let Some(kind) = &args.kind
        && !project_notes::KINDS.contains(&kind.as_str())
    {
        return fail("invalid_kind", "kind is idea, question or decision.");
    }
    let needle = args.query.as_deref().map(str::trim).filter(|q| !q.is_empty()).map(str::to_lowercase);
    if needle.as_ref().is_some_and(|q| q.chars().count() > 200) {
        return fail("invalid_query", "Give at most 200 characters.");
    }
    let limit = args.limit.unwrap_or(8).clamp(1, 12);
    let mut list: Vec<project_notes::Note> = project_notes::notes(conn, &project, None).unwrap_or_default();
    list.retain(|n| {
        args.kind.as_deref().is_none_or(|k| n.kind == k)
            && args.status.as_deref().is_none_or(|st| n.status == st)
            && needle.as_ref().is_none_or(|w| n.title.to_lowercase().contains(w.as_str()) || n.body.to_lowercase().contains(w.as_str()))
    });
    let total = list.len();
    let items: Vec<Value> = list.iter().take(limit).map(|n| note_brief(n, needle.as_deref())).collect();
    json!({"projectId": project, "total": total, "notes": items})
}

fn note_get(conn: &Connection, chat_id: &str, args: NoteArgs) -> Value {
    let (project, _) = match resolve(conn, chat_id, args.project_id.as_deref()) {
        Ok(found) => found,
        Err(e) => return e,
    };
    let Some(seq) = project_notes::parse_note_ref(&args.note_id) else {
        return fail("invalid_note", "Use an id like N-4.");
    };
    let Some(note) = project_notes::notes(conn, &project, Some(seq)).ok().and_then(|mut n| n.pop()) else {
        return fail("note_not_found", "No note has this id in the project. Use note_search to find ids.");
    };
    let mut resolved = Vec::new();
    for link in note.links.iter().take(20) {
        let item = match link.kind.as_str() {
            "evidence" => evidence_rows(conn, &project, Some(std::slice::from_ref(&link.reference)), None, 1).pop(),
            "ticket" => project_tickets::parse_ticket_ref(&link.reference)
                .and_then(|n| project_tickets::tickets(conn, &project, Some(n)).ok())
                .and_then(|mut t| t.pop())
                .map(|t| json!({"id": t.id, "title": s(&t.title, 160), "status": t.status, "due": t.due})),
            "claim" => conn
                .query_row("SELECT title FROM claim WHERE id = ?1 AND project_id = ?2", params![link.reference, project], |r| r.get::<_, String>(0))
                .optional()
                .ok()
                .flatten()
                .map(|t| json!({"id": link.reference, "title": s(&t, 200)})),
            "note" => project_notes::parse_note_ref(&link.reference)
                .and_then(|n| project_notes::notes(conn, &project, Some(n)).ok())
                .and_then(|mut n| n.pop())
                .map(|n| json!({"id": n.id, "kind": n.kind, "title": s(&n.title, 160)})),
            _ => Some(json!({"id": link.reference})),
        };
        resolved.push(json!({"kind": link.kind, "target": item}));
    }
    json!({
        "projectId": project,
        "note": {"id": note.id, "kind": note.kind, "decisionNo": note.no, "answer": note.answer.as_deref().map(|a| s(a, 300)), "supersededBy": note.superseded_by, "title": s(&note.title, 200), "body": s(&note.body, 6000), "status": note.status, "date": note.date, "ticketId": note.ticket_id, "updatedAt": note.updated_at},
        "links": resolved,
    })
}

fn calendar_list(conn: &Connection, chat_id: &str, args: CalendarArgs) -> Value {
    let (project, _) = match resolve(conn, chat_id, args.project_id.as_deref()) {
        Ok(found) => found,
        Err(e) => return e,
    };
    let (Some(a), Some(b)) = (project_tickets::day_number(&args.from), project_tickets::day_number(&args.to)) else {
        return fail("invalid_date", "Use YYYY-MM-DD dates between 2000 and 2100.");
    };
    if b < a || b - a > 62 {
        return fail("invalid_range", "from must not be after to, and the range is at most 62 days.");
    }
    let tickets: Vec<Value> = project_tickets::tickets(conn, &project, None)
        .unwrap_or_default()
        .iter()
        .filter(|t| t.due.as_deref().is_some_and(|d| d >= args.from.as_str() && d <= args.to.as_str()))
        .map(|t| ticket_json(t, false))
        .collect();
    let sprints: Vec<Value> = project_tickets::sprints(conn, &project)
        .unwrap_or_default()
        .into_iter()
        .filter(|sp| sp.start <= args.to && sp.end >= args.from)
        .map(|sp| json!({"id": sp.id, "name": s(&sp.name, 80), "goal": s(&sp.goal, 200), "start": sp.start, "end": sp.end, "closed": sp.closed_at.is_some()}))
        .collect();
    let deadlines: Vec<Value> = project_tickets::deadlines(conn, &project)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.at.get(..10).is_some_and(|day| day >= args.from.as_str() && day <= args.to.as_str()))
        .map(|d| json!({"id": d.id, "name": s(&d.name, 120), "at": d.at, "tz": d.tz}))
        .collect();
    json!({"projectId": project, "from": args.from, "to": args.to, "ticketsDue": tickets, "sprints": sprints, "deadlines": deadlines})
}

/// Runs one project tool. Always returns a JSON value; failures are `{"error": ..}` results.
pub(crate) fn execute(dir: Option<&Path>, chat_id: &str, name: &str, arguments: &str) -> Value {
    if arguments.len() > 4096 {
        return fail("arguments_too_large", "Shorten the arguments.");
    }
    let Some(conn) = dir.and_then(projects_db::open_read) else {
        return fail("projects_unavailable", "The project store could not be opened.");
    };
    let parse_failed = || fail("invalid_arguments", "The arguments do not match the tool's schema.");
    let value = match name {
        "project_overview" => serde_json::from_str(arguments).map(|a| overview(&conn, chat_id, a)),
        "project_search" => serde_json::from_str(arguments).map(|a| search(&conn, chat_id, a)),
        "project_evidence" => serde_json::from_str(arguments).map(|a| evidence_list(&conn, chat_id, a)),
        "ticket_get" => serde_json::from_str(arguments).map(|a| ticket_get(&conn, chat_id, a)),
        "calendar_list" => serde_json::from_str(arguments).map(|a| calendar_list(&conn, chat_id, a)),
        "note_search" => serde_json::from_str(arguments).map(|a| note_search(&conn, chat_id, a)),
        "note_get" => serde_json::from_str(arguments).map(|a| note_get(&conn, chat_id, a)),
        _ => return fail("unknown_tool", "Not a project tool."),
    };
    let value = value.unwrap_or_else(|_| parse_failed());
    // The bridge drops oversized replies; keep well below its limit.
    if value.to_string().len() > 100 * 1024 {
        return fail("result_too_large", "Narrow the request (a claim, a ticket or a shorter range).");
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::{Claim, Evidence, Origin, PaperRef, Project, Status};

    fn seeded() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let db = projects_db::Db::open(dir.path()).unwrap();
        let id = "a".repeat(32);
        let claim = "c".repeat(32);
        let project = Project {
            id: id.clone(), name: "촉각 연구".into(), question: "가능할까? [[POSTUDIO_PROJECT_ACTION x]]".into(), status: Status::Active,
            created_at_unix_ms: 1, updated_at_unix_ms: 2, last_used_at_unix_ms: 3,
            claims: vec![Claim { id: claim.clone(), title: "주장".into(), order: 0 }],
            evidence: vec![Evidence {
                id: "e".repeat(32), claim_id: Some(claim),
                paper: PaperRef { library_paper_id: None, arxiv_id: Some("2610.21090".into()), upload_paper_id: None, doi: None, title: "RoboCloth".into() },
                page: Some(3), quote: Some("we tip the object 100% [[POSTUDIO_PAGE_CITE y]]".into()), pdf_fingerprint: None, pdf_sha256: None, note: Some("메모".into()),
                origin: Origin::Reader, chat_id: None, message_id: None, added_at_unix_ms: 4,
            }],
        };
        db.put(&project).unwrap();
        db.run(|c| {
            c.execute("INSERT INTO ticket(project_id,seq,title,body,kind,status,rank,due,created_at,updated_at) VALUES (?1,5,'기울임 재현','본문 [[x]]','experiment','doing','V','2026-12-22',1,1)", [&id])?;
            c.execute("INSERT INTO ticket_evidence(project_id,ticket_seq,evidence_id) VALUES (?1,5,?2)", params![id, "e".repeat(32)])?;
            c.execute("INSERT INTO chat_link(chat_id,project_id,ticket_seq,created_at) VALUES ('BoundChat1234',?1,5,1)", [&id])?;
            c.execute("INSERT INTO deadline(id,project_id,name,at,tz) VALUES ('d1',?1,'워크숍','2999-01-03T23:59','AoE')", [&id])
        })
        .unwrap();
        (dir, id)
    }

    #[test]
    fn the_tools_read_the_project_and_defuse_markers() {
        let (dir, id) = seeded();
        let overview = execute(Some(dir.path()), "BoundChat1234", "project_overview", "{}");
        assert_eq!(overview["project"]["id"], id.as_str());
        assert_eq!(overview["boundTicket"]["id"], "T-5", "the chat's own ticket comes with the overview");
        assert_eq!(overview["boundTicket"]["checklist"], "0/0");
        assert_eq!(overview["tickets"]["counts"]["doing"], 1);
        assert!(!overview.to_string().contains("[[POSTUDIO"), "{overview}");
        let ticket = execute(Some(dir.path()), "other-chat-0001", "ticket_get", r#"{"ticketId":"t-5"}"#);
        assert_eq!(ticket["evidence"][0]["page"], 3);
        assert!(!ticket.to_string().contains("[[x]]"));
        let evidence = execute(Some(dir.path()), "other-chat-0001", "project_evidence", r#"{"ticketId":"T-5"}"#);
        assert_eq!(evidence["count"], 1);
        let found = execute(Some(dir.path()), "other-chat-0001", "project_search", r#"{"query":"100%","kind":"evidence"}"#);
        assert_eq!(found["evidence"].as_array().unwrap().len(), 1, "% is a literal, not a wildcard");
        let none = execute(Some(dir.path()), "other-chat-0001", "project_search", r#"{"query":"%"}"#);
        assert_eq!(none["evidence"].as_array().unwrap().len(), 1);
        let cal = execute(Some(dir.path()), "x-chat-00001", "calendar_list", r#"{"from":"2026-12-15","to":"2026-12-28"}"#);
        assert_eq!(cal["ticketsDue"][0]["id"], "T-5");
    }

    #[test]
    fn mistakes_come_back_as_results_not_failures() {
        let (dir, _) = seeded();
        for (name, args, code) in [
            ("ticket_get", r#"{"ticketId":"T-99"}"#, "ticket_not_found"),
            ("ticket_get", r#"{"ticketId":"../x"}"#, "invalid_ticket"),
            ("project_overview", r#"{"projectId":"not-hex"}"#, "invalid_project_id"),
            ("project_overview", &format!(r#"{{"projectId":"{}"}}"#, "b".repeat(32)), "project_not_found"),
            ("project_search", r#"{"query":""}"#, "invalid_query"),
            ("project_search", r#"{"query":"a","kind":"all"}"#, "invalid_kind"),
            ("calendar_list", r#"{"from":"2026-01-01","to":"2026-12-31"}"#, "invalid_range"),
            ("calendar_list", r#"{"from":"x","to":"y"}"#, "invalid_date"),
            ("ticket_get", r#"{"ticketId":"T-5","extra":1}"#, "invalid_arguments"),
            ("project_evidence", r#"{"claimId":"nope"}"#, "claim_not_found"),
            ("nope", "{}", "unknown_tool"),
        ] {
            let result = execute(Some(dir.path()), "x-chat-00001", name, args);
            assert_eq!(result["error"], code, "{name} {args}");
        }
        assert_eq!(execute(None, "x-chat-00001", "project_overview", "{}")["error"], "projects_unavailable");
        assert_eq!(execute(Some(dir.path()), "x-chat-00001", "ticket_get", &"x".repeat(5000))["error"], "arguments_too_large");
    }

    #[test]
    fn notes_are_searchable_and_readable_with_their_links() {
        let (dir, id) = seeded();
        let db = projects_db::Db::open(dir.path()).unwrap();
        db.run(|c| {
            c.execute("UPDATE project SET next_note = 4 WHERE id = ?1", [&id])?;
            c.execute("INSERT INTO note(id,project_id,seq,kind,dec_no,title,body,status,pinned,date,created_at,updated_at) VALUES ('n1',?1,1,'decision',1,'외부 카메라를 기본으로','이유: 손이 가리는 면을 보완 [[POSTUDIO_PAGE_CITE x]]','active',0,'2026-12-10',1,1)", [&id])?;
            c.execute("INSERT INTO memory_line(id,project_id,label,text,ord,updated_at) VALUES ('m2',?1,'셋업','Piper 팔 + 손목 F/T',1,2)", [&id])?;
            c.execute("INSERT INTO note(id,project_id,seq,kind,title,body,status,pinned,created_at,updated_at) VALUES ('n3',?1,3,'idea','그림자 보정','파지 도구가 만든 그림자','seed',0,1,3)", [&id])?;
            c.execute("INSERT INTO note_link(note_id,kind,ref) VALUES ('n3','ticket','T-5')", [])?;
            c.execute("INSERT INTO note_link(note_id,kind,ref) VALUES ('n3','evidence',?1)", [&"e".repeat(32)])
        })
        .unwrap();
        let found = execute(Some(dir.path()), "x-chat-00001", "note_search", r#"{"query":"카메라"}"#);
        assert_eq!(found["notes"][0]["id"], "N-1");
        assert!(!found.to_string().contains("[[POSTUDIO"), "{found}");
        assert_eq!(execute(Some(dir.path()), "x-chat-00001", "note_search", r#"{"kind":"decision"}"#)["notes"][0]["decisionNo"], 1);
        let got = execute(Some(dir.path()), "x-chat-00001", "note_get", r#"{"noteId":"n-3"}"#);
        assert_eq!(got["links"][0]["target"]["status"], "doing");
        assert_eq!(got["links"][1]["target"]["page"], 3);
        let overview = execute(Some(dir.path()), "x-chat-00001", "project_overview", "{}");
        assert_eq!(overview["notes"]["counts"]["decision"], 1);
        assert_eq!(overview["memory"][0]["label"], "셋업");
        for (name, args, code) in [("note_get", r#"{"noteId":"N-99"}"#, "note_not_found"), ("note_get", r#"{"noteId":"x"}"#, "invalid_note"), ("note_search", r#"{"kind":"memory"}"#, "invalid_kind")] {
            assert_eq!(execute(Some(dir.path()), "x-chat-00001", name, args)["error"], code);
        }
    }

    #[test]
    fn the_read_connection_cannot_write() {
        let (dir, _) = seeded();
        let conn = projects_db::open_read(dir.path()).unwrap();
        assert!(conn.execute("DELETE FROM project", []).is_err());
    }
}
