//! Place verified tool artifacts without interpreting model-provided URLs or HTML.

pub(super) fn marker(index: usize) -> String {
    format!("[[POSTUDIO_FIGURE_{index}]]")
}

pub(super) fn place(answer: &str, figures: &[String]) -> String {
    let mut output = String::new();
    let mut placed = vec![false; figures.len()];
    let mut fence: Option<(u8, usize)> = None;
    for line in answer.split_inclusive('\n') {
        let block = line.trim_end_matches(['\r', '\n']);
        let trimmed = block.trim_start_matches(' ');
        let indent = block.len() - trimmed.len();
        if indent <= 3
            && let Some(ch @ (b'`' | b'~')) = trimmed.bytes().next()
        {
            let count = trimmed.bytes().take_while(|byte| *byte == ch).count();
            if count >= 3 {
                match fence {
                    None => fence = Some((ch, count)),
                    Some((open, length))
                        if open == ch && count >= length && trimmed[count..].trim().is_empty() =>
                    {
                        fence = None
                    }
                    _ => {}
                }
                output.push_str(line);
                continue;
            }
        }
        if fence.is_none()
            && indent <= 3
            && let Some(id) = trimmed
                .trim_end()
                .strip_prefix("[[POSTUDIO_FIGURE_")
                .and_then(|s| s.strip_suffix("]]"))
        {
            if let Some(index) = id
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .filter(|&n| n < figures.len() && id == (n + 1).to_string())
                && !placed[index]
            {
                placed[index] = true;
                output.push_str("\n\n");
                output.push_str(figures[index].trim());
                output.push_str("\n\n");
            }
            continue;
        }
        output.push_str(line);
    }
    if placed.iter().any(|placed| !placed) {
        if let Some((ch, count)) = fence {
            output.push('\n');
            output.extend(std::iter::repeat_n(char::from(ch), count));
            output.push('\n');
        }
        output.push_str("\n\n### 관련 원문 그림\n");
        for (index, card) in figures.iter().enumerate() {
            if !placed[index] {
                output.push_str("\n\n");
                output.push_str(card.trim());
                output.push('\n');
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrates_figures_between_paragraphs_only_once() {
        let answer = format!(
            "## Habitat\n첫 문단\n{}\n\n## Isaac\n다음 문단\n{}\n{}\n{}\n끝",
            marker(2),
            marker(1),
            marker(1),
            marker(90)
        );
        let rendered = place(&answer, &["Isaac image".into(), "Habitat image".into()]);
        assert!(rendered.find("Habitat image").unwrap() < rendered.find("## Isaac").unwrap());
        assert!(rendered.find("Isaac image").unwrap() < rendered.find("끝").unwrap());
        assert_eq!(rendered.matches("Isaac image").count(), 1);
        assert!(!rendered.contains("POSTUDIO_FIGURE"));
        assert!(!rendered.contains("관련 원문 그림"));
    }

    #[test]
    fn leaves_markers_in_code_and_keeps_unplaced_verified_artifacts() {
        let answer = format!("본문\n~~~text\n{}\n~~~\n마지막 문단", marker(1));
        let rendered = place(&answer, &["Verified image".into()]);
        assert!(rendered.starts_with(&answer));
        assert!(rendered.ends_with("Verified image\n"));
        assert_eq!(rendered.matches("Verified image").count(), 1);
        assert_eq!(place("정상 답변", &[]), "정상 답변");
    }
}
