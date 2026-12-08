//! Public arXiv PDFs only. Merge `router` inside the trusted owner/Origin guard.
//! Cache is process-local; PDF bytes are never written to library/sync storage.
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub(crate) const MAX_PDF: usize = 64 * 1024 * 1024;
const MAX_CACHE: usize = 64 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 8;
const CACHE_TTL: Duration = Duration::from_secs(3600);

#[derive(Clone)]
pub struct PdfService {
    client: reqwest::Client,
    cache: Arc<Mutex<VecDeque<CachedPdf>>>,
    // Serialize downloads to bound aggregate memory, including in-flight bodies.
    download: Arc<Mutex<()>>,
}
struct CachedPdf {
    id: String,
    bytes: Bytes,
    at: Instant,
}

impl PdfService {
    pub fn new() -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(45))
                .user_agent("Postudio-Public-PDF/1.0")
                .build()?,
            cache: Arc::new(Mutex::new(VecDeque::new())),
            download: Arc::new(Mutex::new(())),
        })
    }

    pub(crate) async fn cached_for_chat(&self, id: &str) -> Option<Bytes> {
        if !valid_arxiv_id(id) {
            return None;
        }
        self.cache
            .lock()
            .await
            .iter()
            .find(|entry| entry.id == id && entry.at.elapsed() < CACHE_TTL)
            .map(|entry| entry.bytes.clone())
    }

    async fn pdf(&self, id: &str) -> Result<Bytes, PdfError> {
        let _download = tokio::time::timeout(Duration::from_secs(50), self.download.lock())
            .await
            .map_err(|_| PdfError::Unavailable)?;
        {
            let mut cache = self.cache.lock().await;
            cache.retain(|entry| entry.at.elapsed() < CACHE_TTL);
            if let Some(index) = cache.iter().position(|entry| entry.id == id) {
                let entry = cache.remove(index).expect("cache index exists");
                let bytes = entry.bytes.clone();
                cache.push_back(entry);
                return Ok(bytes);
            }
        }
        // The ID validator excludes URL punctuation, slashes, escapes and path traversal.
        // Redirects are deliberately refused rather than forwarding requests elsewhere.
        let mut response = self
            .client
            .get(format!("https://arxiv.org/pdf/{id}"))
            .header(header::ACCEPT, "application/pdf")
            .send()
            .await
            .map_err(|_| PdfError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(PdfError::Unavailable);
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_PDF as u64)
        {
            return Err(PdfError::TooLarge);
        }
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        if content_type != "application/pdf" {
            return Err(PdfError::Unavailable);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| PdfError::Unavailable)? {
            if bytes.len().saturating_add(chunk.len()) > MAX_PDF {
                return Err(PdfError::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        validate_pdf(&bytes)?;
        let bytes = Bytes::from(bytes);
        let mut cache = self.cache.lock().await;
        while cache.len() >= MAX_CACHE_ENTRIES
            || cache.iter().map(|entry| entry.bytes.len()).sum::<usize>() + bytes.len() > MAX_CACHE
        {
            cache.pop_front();
        }
        cache.push_back(CachedPdf {
            id: id.into(),
            bytes: bytes.clone(),
            at: Instant::now(),
        });
        Ok(bytes)
    }
}

/// Only modern YYMM.NNNN[N][vN] identifiers (April 2007 onward).
pub fn valid_arxiv_id(id: &str) -> bool {
    if id.len() > 32 || !id.is_ascii() {
        return false;
    }
    let (base, version) = id.split_once('v').map_or((id, None), |(a, b)| (a, Some(b)));
    let Some((date, serial)) = base.split_once('.') else {
        return false;
    };
    if date.len() != 4
        || !date.bytes().all(|b| b.is_ascii_digit())
        || !(serial.len() == 4 || serial.len() == 5)
        || !serial.bytes().all(|b| b.is_ascii_digit())
        || serial.bytes().all(|b| b == b'0')
    {
        return false;
    }
    let year: u8 = date[..2].parse().unwrap_or(0);
    let month: u8 = date[2..].parse().unwrap_or(0);
    if !(1..=12).contains(&month) || year < 7 || (year == 7 && month < 4) {
        return false;
    }
    if (year < 15 && serial.len() != 4) || (year >= 15 && serial.len() != 5) {
        return false;
    }
    version.is_none_or(|v| {
        !v.is_empty()
            && v.len() <= 6
            && !v.starts_with('0')
            && v.bytes().all(|b| b.is_ascii_digit())
    })
}

#[derive(Debug)]
enum PdfError {
    Unavailable,
    TooLarge,
}
fn validate_pdf(bytes: &[u8]) -> Result<(), PdfError> {
    if bytes.len() > MAX_PDF {
        return Err(PdfError::TooLarge);
    }
    if !bytes.starts_with(b"%PDF-") {
        return Err(PdfError::Unavailable);
    }
    Ok(())
}

/// This router does not install authentication itself: never mount on the untrusted listener.
pub fn router(service: PdfService) -> Router {
    Router::new()
        .route("/api/library/pdf/arxiv/{arxiv_id}", get(serve_pdf))
        .with_state(service)
}
async fn serve_pdf(
    State(service): State<PdfService>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !valid_arxiv_id(&id) {
        return error(StatusCode::BAD_REQUEST, "invalid_arxiv_id");
    }
    if headers.get_all(header::RANGE).iter().count() > 1 {
        return range_error(None);
    }
    let range = match headers.get(header::RANGE) {
        Some(value) => match value.to_str() {
            Ok(value) => Some(value),
            Err(_) => return range_error(None),
        },
        None => None,
    };
    // Reject malformed/multi-ranges before performing any network request.
    if range.is_some_and(|value| parse_range(value, 1).is_err_and(|e| e == RangeError::Malformed)) {
        return range_error(None);
    }
    let bytes = match service.pdf(&id).await {
        Ok(bytes) => bytes,
        Err(PdfError::Unavailable) => return error(StatusCode::NOT_FOUND, "pdf_unavailable"),
        Err(PdfError::TooLarge) => return error(StatusCode::PAYLOAD_TOO_LARGE, "pdf_too_large"),
    };
    pdf_response(bytes, range)
}
pub(crate) fn error(status: StatusCode, code: &str) -> Response {
    (status, axum::Json(serde_json::json!({"error": code}))).into_response()
}
pub(crate) fn range_error(length: Option<usize>) -> Response {
    let mut response = error(StatusCode::RANGE_NOT_SATISFIABLE, "invalid_range");
    if let Some(length) = length {
        response.headers_mut().insert(
            header::CONTENT_RANGE,
            format!("bytes */{length}").parse().unwrap(),
        );
    }
    response
}
#[derive(Debug, PartialEq)]
enum RangeError {
    Malformed,
    Unsatisfiable,
}
fn parse_range(value: &str, length: usize) -> Result<(usize, usize), RangeError> {
    let value = value.strip_prefix("bytes=").ok_or(RangeError::Malformed)?;
    let (start, end) = value.split_once('-').ok_or(RangeError::Malformed)?;
    let number = |s: &str| -> Result<usize, RangeError> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(RangeError::Malformed);
        }
        s.parse().map_err(|_| RangeError::Malformed)
    };
    if start.is_empty() {
        let suffix = number(end)?;
        if suffix == 0 || length == 0 {
            return Err(RangeError::Unsatisfiable);
        }
        return Ok((length.saturating_sub(suffix), length - 1));
    }
    let start = number(start)?;
    let end = if end.is_empty() {
        length.saturating_sub(1)
    } else {
        number(end)?
    };
    if start >= length || end < start {
        return Err(RangeError::Unsatisfiable);
    }
    Ok((start, end.min(length - 1)))
}
pub(crate) fn pdf_response(bytes: Bytes, range: Option<&str>) -> Response {
    let length = bytes.len();
    let (status, body, content_range) = if let Some(range) = range {
        match parse_range(range, length) {
            Ok((start, end)) => (
                StatusCode::PARTIAL_CONTENT,
                bytes.slice(start..=end),
                Some(format!("bytes {start}-{end}/{length}")),
            ),
            Err(_) => return range_error(Some(length)),
        }
    } else {
        (StatusCode::OK, bytes, None)
    };
    let size = body.len();
    let mut response = (status, Body::from(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, "application/pdf".parse().unwrap());
    headers.insert(header::CONTENT_LENGTH, size.to_string().parse().unwrap());
    headers.insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
    headers.insert(
        header::CACHE_CONTROL,
        "private, max-age=300".parse().unwrap(),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        "inline; filename=paper.pdf".parse().unwrap(),
    );
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        "sandbox; default-src 'none'".parse().unwrap(),
    );
    if let Some(range) = content_range {
        headers.insert(header::CONTENT_RANGE, range.parse().unwrap());
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_are_not_urls_or_paths() {
        for id in ["0704.0001", "1412.1234v2", "2501.12345v12"] {
            assert!(valid_arxiv_id(id), "{id}");
        }
        for id in [
            "../2501.12345",
            "https://arxiv.org/pdf/2501.12345",
            "2501.12345.pdf",
            "2501.12345?x",
            "2501.12345v0",
            "2501.12345v01",
            "2513.12345",
            "0703.1234",
            "2501.1234",
            "2501.00000",
            "hep-th/1234567",
        ] {
            assert!(!valid_arxiv_id(id), "{id}");
        }
    }
    #[test]
    fn single_ranges() {
        assert_eq!(parse_range("bytes=2-4", 10), Ok((2, 4)));
        assert_eq!(parse_range("bytes=2-", 10), Ok((2, 9)));
        assert_eq!(parse_range("bytes=-3", 10), Ok((7, 9)));
        assert_eq!(parse_range("bytes=-30", 10), Ok((0, 9)));
        assert_eq!(parse_range("bytes=8-99", 10), Ok((8, 9)));
        for range in ["bytes=10-", "bytes=4-2", "bytes=-0"] {
            assert!(parse_range(range, 10).is_err());
        }
        for range in [
            "bytes=0-1,3-4",
            "items=0-1",
            "bytes=+1-2",
            "bytes=-",
            "bytes=0-1-2",
        ] {
            assert_eq!(parse_range(range, 10), Err(RangeError::Malformed));
        }
    }
    #[tokio::test]
    async fn fixture_responses() {
        let bytes = Bytes::from_static(b"%PDF-1.7\nfixture");
        assert!(validate_pdf(&bytes).is_ok());
        let response = pdf_response(bytes.clone(), Some("bytes=0-4"));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 0-4/16");
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 100)
                .await
                .unwrap(),
            "%PDF-"
        );
        assert_eq!(pdf_response(bytes.clone(), None).status(), StatusCode::OK);
        assert_eq!(
            pdf_response(bytes, Some("bytes=99-")).status(),
            StatusCode::RANGE_NOT_SATISFIABLE
        );
        assert!(matches!(
            validate_pdf(b"<html>missing</html>"),
            Err(PdfError::Unavailable)
        ));
        assert!(matches!(
            validate_pdf(&vec![0; MAX_PDF + 1]),
            Err(PdfError::TooLarge)
        ));
    }
    #[tokio::test]
    async fn router_fixture_statuses_and_headers() {
        use axum::http::Request;
        use tower::ServiceExt;
        let service = PdfService::new().unwrap();
        service.cache.lock().await.push_back(CachedPdf {
            id: "2501.12345v1".into(),
            bytes: Bytes::from_static(b"%PDF-fixture"),
            at: Instant::now(),
        });
        let app = router(service);
        for (id, range, status) in [
            ("invalid", None, StatusCode::BAD_REQUEST),
            ("2501.12345v1", None, StatusCode::OK),
            (
                "2501.12345v1",
                Some("bytes=0-4"),
                StatusCode::PARTIAL_CONTENT,
            ),
            (
                "2501.12345v1",
                Some("bytes=99-"),
                StatusCode::RANGE_NOT_SATISFIABLE,
            ),
            (
                "2501.12345v1",
                Some("bytes=0-1,3-4"),
                StatusCode::RANGE_NOT_SATISFIABLE,
            ),
        ] {
            let mut request = Request::builder().uri(format!("/api/library/pdf/arxiv/{id}"));
            if let Some(range) = range {
                request = request.header(header::RANGE, range);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), status);
            if status == StatusCode::OK || status == StatusCode::PARTIAL_CONTENT {
                assert_eq!(response.headers()[header::CONTENT_TYPE], "application/pdf");
                assert_eq!(
                    response.headers()[header::X_CONTENT_TYPE_OPTIONS],
                    "nosniff"
                );
                assert_eq!(response.headers()[header::ACCEPT_RANGES], "bytes");
            }
        }
    }

    #[tokio::test]
    async fn cache_fixture_avoids_network() {
        let service = PdfService::new().unwrap();
        service.cache.lock().await.push_back(CachedPdf {
            id: "2501.12345v1".into(),
            bytes: Bytes::from_static(b"%PDF-fixture"),
            at: Instant::now(),
        });
        assert_eq!(service.pdf("2501.12345v1").await.unwrap(), "%PDF-fixture");
    }
}
