//! Project change proposals made in chat. The model cannot change a project: it may only write
//! `[[POSTUDIO_PROJECT_ACTION {json}]]` lines, which are validated here and turned into
//! `[[POSTUDIO_PROJECT_PROPOSAL_V1 {json}]]` receipts. The browser shows each receipt as an approval
//! card and applies it, through the owner-guarded project API, only after the owner confirms.
//! Receipts the model writes itself are always dropped.
use serde::{Deserialize, Serialize};

pub(super) const PROPOSAL: &str = "[[POSTUDIO_PROJECT_ACTION ";
const RECEIPT: &str = "[[POSTUDIO_PROJECT_PROPOSAL_V1 ";
const MAX_PROPOSALS: usize = 8;
const MAX_PAPERS: usize = 12;
const MAX_IDS: usize = 50;
const MAX_LINE: usize = 8 * 1024;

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
    }
}
fn ids_ok(ids: &[String]) -> bool {
    (1..=MAX_IDS).contains(&ids.len()) && ids.iter().all(|id| hex32(id))
}

/// Replaces proposal lines with receipts. With `enabled == false` (no project context was given to
/// the model) every proposal and receipt line is simply removed.
pub(super) fn validate(answer: &str, enabled: bool) -> String {
    let mut lines = Vec::new();
    let mut proposals: Vec<Action> = Vec::new();
    let mut skipped = 0usize;
    for line in answer.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(RECEIPT) {
            continue;
        }
        let Some(raw) = trimmed.strip_prefix(PROPOSAL) else {
            lines.push(line);
            continue;
        };
        if !enabled {
            continue;
        }
        let action = raw
            .strip_suffix("]]")
            .filter(|json| json.len() <= MAX_LINE)
            .and_then(|json| serde_json::from_str::<Action>(json).ok())
            .filter(valid);
        match action {
            Some(action) if proposals.len() < MAX_PROPOSALS => proposals.push(action),
            _ => skipped += 1,
        }
    }
    let mut result = lines.join("\n");
    if skipped > 0 {
        result.push_str(&format!("\n\n(프로젝트 변경 제안 {skipped}건은 형식이 맞지 않아 제외했어요.)"));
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
}
