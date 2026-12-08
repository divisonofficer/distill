//! Specs only: read-only tools over the owner's research projects (tickets, schedule, evidence).
//! Offered only for owner-validated local chats that already received the project context. The
//! node runs them on the local library bridge against a read-only database connection; the model
//! chooses ids and filters, never paths. These tools cannot change anything: changes are proposed
//! with `[[POSTUDIO_PROJECT_ACTION ...]]` lines and applied only after the owner approves them.
use distill_sampling_types::ToolSpec;
use serde_json::json;

pub(super) const NAMES: [&str; 7] = ["project_overview", "project_search", "project_evidence", "ticket_get", "calendar_list", "note_search", "note_get"];

pub(super) fn label(name: &str) -> Option<&'static str> {
    Some(match name {
        "project_overview" => "프로젝트 개요 읽기",
        "project_search" => "프로젝트 검색",
        "project_evidence" => "프로젝트 근거 읽기",
        "ticket_get" => "티켓 읽기",
        "calendar_list" => "일정 읽기",
        "note_search" => "프로젝트 노트 검색",
        "note_get" => "프로젝트 노트 읽기",
        _ => return None,
    })
}

pub(super) fn specs() -> Vec<ToolSpec> {
    let project_id = json!({"type":"string","pattern":"^[0-9a-f]{32}$","description":"Project id from the project context or project_overview. Omit to use the project bound to this chat, or the most recently used one."});
    vec![
        ToolSpec {
            name: "project_overview".into(),
            description: Some("Read the owner's research project: question, claims with evidence counts, ticket counts by status, open tickets, current sprint, upcoming deadlines, recent activity, and the ticket this chat is bound to (if any). Start here when the owner asks about their project, plans, progress or what to do next. Read-only.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"properties":{"projectId":project_id}}),
        },
        ToolSpec {
            name: "project_search".into(),
            description: Some("Search the project's evidence (quotes, notes, paper titles) and tickets (titles, descriptions) by words. Returns ids you can pass to ticket_get or use in proposals. Read-only.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"required":["query"],"properties":{
                "query":{"type":"string","minLength":1,"maxLength":200},
                "kind":{"type":"string","enum":["any","evidence","ticket"],"default":"any"},
                "limit":{"type":"integer","minimum":1,"maximum":12,"default":8},
                "projectId":project_id
            }}),
        },
        ToolSpec {
            name: "project_evidence".into(),
            description: Some("List the evidence (saved quotes with paper, page and note) of the project, optionally only one claim's or one ticket's. Use it to ground an answer in what the owner already collected; quote it with its paper and page. Read-only.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"properties":{
                "claimId":{"type":"string","maxLength":64},"ticketId":{"type":"string","maxLength":16,"description":"Like T-5."},
                "limit":{"type":"integer","minimum":1,"maximum":20,"default":12},"projectId":project_id
            }}),
        },
        ToolSpec {
            name: "ticket_get".into(),
            description: Some("Read one ticket: title, kind, status, due date, sprint, description, checklist, its linked evidence (quotes with paper and page), linked chats and recent activity. Accepts an id like T-5. Read-only.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"required":["ticketId"],"properties":{"ticketId":{"type":"string","maxLength":16},"projectId":project_id}}),
        },
        ToolSpec {
            name: "note_search".into(),
            description: Some("Search the project's notes: ideas, open questions and recorded decisions (with their reasons; superseded ones are marked). Filter by kind or status, or search by words in the title and text. Use it when the owner asks why something was decided, what ideas exist, or what is still open. Cite results by number, like “결정 #3 (12/10)”. Read-only.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"properties":{
                "query":{"type":"string","maxLength":200},"kind":{"type":"string","enum":["idea","question","decision"]},
                "status":{"type":"string","maxLength":16},"limit":{"type":"integer","minimum":1,"maximum":12,"default":8},"projectId":project_id
            }}),
        },
        ToolSpec {
            name: "note_get".into(),
            description: Some("Read one note in full with what it links to (evidence quotes, tickets with their status, claims, other notes). Accepts an id like N-4. Read-only.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"required":["noteId"],"properties":{"noteId":{"type":"string","maxLength":16},"projectId":project_id}}),
        },
        ToolSpec {
            name: "calendar_list".into(),
            description: Some("List what is scheduled between two dates (YYYY-MM-DD, at most 62 days): ticket due dates, sprints and project deadlines. Read-only.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"required":["from","to"],"properties":{
                "from":{"type":"string","pattern":"^\\d{4}-\\d{2}-\\d{2}$"},"to":{"type":"string","pattern":"^\\d{4}-\\d{2}-\\d{2}$"},"projectId":project_id
            }}),
        },
    ]
}
