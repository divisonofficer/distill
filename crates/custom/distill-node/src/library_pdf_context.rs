//! Optional page text from an already-open public PDF. Never fetch upstream here.
use crate::library_pdf::{PdfService, valid_arxiv_id};
use serde::Serialize;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAX_TEXT: usize = 90_000;
const MAX_PAGES: usize = 64;
const MAX_EXTRACT: usize = 2 * 1024 * 1024;
static EXTRACTOR: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

#[derive(Serialize)]
pub(crate) struct Context {
    id: String,
    sha256: String,
    pages: Vec<Page>,
}
#[derive(Serialize)]
struct Page {
    number: usize,
    text: String,
}

pub(crate) fn paper_id(prompt: &str) -> Option<&str> {
    for block in prompt.split("\n\nAttached file: ").skip(1) {
        let mut lines = block.lines();
        let filename = lines.next()?;
        let title = lines.next().unwrap_or_default();
        let Some(id) = lines
            .next()
            .and_then(|line| line.strip_prefix("arXiv ID: "))
        else {
            continue;
        };
        if valid_arxiv_id(id)
            && filename == format!("paper-{id}.txt")
            && title.starts_with("Open paper: ")
            && lines.next() == Some(format!("Official source: https://arxiv.org/abs/{id}").as_str())
        {
            return Some(id);
        }
    }
    None
}

pub(crate) async fn build(service: &PdfService, id: &str, question: &str) -> Option<Context> {
    let bytes = service.cached_for_chat(id).await?;
    if bytes.len() > 24 * 1024 * 1024 {
        return None;
    }
    let _permit = EXTRACTOR.try_acquire().ok()?;
    let exe = std::env::var_os("POSTUDIO_PDFTOTEXT_BIN").unwrap_or_else(|| {
        if cfg!(target_os = "macos")
            && std::path::Path::new("/opt/homebrew/bin/pdftotext").is_file()
        {
            "/opt/homebrew/bin/pdftotext".into()
        } else {
            "pdftotext".into()
        }
    });
    let sha256 = ring::digest::digest(&ring::digest::SHA256, &bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let output = tokio::time::timeout(Duration::from_secs(8), async {
        let mut child = tokio::process::Command::new(exe)
            .args(["-f", "1", "-l", "64", "-enc", "UTF-8", "-", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut input = child.stdin.take()?;
        let mut reader = child.stdout.take()?.take((MAX_EXTRACT + 1) as u64);
        let mut output = Vec::new();
        let (write, read) = tokio::join!(
            async move { input.write_all(&bytes).await },
            reader.read_to_end(&mut output)
        );
        write.ok()?;
        read.ok()?;
        if output.len() > MAX_EXTRACT || !child.wait().await.ok()?.success() {
            return None;
        }
        String::from_utf8(output).ok()
    })
    .await
    .ok()??;
    let pages = select(&output, question);
    (!pages.is_empty()).then(|| Context {
        id: id.to_owned(),
        sha256,
        pages,
    })
}

fn select(output: &str, question: &str) -> Vec<Page> {
    let terms: std::collections::BTreeSet<_> = question
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.chars().count() >= 3)
        .take(80)
        .map(str::to_lowercase)
        .collect();
    let mut pages: Vec<_> = output
        .split('\x0c')
        .take(MAX_PAGES)
        .enumerate()
        .filter_map(|(index, raw)| {
            let text = raw.trim();
            (!text.is_empty() && text.len() <= 20_000).then(|| Page {
                number: index + 1,
                text: text
                    .chars()
                    .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                    .collect(),
            })
        })
        .collect();
    if pages.iter().map(|p| p.text.len()).sum::<usize>() <= MAX_TEXT {
        return pages;
    }
    pages.sort_by_cached_key(|p| {
        let lower = p.text.to_lowercase();
        (
            std::cmp::Reverse(terms.iter().filter(|t| lower.contains(t.as_str())).count()),
            p.number,
        )
    });
    let mut budget = MAX_TEXT;
    pages.retain(|p| {
        if p.text.len() <= budget {
            budget -= p.text.len();
            true
        } else {
            false
        }
    });
    pages.sort_by_key(|p| p.number);
    pages
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_physical_page_number_even_when_first_page_is_blank() {
        assert_eq!(
            select("\x0c page two \x0c page three\x0c", "question")
                .iter()
                .map(|p| p.number)
                .collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(
            paper_id(
                "Question\n\nAttached file: paper-1707.06347.txt\nOpen paper: PPO\narXiv ID: 1707.06347\nOfficial source: https://arxiv.org/abs/1707.06347"
            ),
            Some("1707.06347")
        );
    }
}
