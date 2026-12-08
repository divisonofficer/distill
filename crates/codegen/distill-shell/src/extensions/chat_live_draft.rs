//! Provider deltas remain provisional. Internal citation/figure markers are
//! revealed only by the saved response, after validation and placement.
pub(super) const SEPARATOR: &str = "\n\n[[POSTUDIO_LIVE_DRAFT]]\n\n";
const PREFIX: &str = "[[POSTUDIO_";

#[derive(Default)]
pub(super) struct VisibleDraft {
    carry: String,
    marker: bool,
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
                    if rest.ends_with(']') {
                        self.carry.push(']');
                    }
                    break;
                };
                self.marker = false;
                rest = &rest[end..];
            } else if let Some(start) = rest.find(PREFIX) {
                visible.push_str(&rest[..start]);
                rest = &rest[start + PREFIX.len()..];
                self.marker = true;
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
        assert_eq!(text, "답변 시작\n\n다음 문장\n\n마지막 줄");
    }
}
