//! Provider deltas remain provisional. Internal citation/figure markers are
//! revealed only by the saved response, after validation and placement.
pub(super) const SEPARATOR: &str = "\n\n[[POSTUDIO_LIVE_DRAFT]]\n\n";
const PREFIX: &str = "[[POSTUDIO_";
/// Shown in place of a page citation while it streams. The saved response replaces it, after
/// validation, with the real link at the same place, so the page does not reflow at the end.
pub(super) const PENDING_PAGE_LINK: &str = "\n[[POSTUDIO_PAGE_LINK_PENDING]]\n";
const PAGE_CITE: &str = "PAGE_CITE ";
const MAX_MARKER: usize = 512;

#[derive(Default)]
pub(super) struct VisibleDraft {
    carry: String,
    marker: bool,
    /// Text of the marker being skipped, after the `[[POSTUDIO_` prefix.
    body: String,
}
impl VisibleDraft {
    pub(super) fn push(&mut self, delta: &str) -> String {
        let mut input = std::mem::take(&mut self.carry);
        input.push_str(delta);
        let mut rest = input.as_str();
        let mut visible = String::new();
        loop {
            if self.marker {
                let close = rest.find("]]");
                let lf = rest.find('\n');
                let stop = match (close, lf) {
                    (Some(close), Some(lf)) if lf < close => Some(lf),
                    (Some(close), _) => Some(close + 2),
                    (None, lf) => lf,
                };
                let Some(end) = stop else {
                    if self.body.len() < MAX_MARKER {
                        self.body.push_str(rest);
                    }
                    if rest.ends_with(']') {
                        self.carry.push(']');
                    }
                    break;
                };
                // A marker that ended with `]]` (not a newline) is complete.
                let closed = close.is_some_and(|close| lf.is_none_or(|lf| close < lf));
                if self.body.len() < MAX_MARKER {
                    self.body.push_str(&rest[..end]);
                }
                if closed && self.body.starts_with(PAGE_CITE) {
                    visible.push_str(PENDING_PAGE_LINK);
                }
                self.body.clear();
                self.marker = false;
                rest = &rest[end..];
            } else if let Some(start) = rest.find(PREFIX) {
                visible.push_str(&rest[..start]);
                rest = &rest[start + PREFIX.len()..];
                self.marker = true;
                self.body.clear();
            } else {
                let keep = (1..PREFIX.len())
                    .rev()
                    .find(|&n| rest.ends_with(&PREFIX[..n]))
                    .unwrap_or(0);
                visible.push_str(&rest[..rest.len() - keep]);
                self.carry.push_str(&rest[rest.len() - keep..]);
                break;
            }
        }
        visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_hides_verification_tokens_even_when_they_span_chunks() {
        let mut draft = VisibleDraft::default();
        let text = [
            "답변 시작\n[",
            "[POSTU",
            "DIO_PAGE_CITE {\"page\":4}",
            "]",
            "]\n다음 문장",
            "\n[[POSTUDIO_BROKEN",
            "_MARKER\n마지막 줄",
        ]
        .into_iter()
        .map(|delta| draft.push(delta))
        .collect::<String>();
        // The page citation is a pending placeholder; the unknown marker is dropped entirely.
        assert_eq!(text, "답변 시작\n\n[[POSTUDIO_PAGE_LINK_PENDING]]\n\n다음 문장\n\n마지막 줄");
    }

    #[test]
    fn only_complete_page_citations_leave_a_placeholder() {
        let mut draft = VisibleDraft::default();
        let text = [
            "a\n[[POSTUDIO_BODY_QUOTE {\"id\":\"2501.1\"}]]\n",
            "b\n[[POSTUDIO_PAGE_CITE {\"page\":2}\n",
            "c\n[[POSTUDIO_PAGE_CITE {\"page\":",
            "3,\"passage\":1}]]\nd",
        ]
        .into_iter()
        .map(|delta| draft.push(delta))
        .collect::<String>();
        assert_eq!(text.matches("[[POSTUDIO_PAGE_LINK_PENDING]]").count(), 1);
        assert!(!text.contains("PAGE_CITE") && !text.contains("BODY_QUOTE"));
        assert!(text.starts_with("a\n\nb\n") && text.ends_with("d"));
    }
}
