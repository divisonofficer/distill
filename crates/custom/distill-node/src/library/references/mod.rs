//! Read-only, local reference lookup. The caller must authorize access to this LibraryStore.
//! This module neither extracts PDF references nor persists reference relationships.
use super::{LibraryStore, PaperSummary, normalize_arxiv_id, normalize_doi};
use serde::{Deserialize, Serialize};

/// Caller-provided extraction/selection, scoped to an exact source PDF version.
/// Raw text and anchors remain local and are never an external search query.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReferenceOccurrence {
    pub source_paper_version_id: String,
    pub citation_key: String,
    pub raw_text: String,
    pub page_index: Option<u32>,
    pub title: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    pub year: Option<String>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionStatus {
    Found,
    NotFound,
    Ambiguous,
    Unavailable,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchEvidence {
    ExactDoi,
    ExactArxiv,
    PossibleMetadata,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceCandidate {
    pub paper: PaperSummary,
    pub evidence: Vec<MatchEvidence>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceResolution {
    pub status: ResolutionStatus,
    /// Set only for a unique, consistent identifier match; metadata never verifies identity.
    pub target_paper_id: Option<String>,
    pub candidates: Vec<ReferenceCandidate>,
    /// Stable, non-private explanation, not a storage error or filesystem path.
    pub reason: String,
    pub candidates_truncated: bool,
}
fn response(status: ResolutionStatus, reason: &str) -> ReferenceResolution {
    ReferenceResolution {
        status,
        target_paper_id: None,
        candidates: vec![],
        reason: reason.into(),
        candidates_truncated: false,
    }
}
fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn valid_text(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= max
        && !s.chars().any(|c| c.is_control() && !c.is_whitespace())
}

/// Performs no network, model calls, chat sends, activity recording or store mutations.
/// Invalid extraction is unavailable (not evidence that the paper is absent).
/// A bounded full scan avoids mistaking substring search or a truncated first page for exact IDs.
pub fn resolve_reference(
    store: &LibraryStore,
    reference: &ReferenceOccurrence,
) -> ReferenceResolution {
    use ResolutionStatus::*;
    if !valid_text(&reference.source_paper_version_id, 512)
        || !valid_text(&reference.citation_key, 512)
        || reference.raw_text.len() > 16384
        || reference
            .title
            .as_ref()
            .is_some_and(|s| !valid_text(s, 4096))
        || reference.authors.len() > 200
        || reference.authors.iter().any(|s| !valid_text(s, 512))
        || reference
            .year
            .as_ref()
            .is_some_and(|s| s.len() != 4 || !s.bytes().all(|b| b.is_ascii_digit()))
    {
        return response(Unavailable, "invalid_reference");
    }
    let doi = match reference.doi.as_deref().map(normalize_doi).transpose() {
        Ok(v) => v,
        Err(_) => return response(Unavailable, "invalid_identifier"),
    };
    let arxiv = match reference
        .arxiv_id
        .as_deref()
        .map(normalize_arxiv_id)
        .transpose()
    {
        Ok(v) => v,
        Err(_) => return response(Unavailable, "invalid_identifier"),
    };
    let title = reference.title.as_deref().map(normalized);
    if doi.is_none()
        && arxiv.is_none()
        && title.is_none()
        && (reference.authors.is_empty() || reference.year.is_none())
    {
        return response(Unavailable, "insufficient_metadata");
    }
    if title.is_none() && (reference.authors.is_empty() || reference.year.is_none()) {
        let Ok((doi_paper, arxiv_paper)) =
            store.exact_reference_aliases(doi.as_deref(), arxiv.as_deref())
        else {
            return response(Unavailable, "library_unavailable");
        };
        let mut candidates: Vec<ReferenceCandidate> = Vec::new();
        for (paper, evidence) in [
            (doi_paper, MatchEvidence::ExactDoi),
            (arxiv_paper, MatchEvidence::ExactArxiv),
        ] {
            if let Some(paper) = paper {
                if let Some(existing) = candidates
                    .iter_mut()
                    .find(|item| item.paper.paper_id == paper.paper_id)
                {
                    existing.evidence.push(evidence);
                } else {
                    candidates.push(ReferenceCandidate {
                        paper,
                        evidence: vec![evidence],
                    });
                }
            }
        }
        if candidates.is_empty() {
            return response(NotFound, "no_local_match");
        }
        let expected = usize::from(doi.is_some()) + usize::from(arxiv.is_some());
        let verified = candidates.len() == 1 && candidates[0].evidence.len() == expected;
        return ReferenceResolution {
            status: if verified { Found } else { Ambiguous },
            target_paper_id: verified.then(|| candidates[0].paper.paper_id.clone()),
            candidates,
            reason: if verified {
                "verified_identifier"
            } else {
                "confirmation_required"
            }
            .into(),
            candidates_truncated: false,
        };
    }
    let mut exact = Vec::new();
    let mut possible = Vec::new();
    let mut cursor = None;
    // Metadata suggestions still use a bounded scan; exact-only lookups above never page.
    for page_index in 0..200 {
        let page = match store.list("", false, 50, cursor.as_deref()) {
            Ok(page) => page,
            Err(_) => return response(Unavailable, "library_unavailable"),
        };
        for paper in page.papers {
            let mut evidence = vec![];
            let doi_match = doi
                .as_ref()
                .is_some_and(|id| paper.doi.as_ref() == Some(id));
            let arxiv_match = arxiv
                .as_ref()
                .is_some_and(|id| paper.arxiv_id.as_ref() == Some(id));
            if doi_match {
                evidence.push(MatchEvidence::ExactDoi);
            }
            if arxiv_match {
                evidence.push(MatchEvidence::ExactArxiv);
            }
            let consistent = (doi.is_none() || doi_match) && (arxiv.is_none() || arxiv_match);
            let metadata_match = title.as_ref().map_or_else(
                || {
                    reference.year.as_ref().is_some_and(|y| {
                        paper
                            .published_at
                            .as_ref()
                            .is_some_and(|date| date.starts_with(y))
                    }) && reference.authors.iter().any(|author| {
                        paper
                            .authors
                            .iter()
                            .any(|a| normalized(a) == normalized(author))
                    })
                },
                |t| normalized(&paper.title).contains(t),
            );
            if !evidence.is_empty() {
                let candidate = ReferenceCandidate { paper, evidence };
                if consistent {
                    exact.push(candidate);
                } else {
                    possible.push(candidate);
                }
            } else if metadata_match {
                possible.push(ReferenceCandidate {
                    paper,
                    evidence: vec![MatchEvidence::PossibleMetadata],
                });
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
        if page_index == 199 {
            return response(Unavailable, "lookup_limit_exceeded");
        }
    }
    if exact.len() == 1 {
        let candidate = exact.remove(0);
        return ReferenceResolution {
            status: Found,
            target_paper_id: Some(candidate.paper.paper_id.clone()),
            candidates: vec![candidate],
            reason: "verified_identifier".into(),
            candidates_truncated: false,
        };
    }
    exact.extend(possible);
    if exact.is_empty() {
        return response(NotFound, "no_local_match");
    }
    let truncated = exact.len() > 10;
    exact.truncate(10);
    ReferenceResolution {
        status: Ambiguous,
        target_paper_id: None,
        candidates: exact,
        reason: "confirmation_required".into(),
        candidates_truncated: truncated,
    }
}
