//! Version-bound reader annotations (memos, highlights, ink strokes), with direct-origin
//! replication and retained tombstones. Coordinates are page-relative 0..=10000.
use super::*;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Memo {
    pub id: String,
    pub arxiv_id: String,
    pub fingerprint: String,
    pub page: u32,
    pub x: u16,
    pub y: u16,
    pub text: String,
    pub deleted: bool,
    pub revision: u64,
    /// Absent in pre-annotation records, which are memos.
    #[serde(default, skip_serializing_if = "Kind::is_memo")]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Highlight boxes `[x, y, width, height]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rects: Vec<[u16; 4]>,
    /// Ink samples `[x, y, pressure 0..=1000]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[u16; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u8>,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Memo,
    Highlight,
    Ink,
}
impl Kind {
    fn is_memo(&self) -> bool {
        *self == Kind::Memo
    }
}
const COLORS: [&str; 6] = ["yellow", "green", "pink", "blue", "black", "red"];
const MAX_SERIALIZED_PAGE: usize = 180 * 1024;
impl Memo {
    fn valid(&self) -> bool {
        self.valid_with(exact_arxiv_id(&self.arxiv_id))
    }
    /// For notes on an uploaded PDF: the document key is `upload:<paper id>`, not an arXiv id.
    /// Those notes live in a separate local-only store and never enter the synced snapshot.
    pub(crate) fn valid_for_document(&self, document: &str) -> bool {
        self.valid_with(self.arxiv_id == document)
    }
    fn valid_with(&self, key_ok: bool) -> bool {
        self.id.len() == 36
            && self.id.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
            && key_ok
            && (8..=128).contains(&self.fingerprint.len())
            && self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
            && (1..=100000).contains(&self.page)
            && self.x <= 10000
            && self.y <= 10000
            && self.text.len() <= 16000
            && self.payload_valid()
    }
    fn payload_valid(&self) -> bool {
        // Tombstones carry no content; undo restores from the client's own copy.
        if self.deleted {
            return self.text.is_empty()
                && self.rects.is_empty()
                && self.points.is_empty()
                && self.color.is_none()
                && self.width.is_none();
        }
        let color = self.color.as_deref().is_none_or(|c| COLORS.contains(&c));
        let boxed = |r: &[u16; 4]| {
            r[2] > 0
                && r[3] > 0
                && u32::from(r[0]) + u32::from(r[2]) <= 10000
                && u32::from(r[1]) + u32::from(r[3]) <= 10000
        };
        match self.kind {
            Kind::Memo => {
                color
                    && self.rects.is_empty()
                    && self.points.is_empty()
                    && self.width.is_none()
                    && self.text.chars().count() <= 2000
                    && !self.text.trim().is_empty()
            }
            Kind::Highlight => {
                self.color.is_some()
                    && color
                    && self.points.is_empty()
                    && self.width.is_none()
                    && (1..=64).contains(&self.rects.len())
                    && self.rects.iter().all(boxed)
                    && self.text.chars().count() <= 4000
                    && !self.text.trim().is_empty()
            }
            Kind::Ink => {
                self.color.is_some()
                    && color
                    && self.rects.is_empty()
                    && self.text.is_empty()
                    && self.width.is_some_and(|w| (1..=3).contains(&w))
                    && (2..=1500).contains(&self.points.len())
                    && self
                        .points
                        .iter()
                        .all(|p| p[0] <= 10000 && p[1] <= 10000 && p[2] <= 1000)
            }
        }
    }
}
#[derive(Default, Clone, Deserialize, Serialize)]
pub(super) struct Notes {
    enabled: bool,
    counter: u64,
    local: BTreeMap<String, Memo>,
    remote: BTreeMap<String, Replica>,
}
#[derive(Default, Clone, Deserialize, Serialize)]
struct Replica {
    cursor: u64,
    entries: BTreeMap<String, Memo>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub memo: Memo,
    pub editable: bool,
}

