//! Project change proposals made in chat. The model cannot change a project: it may only write
//! `[[POSTUDIO_PROJECT_ACTION {json}]]` lines, which are validated here and turned into
//! `[[POSTUDIO_PROJECT_PROPOSAL_V1 {json}]]` receipts. The browser shows each receipt as an approval
//! card and applies it, through the owner-guarded project API, only after the owner confirms.
//! Receipts the model writes itself are always dropped.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(super) const PROPOSAL: &str = "[[POSTUDIO_PROJECT_ACTION ";
const RECEIPT: &str = "[[POSTUDIO_PROJECT_PROPOSAL_V1 ";
const MAX_PROPOSALS: usize = 8;
const MAX_PAPERS: usize = 12;
const MAX_IDS: usize = 50;
// A ticket may carry a long description; 6000 characters of Korean text is up to ~18 KB.
const MAX_LINE: usize = 32 * 1024;
const MAX_TICKET_BODY: usize = 6000;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Paper {
    arxiv_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct NewProject {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    question: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Action {
    AddEvidence {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
        #[serde(default, rename = "newProject", skip_serializing_if = "Option::is_none")]
        new_project: Option<NewProject>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        claim: Option<String>,
        papers: Vec<Paper>,
    },
    MoveEvidence {
        project: String,
        evidence: Vec<String>,
        #[serde(default)]
        claim: Option<String>,
    },
    RemoveEvidence {
        project: String,
        evidence: Vec<String>,
    },
    /// A new ticket (title, and optionally a long description, checklist and linked evidence).
    CreateTicket {
        project: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        claim: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checklist: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        evidence: Option<Vec<String>>,
    },
    /// Changes text fields of one ticket; an empty `due` clears the date.
    UpdateTicket {
        project: String,
        ticket: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
    },
    MoveTicket {
        project: String,
        ticket: String,
        status: String,
    },
    /// An idea, open question, decision or pinned memory fact kept in the project.
    CreateNote {
        project: String,
        kind: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<Vec<NoteLink>>,
    },
    /// One short fact for the project memory (setup, data, constraints, terms, people).
    AddMemory {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        text: String,
    },
    /// Corrects one memory line (the memory chat sees the line ids).
    UpdateMemory {
        project: String,
        line: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    RemoveMemory {
        project: String,
        line: String,
    },
    /// Edits an idea or question note (a decision is never edited).
    UpdateNote {
        project: String,
        note: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<String>,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
struct NoteLink {
    kind: String,
    #[serde(rename = "ref")]
    reference: String,
}

fn hex32(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
fn text_ok(value: &str, max: usize) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && trimmed.chars().count() <= max && !trimmed.chars().any(|c| c.is_control() && c != '\n')
}
/// New-style arXiv ID with an optional version, e.g. `2610.21090` or `2607.09329v1`.
fn arxiv_ok(id: &str) -> bool {
    let (main, version) = match id.split_once('v') {
        Some((main, version)) => (main, Some(version)),
        None => (id, None),
    };
    if version.is_some_and(|v| v.is_empty() || v.len() > 3 || !v.bytes().all(|b| b.is_ascii_digit()) || v.starts_with('0')) {
        return false;
    }
    let bytes = main.as_bytes();
    (main.len() == 9 || main.len() == 10)
        && bytes[4] == b'.'
        && bytes.iter().enumerate().all(|(i, b)| i == 4 || b.is_ascii_digit())
        && matches!(&main[2..4], "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12")
}

fn valid(action: &Action) -> bool {
    match action {
        Action::AddEvidence { project, new_project, claim, papers } => {
            let target = match (project, new_project) {
                (Some(id), None) => hex32(id),
                (None, Some(np)) => text_ok(&np.name, 120) && np.question.as_deref().is_none_or(|q| text_ok(q, 500)),
                _ => false,
            };
            target
                && claim.as_deref().is_none_or(|c| text_ok(c, 200))
                && (1..=MAX_PAPERS).contains(&papers.len())
                && papers.iter().all(|p| {
                    arxiv_ok(&p.arxiv_id)
                        && p.title.as_deref().is_none_or(|t| text_ok(t, 500))
                        && p.page.is_none_or(|n| (1..=100_000).contains(&n))
                        && p.quote.as_deref().is_none_or(|q| text_ok(q, 1000))
                        && p.note.as_deref().is_none_or(|n| text_ok(n, 500))
                })
        }
        Action::MoveEvidence { project, evidence, claim } => {
            hex32(project) && ids_ok(evidence) && claim.as_deref().is_none_or(|c| text_ok(c, 200))
        }
        Action::RemoveEvidence { project, evidence } => hex32(project) && ids_ok(evidence),
        Action::CreateTicket { project, title, kind, status, due, claim, body, checklist, evidence } => {
            hex32(project)
                && text_ok(title, 200)
                && kind.as_deref().is_none_or(kind_ok)
                && status.as_deref().is_none_or(status_ok)
                && due.as_deref().is_none_or(|d| date_shape(d))
                && claim.as_deref().is_none_or(|c| text_ok(c, 200))
                && body.as_deref().is_none_or(|b| text_ok(b, MAX_TICKET_BODY))
                && checklist.as_ref().is_none_or(|items| items.len() <= 20 && items.iter().all(|i| text_ok(i, 200)))
                && evidence.as_ref().is_none_or(|ids| ids.len() <= 20 && ids.iter().all(|id| hex32(id)))
        }
        Action::UpdateTicket { project, ticket, title, kind, due, body } => {
            hex32(project)
                && ticket_ref_ok(ticket)
                && (title.is_some() || kind.is_some() || due.is_some() || body.is_some())
                && title.as_deref().is_none_or(|t| text_ok(t, 200))
                && kind.as_deref().is_none_or(kind_ok)
                && due.as_deref().is_none_or(|d| d.is_empty() || date_shape(d))
                && body.as_deref().is_none_or(|b| text_ok(b, MAX_TICKET_BODY))
        }
        Action::MoveTicket { project, ticket, status } => hex32(project) && ticket_ref_ok(ticket) && status_ok(status),
        Action::CreateNote { project, kind, title, body, status, links } => {
            hex32(project)
                && note_status_ok(kind, status.as_deref().unwrap_or(note_default_status(kind)))
                && text_ok(title, 200)
                && body.as_deref().is_none_or(|b| text_ok(b, MAX_TICKET_BODY))
                && links.as_ref().is_none_or(|l| l.len() <= 10 && l.iter().all(note_link_ok))
        }
        Action::AddMemory { project, label, text } => {
            hex32(project) && text_ok(text, 200) && label.as_deref().is_none_or(|l| matches!(l, "셋업" | "데이터" | "제약" | "용어" | "사람" | "기타"))
        }
        Action::UpdateMemory { project, line, label, text } => {
            hex32(project)
                && hex32(line)
                && (label.is_some() || text.is_some())
                && text.as_deref().is_none_or(|t| text_ok(t, 200))
                && label.as_deref().is_none_or(|l| matches!(l, "셋업" | "데이터" | "제약" | "용어" | "사람" | "기타"))
        }
        Action::RemoveMemory { project, line } => hex32(project) && hex32(line),
        Action::UpdateNote { project, note, title, body, status } => {
            hex32(project)
                && note_ref_ok(note)
                && (title.is_some() || body.is_some() || status.is_some())
                && title.as_deref().is_none_or(|t| text_ok(t, 200))
                && body.as_deref().is_none_or(|b| text_ok(b, MAX_TICKET_BODY))
                && status.as_deref().is_none_or(|s| s.len() <= 16 && s.bytes().all(|b| b.is_ascii_lowercase()))
        }
    }
}
fn note_default_status(kind: &str) -> &'static str {
    match kind {
        "idea" => "seed",
        "question" => "open",
        _ => "active",
    }
}
fn note_status_ok(kind: &str, status: &str) -> bool {
    match kind {
        "idea" => matches!(status, "seed" | "review" | "adopted" | "parked" | "dropped"),
        "question" => matches!(status, "open" | "answered"),
        "decision" => status == "active",
        _ => false,
    }
}
fn note_ref_ok(value: &str) -> bool {
    value.strip_prefix("N-").is_some_and(|n| !n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0'))
}
fn note_link_ok(link: &NoteLink) -> bool {
    match link.kind.as_str() {
        "evidence" | "claim" => hex32(&link.reference),
        "ticket" => ticket_ref_ok(&link.reference),
        "note" => note_ref_ok(&link.reference),
        _ => false,
    }
}
/// Models are sloppy about details that do not matter: a tab in a sentence, a title a few characters
/// too long, an arXiv ID where an evidence id belongs. Those are repaired or dropped instead of
/// discarding the whole proposal; what the owner approves is still exactly what is shown.
fn tidy(text: &mut String, max: usize) {
    let cleaned: String = text.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    *text = cleaned.trim().chars().take(max).collect();
}
fn tidy_opt(text: &mut Option<String>, max: usize) {
    if let Some(value) = text {
        tidy(value, max);
        if value.is_empty() {
            *text = None;
        }
    }
}
fn normalize(action: &mut Action) {
    match action {
        Action::CreateNote { title, body, links, .. } => {
            tidy(title, 200);
            tidy_opt(body, MAX_TICKET_BODY);
            if let Some(list) = links {
                list.retain(note_link_ok);
                list.truncate(10);
                if list.is_empty() {
                    *links = None;
                }
            }
        }
        Action::UpdateNote { title, body, .. } => {
            tidy_opt(title, 200);
            tidy_opt(body, MAX_TICKET_BODY);
        }
        Action::AddMemory { text, .. } => tidy(text, 200),
        Action::UpdateMemory { text, .. } => tidy_opt(text, 200),
        Action::CreateTicket { title, claim, body, checklist, evidence, .. } => {
            tidy(title, 200);
            tidy_opt(claim, 200);
            tidy_opt(body, MAX_TICKET_BODY);
            if let Some(items) = checklist {
                for item in items.iter_mut() {
                    tidy(item, 200);
                }
                items.retain(|i| !i.is_empty());
                items.truncate(20);
                if items.is_empty() {
                    *checklist = None;
                }
            }
            if let Some(ids) = evidence {
                ids.retain(|id| hex32(id));
                ids.truncate(20);
                if ids.is_empty() {
                    *evidence = None;
                }
            }
        }
        Action::UpdateTicket { title, body, .. } => {
            tidy_opt(title, 200);
            tidy_opt(body, MAX_TICKET_BODY);
        }
        _ => {}
    }
}
fn kind_ok(kind: &str) -> bool {
    matches!(kind, "read" | "experiment" | "analysis" | "write")
}
fn status_ok(status: &str) -> bool {
    matches!(status, "todo" | "doing" | "review" | "done")
}
/// `T-12`; the browser and the server check that the ticket exists.
fn ticket_ref_ok(value: &str) -> bool {
    value.strip_prefix("T-").is_some_and(|n| !n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0'))
}
/// `YYYY-MM-DD` shape only; the project API checks that it is a real day.
fn date_shape(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}
fn ids_ok(ids: &[String]) -> bool {
    (1..=MAX_IDS).contains(&ids.len()) && ids.iter().all(|id| hex32(id))
}

/// `(id, name)` of every project the node described in the context, to resolve what the model wrote.
pub(super) fn known_projects(context: &str) -> Vec<(String, String)> {
    let unescape = |s: &str| s.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    context
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("<project id=\"")?;
            let (id, rest) = rest.split_once('"')?;
            let name = rest.split_once(" name=\"")?.1.split_once('"')?.0;
            hex32(id).then(|| (id.to_owned(), unescape(name)))
        })
        .collect()
}

/// Models write the owner's words, not enum names: 아이디어, 진행 중, the project's name instead of its id.
/// Map what is unambiguous; anything else is left for the strict check.
fn fix_value(value: &mut Value, known: &[(String, String)]) {
    let Some(obj) = value.as_object_mut() else { return };
    let op = obj.get("op").and_then(Value::as_str).unwrap_or_default().to_owned();
    if !op.is_empty() && !obj.contains_key("newProject") {
        let given = obj.get("project").and_then(Value::as_str).map(str::to_owned);
        let resolved = match &given {
            Some(p) if known.iter().any(|(id, _)| id == p) => None,
            Some(p) => known
                .iter()
                .find(|(_, name)| name.trim().to_lowercase() == p.trim().to_lowercase())
                .map(|(id, _)| id.clone())
                .or_else(|| (known.len() == 1).then(|| known[0].0.clone())),
            None => (known.len() == 1).then(|| known[0].0.clone()),
        };
        if let Some(id) = resolved {
            obj.insert("project".into(), Value::String(id));
        }
    }
    let map = |obj: &mut serde_json::Map<String, Value>, key: &str, table: &[(&str, &str)]| {
        if let Some(Value::String(v)) = obj.get(key) {
            let v = v.trim().to_lowercase();
            if let Some((_, to)) = table.iter().find(|(from, _)| *from == v) {
                obj.insert(key.into(), Value::String((*to).into()));
            }
        }
    };
    const NOTE_KIND: &[(&str, &str)] = &[("아이디어", "idea"), ("질문", "question"), ("결정", "decision")];
    const NOTE_STATUS: &[(&str, &str)] = &[("씨앗", "seed"), ("검토 중", "review"), ("검토중", "review"), ("채택", "adopted"), ("보류", "parked"), ("hold", "parked"), ("버림", "dropped"), ("열림", "open"), ("답 찾음", "answered"), ("답찾음", "answered"), ("유효", "active"), ("recorded", "active"), ("기록됨", "active")];
    const TICKET_KIND: &[(&str, &str)] = &[("읽기", "read"), ("실험", "experiment"), ("분석", "analysis"), ("집필", "write")];
    const TICKET_STATUS: &[(&str, &str)] = &[("할 일", "todo"), ("할일", "todo"), ("진행 중", "doing"), ("진행중", "doing"), ("검토", "review"), ("완료", "done")];
    match op.as_str() {
        "create_note" => {
            map(obj, "kind", NOTE_KIND);
            map(obj, "status", NOTE_STATUS);
        }
        "update_note" => map(obj, "status", NOTE_STATUS),
        "create_ticket" => {
            map(obj, "kind", TICKET_KIND);
            map(obj, "status", TICKET_STATUS);
        }
        "update_ticket" => map(obj, "kind", TICKET_KIND),
        "move_ticket" => map(obj, "status", TICKET_STATUS),
        _ => {}
    }
}

/// Turns line breaks (and tabs) that sit inside JSON strings into escapes; breaks between tokens stay.
fn escape_breaks_in_strings(json: &str) -> String {
    let mut out = String::with_capacity(json.len() + 16);
    let (mut in_string, mut escaped) = (false, false);
    for c in json.chars() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                '\n' => {
                    out.push_str("\\n");
                    continue;
                }
                '\r' => continue,
                '\t' => {
                    out.push_str("\\t");
                    continue;
                }
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
        }
        out.push(c);
    }
    out
}

/// One proposal's JSON (without the marker) → an action, or a short reason for the owner and for debugging.
fn parse_action(raw: &str, known: &[(String, String)]) -> Result<Action, String> {
    let body = raw.trim_end().strip_suffix("]]").ok_or("끝에 ]] 가 없어요")?;
    if body.len() > MAX_LINE {
        return Err("너무 길어요".into());
    }
    let short = |e: String| e.chars().take(120).collect::<String>();
    let mut value: Value = match serde_json::from_str(body) {
        Ok(value) => value,
        // A string with real line breaks inside is not JSON; read the breaks as \n.
        Err(first) => serde_json::from_str(&escape_breaks_in_strings(body)).map_err(|_| format!("JSON 오류: {}", short(first.to_string())))?,
    };
    fix_value(&mut value, known);
    let mut action = Action::deserialize(value).map_err(|e| format!("항목 오류: {}", short(e.to_string())))?;
    normalize(&mut action);
    if valid(&action) { Ok(action) } else { Err("값이 허용 범위를 벗어났어요 (프로젝트 id, 제목, 날짜, 종류를 확인)".into()) }
}

/// Replaces proposal lines with receipts. With `enabled == false` (no project context was given to
/// the model) every proposal and receipt line is simply removed.
pub(super) fn validate(answer: &str, enabled: bool) -> String {
    validate_with(answer, enabled, &[])
}

pub(super) fn validate_with(answer: &str, enabled: bool, known: &[(String, String)]) -> String {
    let all: Vec<&str> = answer.lines().collect();
    let mut lines = Vec::new();
    let mut proposals: Vec<Action> = Vec::new();
    let mut reasons: Vec<String> = Vec::new();
    let mut at = 0;
    while at < all.len() {
        let line = all[at];
        at += 1;
        let trimmed = line.trim();
        if trimmed.starts_with(RECEIPT) {
            continue;
        }
        let Some(first) = trimmed.strip_prefix(PROPOSAL) else {
            lines.push(line);
            continue;
        };
        if !enabled {
            continue;
        }
        // A proposal may run over several lines (a description with real line breaks): collect them
        // until one closes it. If none does, only the first line is the proposal.
        let mut raw = first.to_owned();
        let mut end = at;
        while !raw.trim_end().ends_with("]]") && end < all.len() && end - at < 200 && raw.len() <= MAX_LINE {
            let next = all[end].trim();
            if next.starts_with(PROPOSAL) || next.starts_with(RECEIPT) {
                break;
            }
            raw.push('\n');
            raw.push_str(all[end]);
            end += 1;
        }
        if raw.trim_end().ends_with("]]") {
            at = end;
        } else {
            raw = first.to_owned();
        }
        match parse_action(&raw, known) {
            Ok(action) if proposals.len() < MAX_PROPOSALS => proposals.push(action),
            Ok(_) => reasons.push("제안이 너무 많아요".into()),
            Err(reason) => reasons.push(reason),
        }
    }
    let mut result = lines.join("\n");
    if !reasons.is_empty() {
        result.push_str(&format!("\n\n(프로젝트 변경 제안 {}건은 형식이 맞지 않아 제외했어요 — {}.)", reasons.len(), reasons.iter().take(3).cloned().collect::<Vec<_>>().join("; ")));
    }
    for action in &proposals {
        if let Ok(json) = serde_json::to_string(action) {
            result.push_str(&format!("\n\n{RECEIPT}{json}]]"));
        }
    }
    result
}

/// The context text from the node is trusted data about the owner's projects, bounded here as well.
pub(crate) fn context_valid(prompt: &str) -> bool {
    !prompt.is_empty() && prompt.len() <= 24 * 1024 && !prompt.contains(RECEIPT)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "0123456789abcdef0123456789abcdef";
    fn line(json: &str) -> String {
        format!("{PROPOSAL}{json}]]")
    }

    #[test]
    fn a_valid_proposal_becomes_a_receipt_and_the_marker_is_hidden() {
        let json = format!(r#"{{"op":"add_evidence","project":"{P}","claim":"촉각","papers":[{{"arxivId":"2610.21090","title":"RoboCloth"}},{{"arxivId":"2607.09329v1","page":3,"quote":"a quote"}}]}}"#);
        let answer = format!("추가를 제안해요. 승인해 주세요.\n{}\n끝", line(&json));
        let out = validate(&answer, true);
        assert!(out.starts_with("추가를 제안해요. 승인해 주세요.\n끝"));
        assert!(!out.contains("POSTUDIO_PROJECT_ACTION"));
        let receipt = out.split(RECEIPT).nth(1).unwrap().strip_suffix("]]").unwrap();
        let back: Action = serde_json::from_str(receipt).unwrap();
        assert!(matches!(back, Action::AddEvidence { ref papers, .. } if papers.len() == 2));
    }

    #[test]
    fn bad_proposals_are_dropped_and_reported_never_passed_through() {
        for bad in [
            format!(r#"{{"op":"add_evidence","project":"{P}","papers":[{{"arxivId":"not-an-id"}}]}}"#),
            format!(r#"{{"op":"add_evidence","project":"{P}","papers":[]}}"#),
            r#"{"op":"add_evidence","project":"../x","papers":[{"arxivId":"2610.21090"}]}"#.to_string(),
            format!(r#"{{"op":"add_evidence","project":"{P}","newProject":{{"name":"x"}},"papers":[{{"arxivId":"2610.21090"}}]}}"#),
            format!(r#"{{"op":"add_evidence","papers":[{{"arxivId":"2610.21090"}}]}}"#),
            format!(r#"{{"op":"remove_evidence","project":"{P}","evidence":["zz"]}}"#),
            format!(r#"{{"op":"delete_project","project":"{P}"}}"#),
            format!(r#"{{"op":"move_evidence","project":"{P}","evidence":["{P}"],"claim":"{}"}}"#, "x".repeat(201)),
            "not json".to_string(),
        ] {
            let out = validate(&format!("답\n{}", line(&bad)), true);
            assert!(!out.contains(RECEIPT), "{bad}");
            assert!(out.contains("제외했어요"), "{bad}");
        }
    }

    #[test]
    fn move_remove_and_new_project_shapes_are_accepted() {
        let move_json = format!(r#"{{"op":"move_evidence","project":"{P}","evidence":["{P}"],"claim":null}}"#);
        let remove_json = format!(r#"{{"op":"remove_evidence","project":"{P}","evidence":["{P}"]}}"#);
        let new_json = r#"{"op":"add_evidence","newProject":{"name":"촉각 연구","question":"가능할까?"},"papers":[{"arxivId":"2610.21090"}]}"#;
        let out = validate(&format!("{}\n{}\n{}", line(&move_json), line(&remove_json), line(new_json)), true);
        assert_eq!(out.matches(RECEIPT).count(), 3);
    }

    #[test]
    fn forged_receipts_and_disabled_context_never_reach_the_page() {
        let forged = format!("{RECEIPT}{{\"op\":\"remove_evidence\",\"project\":\"{P}\",\"evidence\":[\"{P}\"]}}]]");
        assert_eq!(validate(&format!("답\n{forged}"), true), "답");
        let json = format!(r#"{{"op":"remove_evidence","project":"{P}","evidence":["{P}"]}}"#);
        let out = validate(&format!("답\n{}", line(&json)), false);
        assert_eq!(out, "답", "without project context a proposal is removed, not reported");
    }

    #[test]
    fn proposals_are_capped() {
        let json = format!(r#"{{"op":"remove_evidence","project":"{P}","evidence":["{P}"]}}"#);
        let many = (0..MAX_PROPOSALS + 3).map(|_| line(&json)).collect::<Vec<_>>().join("\n");
        let out = validate(&many, true);
        assert_eq!(out.matches(RECEIPT).count(), MAX_PROPOSALS);
        assert!(out.contains("3건은 형식이 맞지 않아"));
    }

    #[test]
    fn arxiv_ids_are_strict() {
        for ok in ["2610.21090", "2607.09329v1", "0704.0001"] {
            assert!(arxiv_ok(ok), "{ok}");
        }
        for bad in ["2613.00001", "2610-21090", "2610.21090v0", "2610.21090v", "hep-th/9901001", "2610.21090x", ""] {
            assert!(!arxiv_ok(bad), "{bad}");
        }
        assert!(context_valid("projects"));
        assert!(!context_valid(""));
        assert!(!context_valid(&"x".repeat(25 * 1024)));
    }

    #[test]
    fn ticket_proposals_are_validated_and_long_descriptions_fit() {
        let body = "아이디어 ".repeat(1000);
        let create = format!(r#"{{"op":"create_ticket","project":"{P}","title":"프로젝트 제안 완성","kind":"write","due":"2026-12-24","body":{},"checklist":["a","b"],"evidence":["{P}"]}}"#, serde_json::to_string(&body).unwrap());
        let update = format!(r#"{{"op":"update_ticket","project":"{P}","ticket":"T-5","due":""}}"#);
        let moved = format!(r#"{{"op":"move_ticket","project":"{P}","ticket":"T-5","status":"doing"}}"#);
        let out = validate(&format!("{}\n{}\n{}", line(&create), line(&update), line(&moved)), true);
        assert_eq!(out.matches(RECEIPT).count(), 3, "{out}");
        for bad in [
            format!(r#"{{"op":"create_ticket","project":"{P}","title":"x","kind":"bogus"}}"#),
            format!(r#"{{"op":"create_ticket","project":"{P}","title":"x","due":"22/12/2026"}}"#),
            format!(r#"{{"op":"create_ticket","project":"{P}","title":""}}"#),
            format!(r#"{{"op":"update_ticket","project":"{P}","ticket":"T-5"}}"#),
            format!(r#"{{"op":"update_ticket","project":"{P}","ticket":"5","title":"x"}}"#),
            format!(r#"{{"op":"move_ticket","project":"{P}","ticket":"T-5","status":"archived"}}"#),
            format!(r#"{{"op":"delete_ticket","project":"{P}","ticket":"T-5"}}"#),
        ] {
            let out = validate(&format!("답\n{}", line(&bad)), true);
            assert!(!out.contains(RECEIPT), "{bad}");
        }
    }

    #[test]
    fn note_proposals_are_validated() {
        let ok = format!(r#"{{"op":"create_note","project":"{P}","kind":"decision","title":"외부 카메라 기본","body":"이유","links":[{{"kind":"ticket","ref":"T-5"}},{{"kind":"evidence","ref":"{P}"}}]}}"#);
        let update = format!(r#"{{"op":"update_note","project":"{P}","note":"N-3","status":"review"}}"#);
        let memory = format!(r#"{{"op":"add_memory","project":"{P}","label":"셋업","text":"Piper 팔 + 손목 F/T"}}"#);
        let out = validate(&format!("{}\n{}\n{}", line(&ok), line(&update), line(&memory)), true);
        assert_eq!(out.matches(RECEIPT).count(), 3, "{out}");
        for bad in [
            format!(r#"{{"op":"create_note","project":"{P}","kind":"memory","title":"x"}}"#),
            format!(r#"{{"op":"add_memory","project":"{P}","text":""}}"#),
            format!(r#"{{"op":"add_memory","project":"{P}","label":"비밀","text":"x"}}"#),
            format!(r#"{{"op":"create_note","project":"{P}","kind":"decision","title":"x","status":"seed"}}"#),
            format!(r#"{{"op":"update_note","project":"{P}","note":"N-3"}}"#),
            format!(r#"{{"op":"update_note","project":"{P}","note":"3","title":"x"}}"#),
        ] {
            assert!(!validate(&format!("답\n{}", line(&bad)), true).contains(RECEIPT), "{bad}");
        }
    }

    #[test]
    fn small_mistakes_are_repaired_instead_of_dropping_the_proposal() {
        let body = "가".repeat(MAX_TICKET_BODY + 500);
        let json = format!(
            r#"{{"op":"create_note","project":"{P}","kind":"idea","title":"그림자\t보정 아이디어","body":{},"links":[{{"kind":"evidence","ref":"2607.09329"}},{{"kind":"ticket","ref":"T-5"}},{{"kind":"chat","ref":"x"}}]}}"#,
            serde_json::to_string(&body).unwrap()
        );
        let out = validate(&format!("답\n{}", line(&json)), true);
        let receipt = out.split(RECEIPT).nth(1).expect("the proposal survives").strip_suffix("]]").unwrap();
        let back: Action = serde_json::from_str(receipt).unwrap();
        let Action::CreateNote { title, body, links, .. } = back else { panic!("not a note") };
        assert_eq!(title, "그림자 보정 아이디어", "a tab becomes a space");
        assert_eq!(body.unwrap().chars().count(), MAX_TICKET_BODY, "an over-long body is cut, not refused");
        assert_eq!(links, Some(vec![NoteLink { kind: "ticket".into(), reference: "T-5".into() }]), "links that do not resolve are dropped");
        // A ticket's evidence list loses ids that are not evidence ids; an empty title is still refused.
        let ticket = format!(r#"{{"op":"create_ticket","project":"{P}","title":"t","evidence":["2607.09329","{P}"]}}"#);
        assert!(validate(&line(&ticket), true).contains(&format!("\"evidence\":[\"{P}\"]")));
        let empty = format!(r#"{{"op":"create_note","project":"{P}","kind":"idea","title":"  "}}"#);
        assert!(!validate(&line(&empty), true).contains(RECEIPT));
    }

    #[test]
    fn the_owners_words_names_and_line_breaks_are_understood() {
        let known = vec![(P.to_owned(), "Tactical inverse rendering".to_owned())];
        // Korean kind and status, the project's name instead of its id, and a description with real line breaks.
        let multi = "[[POSTUDIO_PROJECT_ACTION {\"op\":\"create_note\",\"project\":\"Tactical Inverse Rendering\",\"kind\":\"아이디어\",\"status\":\"검토 중\",\"title\":\"그림자 보정\",\n\"body\":\"첫 줄\n둘째 줄\"}]]\n다음 문단";
        let out = validate_with(&format!("답\n{multi}"), true, &known);
        assert_eq!(out.matches(RECEIPT).count(), 1, "{out}");
        assert!(out.starts_with("답\n다음 문단"), "the text after the proposal is kept: {out}");
        let receipt = out.split(RECEIPT).nth(1).unwrap().strip_suffix("]]").unwrap();
        assert!(receipt.contains(P) && receipt.contains("\"kind\":\"idea\"") && receipt.contains("\"status\":\"review\""), "{receipt}");
        // Only one project is known and none is named: that one is meant.
        let none = format!("[[POSTUDIO_PROJECT_ACTION {{\"op\":\"add_memory\",\"text\":\"Piper 팔\"}}]]");
        assert!(validate_with(&none, true, &known).contains(RECEIPT));
        assert!(!validate_with(&none, true, &[]).contains(RECEIPT), "with no known project it stays refused");
        // A refusal says why.
        let broken = validate_with("답\n[[POSTUDIO_PROJECT_ACTION {\"op\":\"create_note\",\"title\":}]]", true, &known);
        assert!(broken.contains("형식이 맞지 않아 제외했어요 — JSON 오류"), "{broken}");
        let missing = validate_with("[[POSTUDIO_PROJECT_ACTION {\"op\":\"create_note\",\"kind\":\"idea\"}]]", true, &known);
        assert!(missing.contains("항목 오류"), "{missing}");
        // A marker without a closing ]] drops only that line, not the answer after it.
        let open = validate_with("[[POSTUDIO_PROJECT_ACTION {\"op\":\"create_note\"\n본문 문장입니다", true, &known);
        assert!(open.contains("본문 문장입니다") && open.contains("끝에 ]] 가 없어요"), "{open}");
        assert_eq!(known_projects("x\n<project id=\"0123456789abcdef0123456789abcdef\" name=\"A &amp; B\" question=\"q\">"), vec![(P.to_owned(), "A & B".to_owned())]);
    }

    #[test]
    fn memory_edit_proposals_are_validated() {
        let update = format!(r#"{{"op":"update_memory","project":"{P}","line":"{P}","text":"Piper 팔 + 손목 F/T"}}"#);
        let remove = format!(r#"{{"op":"remove_memory","project":"{P}","line":"{P}"}}"#);
        assert_eq!(validate(&format!("{}\n{}", line(&update), line(&remove)), true).matches(RECEIPT).count(), 2);
        for bad in [
            format!(r#"{{"op":"update_memory","project":"{P}","line":"{P}"}}"#),
            format!(r#"{{"op":"update_memory","project":"{P}","line":"3","text":"x"}}"#),
            format!(r#"{{"op":"update_memory","project":"{P}","line":"{P}","label":"비밀"}}"#),
            format!(r#"{{"op":"remove_memory","project":"{P}","line":"nope"}}"#),
        ] {
            assert!(!validate(&format!("답\n{}", line(&bad)), true).contains(RECEIPT), "{bad}");
        }
    }
}