impl LibraryStore {
    pub fn reader_note_sharing(&self) -> Result<bool> {
        self.transaction(false, |db| Ok(db.reader_notes.enabled))
    }
    pub fn set_reader_note_sharing(&self, enabled: bool) -> Result<()> {
        self.transaction(true, |db| {
            db.reader_notes.enabled = enabled;
            Ok(())
        })
    }
    pub fn reader_notes(&self, id: &str) -> Result<Vec<View>> {
        if !exact_arxiv_id(id) {
            return Err(LibraryError("invalid_arxiv_id"));
        }
        self.transaction(false, |db| {
            Ok(db
                .reader_notes
                .local
                .values()
                .map(|m| (m, true))
                .chain(
                    db.reader_notes
                        .remote
                        .values()
                        .flat_map(|r| r.entries.values().map(|m| (m, false))),
                )
                .filter(|(m, _)| m.arxiv_id == id && !m.deleted)
                .map(|(memo, editable)| View {
                    memo: memo.clone(),
                    editable,
                })
                .collect())
        })
    }
    pub fn save_reader_note(&self, memo: Memo) -> Result<Memo> {
        if !memo.valid() {
            return Err(LibraryError("invalid_reader_note"));
        }
        self.transaction(true, |db| {
            let notes = &mut db.reader_notes;
            match notes.local.get(&memo.id) {
                // A tombstone may be revived (undo) as long as identity fields still match.
                Some(old)
                    if old.revision == memo.revision
                        && old.kind == memo.kind
                        && old.fingerprint == memo.fingerprint
                        && old.arxiv_id == memo.arxiv_id
                        && old.page == memo.page
                        && old.x == memo.x
                        && old.y == memo.y =>
                {
                    ()
                }
                None if memo.revision == 0 && !memo.deleted && notes.local.len() < 10_000 => (),
                _ => return Err(LibraryError("request_conflict")),
            }
            notes.counter = notes
                .counter
                .checked_add(1)
                .ok_or(LibraryError("library_unavailable"))?;
            let memo = Memo {
                revision: notes.counter,
                ..memo
            };
            notes.local.insert(memo.id.clone(), memo.clone());
            Ok(memo)
        })
    }
    pub fn reader_notes_after(
        &self,
        library: &str,
        peer: &str,
        epoch: u64,
        after: u64,
    ) -> sync::Result<Vec<Memo>> {
        self.transaction(false, |db| {
            authorize(db, library, peer, epoch)?;
            let mut rows: Vec<_> = db
                .reader_notes
                .local
                .values()
                .filter(|m| m.revision > after)
                .cloned()
                .collect();
            rows.sort_unstable_by_key(|m| m.revision);
            rows.truncate(20);
            // Ink strokes are large; keep each peer page under the pull transport limit.
            let mut used = 0;
            let mut keep = 0;
            for row in &rows {
                used += serde_json::to_vec(row).map_or(usize::MAX, |b| b.len());
                if keep > 0 && used > MAX_SERIALIZED_PAGE {
                    break;
                }
                keep += 1;
            }
            rows.truncate(keep);
            Ok(rows)
        })
        .map_err(library_sync_error)
    }
    pub fn reader_notes_cursor(&self, peer: &str) -> Result<u64> {
        self.transaction(false, |db| {
            Ok(db.reader_notes.remote.get(peer).map_or(0, |r| r.cursor))
        })
    }
    pub fn ingest_reader_notes(
        &self,
        library: &str,
        peer: &str,
        epoch: u64,
        after: u64,
        rows: Vec<Memo>,
    ) -> sync::Result<()> {
        if rows.len() > 20 || rows.iter().any(|m| !m.valid()) {
            return Err(sync::Error::Invalid);
        }
        self.transaction(true, |db| {
            authorize(db, library, peer, epoch)?;
            let replica = db.reader_notes.remote.entry(peer.to_owned()).or_default();
            if replica.cursor != after {
                return Err(sync_library_error(sync::Error::Conflict));
            }
            for m in rows {
                if m.revision <= replica.cursor
                    || (!replica.entries.contains_key(&m.id) && replica.entries.len() >= 10_000)
                {
                    return Err(sync_library_error(sync::Error::Invalid));
                }
                replica.cursor = m.revision;
                replica.entries.insert(m.id.clone(), m);
            }
            Ok(())
        })
        .map_err(library_sync_error)
    }
}
fn authorize(db: &Database, library: &str, peer: &str, epoch: u64) -> Result<()> {
    let allowed = db.reader_notes.enabled
        && db.sync.as_ref().is_some_and(|s| {
            let p = &s.state.policy;
            p.sharing_enabled
                && p.library_id == library
                && p.approved_peers.get(peer) == Some(&epoch)
        });
    if allowed {
        Ok(())
    } else {
        Err(sync_library_error(sync::Error::Unauthorized))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base(kind: Kind) -> Memo {
        Memo {
            id: "c8acda18-5413-47e7-b911-dc35ed91561e".into(),
            arxiv_id: "2401.12345".into(),
            fingerprint: "0123456789abcdef".into(),
            page: 1,
            x: 10,
            y: 20,
            text: String::new(),
            deleted: false,
            revision: 0,
            kind,
            color: Some("yellow".into()),
            rects: vec![],
            points: vec![],
            width: None,
        }
    }
    #[test]
    fn annotation_payloads_are_bounded_by_kind() {
        let highlight = Memo {
            text: "quoted".into(),
            rects: vec![[10, 20, 300, 40]],
            ..base(Kind::Highlight)
        };
        assert!(highlight.valid());
        assert!(
            !Memo {
                rects: vec![[9900, 0, 200, 10]],
                ..highlight.clone()
            }
            .valid()
        );
        let ink = Memo {
            width: Some(2),
            points: vec![[0, 0, 500], [100, 100, 500]],
            ..base(Kind::Ink)
        };
        assert!(ink.valid());
        assert!(
            !Memo {
                color: Some("#fff".into()),
                ..ink.clone()
            }
            .valid()
        );
        assert!(
            !Memo {
                text: "hidden".into(),
                ..ink.clone()
            }
            .valid()
        );
        let old_memo: Memo = serde_json::from_str(r#"{"id":"c8acda18-5413-47e7-b911-dc35ed91561e","arxivId":"2401.12345","fingerprint":"0123456789abcdef","page":1,"x":1,"y":1,"text":"old","deleted":false,"revision":3}"#).unwrap();
        assert_eq!(old_memo.kind, Kind::Memo);
        assert!(old_memo.valid());
        assert!(!serde_json::to_string(&old_memo).unwrap().contains("kind"));
    }
    #[test]
    fn deleted_stroke_can_be_restored_by_undo() {
        let dir = tempfile::tempdir().unwrap();
        let store = LibraryStore::open(dir.path()).unwrap();
        let ink = Memo {
            width: Some(2),
            points: vec![[0, 0, 500], [100, 100, 500]],
            ..base(Kind::Ink)
        };
        let saved = store.save_reader_note(ink.clone()).unwrap();
        let gone = store
            .save_reader_note(Memo {
                deleted: true,
                color: None,
                width: None,
                points: vec![],
                ..saved.clone()
            })
            .unwrap();
        assert!(store.reader_notes("2401.12345").unwrap().is_empty());
        store
            .save_reader_note(Memo {
                revision: gone.revision,
                ..ink
            })
            .unwrap();
        assert_eq!(store.reader_notes("2401.12345").unwrap().len(), 1);
    }
}
