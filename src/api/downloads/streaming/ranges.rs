//! Direct playback of a known-length source. Never send a success header for a first
//! block that isn't available, or silently pad a stream that stalls partway through.

use std::io::{self, ErrorKind};
use std::ops::Range;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use futures_util::stream::try_unfold;
use tokio::sync::OwnedSemaphorePermit;

use crate::media_source::{MAX_READ, Shared};

/// Serve one range or the whole file. HEAD reports the same headers without reading any bytes.
/// The response owns the playback slot until its body finishes or the client goes away.
pub(super) async fn serve(
    request: Request,
    source: Shared,
    mime: &'static str,
    permit: OwnedSemaphorePermit,
) -> Response {
    let size = source.size();
    let (status, range) = match requested(request.headers(), size) {
        Ok(Some(range)) => (StatusCode::PARTIAL_CONTENT, range),
        Ok(None) => (StatusCode::OK, 0..size),
        Err(()) => {
            let mut response = reply(StatusCode::RANGE_NOT_SATISFIABLE, Body::empty());
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                format!("bytes */{size}").parse().expect("decimal size"),
            );
            return response;
        }
    };
    let head = request.method() == Method::HEAD;
    let direct = request.uri().query().is_none();
    drop(request);
    let body = if head || range.is_empty() {
        Body::empty()
    } else {
        match stream(source, range.clone(), permit).await {
            Ok(body) => body,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                return waiting();
            }
            Err(error) => {
                if direct {
                    use super::diagnostics::{Stage, record};
                    record(match error.kind() {
                        ErrorKind::TimedOut => Stage::ReadTimeout,
                        ErrorKind::UnexpectedEof => Stage::ShortRead,
                        _ => Stage::FirstRead,
                    });
                }
                return reply(StatusCode::BAD_GATEWAY, Body::empty());
            }
        }
    };
    let mut response = reply(status, body);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CONTENT_LENGTH, (range.end - range.start).into());
    if status == StatusCode::PARTIAL_CONTENT {
        headers.insert(
            header::CONTENT_RANGE,
            format!("bytes {}-{}/{size}", range.start, range.end - 1)
                .parse()
                .expect("decimal range"),
        );
    }
    response
}

/// The same pending reply for a failed opening read or a deferred retry.
pub(super) fn waiting() -> Response {
    let mut response = reply(StatusCode::SERVICE_UNAVAILABLE, Body::empty());
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
    response
}

fn reply(status: StatusCode, body: Body) -> Response {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

// Convert the inclusive last byte to an exclusive end, capped to the source. Reject
// multipart requests rather than turning a tiny seek into a whole-file response.
fn requested(headers: &HeaderMap, size: u64) -> Result<Option<Range<u64>>, ()> {
    let mut ranges = headers.get_all(header::RANGE).iter();
    let Some(header) = ranges.next() else {
        return Ok(None);
    };
    if ranges.next().is_some() {
        return Err(());
    }
    // No validator is published for a temporary source, so If-Range cannot match.
    if headers.contains_key(header::IF_RANGE) {
        return Ok(None);
    }
    let (unit, bytes) = header
        .to_str()
        .map_err(|_| ())?
        .trim()
        .split_once('=')
        .ok_or(())?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return Err(());
    }
    let (left, right) = bytes.trim().split_once('-').ok_or(())?;
    let range = match (left, right) {
        ("", suffix) => size.saturating_sub(number(suffix)?)..size,
        (start, "") => number(start)?..size,
        (start, last) => number(start)?..number(last)?.saturating_add(1).min(size),
    };
    if range.is_empty() {
        return Err(());
    }
    Ok(Some(range))
}

/// Choose the SFTP packet size before opening a completed preview. A
/// short range still gets one HTTP block, so keep its usual SFTP settings.
pub(super) fn early_prefix(method: &Method, headers: &HeaderMap, size: u64) -> bool {
    method != Method::HEAD && span(headers, size) > MAX_READ as u64
}

/// Keep short probes on the regular queue. Use the actual clipped range
/// even when the caller requested a suffix or an open-ended seek.
pub(super) fn long_watch(
    direct_get: bool,
    origin: &super::Origin,
    headers: &HeaderMap,
    size: u64,
) -> bool {
    direct_get
        && matches!(origin, super::Origin::Stream(_))
        && span(headers, size) >= 8 * 1024 * 1024
}

fn span(headers: &HeaderMap, size: u64) -> u64 {
    let Ok(range) = requested(headers, size) else {
        return 0;
    };
    let range = range.unwrap_or(0..size);
    range.end - range.start
}

fn number(s: &str) -> Result<u64, ()> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    // Larger decimal positions lie beyond any possible end. This also caps huge suffixes.
    Ok(s.parse().unwrap_or(u64::MAX))
}

// When a full block takes half a second to arrive, try
// delivering half as many bytes at a time. Some sources pay a fixed cost (a round
// trip or a whole torrent piece). Stay at full size if the trial barely helps.
enum Window {
    Opening,
    Ramp(Duration),
    // Completed SFTP only. Measure pairs of equal-size reads so a single
    // queued reply cannot immediately grow the window.
    Preview {
        packets: usize,
        first: Option<Duration>,
    },
    Full,
    Trial(Duration),
    Half,
    Recovering,
    FixedCost,
}

impl Window {
    fn preview(packets: usize) -> Self {
        Self::Preview {
            packets,
            first: None,
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Opening => MAX_READ / 4,
            Self::Preview { packets, .. } => packets * (MAX_READ / 4),
            Self::Full | Self::FixedCost => MAX_READ,
            _ => MAX_READ / 2,
        }
    }

    fn observed(&mut self, elapsed: Duration) {
        *self = match *self {
            // A quarter block taking 125 ms suggests a full block could
            // take 500 ms. Try half next. If doubling the bytes costs little
            // more time, the wait is probably dominated by a fixed cost.
            Self::Opening if elapsed >= Duration::from_millis(125) => Self::Ramp(elapsed),
            Self::Opening => Self::preview(4),
            Self::Ramp(first) if elapsed <= first + first / 4 => Self::FixedCost,
            Self::Ramp(_) => Self::preview(2),
            Self::Preview { .. } if elapsed >= Duration::from_secs(1) => Self::preview(1),
            Self::Preview {
                packets,
                first: None,
            } => Self::Preview {
                packets,
                first: Some(elapsed),
            },
            Self::Preview {
                packets,
                first: Some(first),
            } => {
                // Aim for a quarter second of data at the observed rate.
                // Hold the current size near the target, then round to the
                // nearest 64 KiB packet. Never request more than MAX_READ.
                let millis = (first + elapsed).as_millis().max(1);
                let next = if (400..=600).contains(&millis) {
                    packets
                } else {
                    ((packets as u128 * 500 + millis / 2) / millis).clamp(1, 4) as usize
                };
                Self::preview(next)
            }
            Self::Full if elapsed >= Duration::from_millis(500) => Self::Trial(elapsed),
            Self::Full => Self::Full,
            Self::Trial(full) if elapsed >= full - full / 4 => Self::FixedCost,
            Self::FixedCost if elapsed >= Duration::from_millis(250) => Self::FixedCost,
            Self::FixedCost => Self::Full,
            // Require two quick half blocks before growing again. A single read
            // can come straight from an already verified piece.
            _ if elapsed > Duration::from_millis(150) => Self::Half,
            Self::Recovering => Self::Full,
            _ => Self::Recovering,
        };
    }
}

async fn read(source: &Shared, range: &Range<u64>, window: &mut Window) -> io::Result<Vec<u8>> {
    let count = (range.end - range.start).min(window.bytes() as u64) as usize;
    // Measure only time spent reading, excluding pauses between body polls.
    let start = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(25), source.read_at(range.start, count))
        .await
        .map_err(|_| ErrorKind::TimedOut)?;
    // A transport error may include the remote path. Only its class may leave this function.
    let bytes = result.map_err(|error| error.kind())?;
    if bytes.len() != count {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    window.observed(start.elapsed());
    Ok(bytes)
}

async fn stream(
    source: Shared,
    range: Range<u64>,
    permit: OwnedSemaphorePermit,
) -> io::Result<Body> {
    // Keep short requests in one read. Only a source that can benefit from
    // an early prefix opts in. A verified source retains the full first check.
    let mut window =
        if range.end - range.start > MAX_READ as u64 && source.prefers_small_first_read() {
            Window::Opening
        } else {
            Window::Full
        };
    let first = read(&source, &range, &mut window).await?;
    let state = (source, range, Some(first), window, permit);
    Ok(Body::from_stream(try_unfold(
        state,
        |(source, mut range, first, mut window, permit)| async move {
            if range.is_empty() {
                return Ok::<_, io::Error>(None);
            }
            let bytes = match first {
                Some(bytes) => bytes,
                None => read(&source, &range, &mut window).await?,
            };
            range.start += bytes.len() as u64;
            Ok(Some((bytes, (source, range, None, window, permit))))
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_source::MediaSource;
    use http_body_util::BodyExt;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Semaphore;

    mod adaptive;
    mod large;

    #[test]
    fn long_watch_requires_a_direct_get_and_eight_mib_after_clipping() {
        use super::super::Origin;
        let watch = Origin::Stream(String::new());
        let managed = Origin::Download { id: 1, added: 0 };
        let size = 80_000_000_000;
        let full = HeaderMap::new();
        assert!(long_watch(true, &watch, &full, size));
        assert!(!long_watch(false, &watch, &full, size));
        assert!(!long_watch(true, &managed, &full, size));
        for (range, long) in [
            ("bytes=-8388608", true),
            ("bytes=79991611392-", true),
            ("bytes=79991611393-99999999999", false),
            ("bytes=0-8388606", false),
            ("bytes=0-1,4-", false),
            ("bytes=80000000000-", false),
        ] {
            let req = request(Method::GET, Some(range));
            assert_eq!(long_watch(true, &watch, req.headers(), size), long);
        }
    }

    struct Sample {
        size: u64,
        reads: AtomicUsize,
        fail: Option<(usize, ErrorKind)>,
        first_delay: Option<Duration>,
    }

    impl Sample {
        fn new(size: u64) -> Self {
            Self {
                size,
                reads: AtomicUsize::new(0),
                fail: None,
                first_delay: None,
            }
        }
    }

    impl MediaSource for Sample {
        fn size(&self) -> u64 {
            self.size
        }

        fn read_at(
            &self,
            offset: u64,
            length: usize,
        ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + Send + '_>> {
            Box::pin(async move {
                assert!(length <= MAX_READ && offset + length as u64 <= self.size);
                let n = self.reads.fetch_add(1, Ordering::Relaxed);
                if n == 0
                    && let Some(delay) = self.first_delay
                {
                    tokio::time::sleep(delay).await;
                }
                if let Some((at, kind)) = self.fail
                    && n == at
                {
                    return Err(io::Error::new(kind, "private details"));
                }
                Ok((0..length)
                    .map(|i| ((offset + i as u64) % 251) as u8)
                    .collect())
            })
        }
    }

    fn request(method: Method, range: Option<&str>) -> Request {
        let mut builder = axum::http::Request::builder().method(method);
        if let Some(range) = range {
            builder = builder.header(header::RANGE, range);
        }
        builder.body(Body::empty()).unwrap()
    }

    async fn get(req: Request, file: Shared) -> Response {
        let permit = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();
        let response = serve(req, file, "video/mp4", permit).await;
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[header::ACCEPT_RANGES], "bytes");
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        response
    }

    async fn bytes(response: Response) -> Vec<u8> {
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec()
    }

    #[tokio::test]
    async fn full_open_suffix_and_explicit_ranges_return_exact_bytes() {
        let file = Arc::new(Sample::new(10));
        let response = get(request(Method::GET, None), file.clone()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "10");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "video/mp4");
        assert!(!response.headers().contains_key(header::CONTENT_RANGE));
        assert_eq!(bytes(response).await, (0..10).collect::<Vec<u8>>());
        for (asked, start, end) in [
            ("bytes=0-0", 0u8, 0u8),
            ("bytes=2-5", 2, 5),
            ("bytes=8-", 8, 9),
            ("bytes=-3", 7, 9),
            ("bytes=-20", 0, 9),
            ("bytes=8-100", 8, 9),
            ("BYTES=9-18446744073709551616", 9, 9),
        ] {
            let response = get(request(Method::GET, Some(asked)), file.clone()).await;
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(
                response.headers()[header::CONTENT_RANGE],
                format!("bytes {start}-{end}/10")
            );
            assert_eq!(
                response.headers()[header::CONTENT_LENGTH],
                (end - start + 1).to_string()
            );
            assert_eq!(bytes(response).await, (start..=end).collect::<Vec<_>>());
        }
    }

    #[tokio::test]
    async fn invalid_or_unsatisfiable_ranges_never_read_the_source() {
        let file = Arc::new(Sample::new(10));
        for asked in [
            "bytes=-",
            "bytes=-0",
            "bytes=10-",
            "bytes=3-2",
            "bytes=1-2,5-7",
            "bytes=+1-2",
            "other=1-2",
            "bytes=1--2",
        ] {
            let response = get(request(Method::GET, Some(asked)), file.clone()).await;
            assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
            assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */10");
            assert!(bytes(response).await.is_empty());
        }
        let mut twice = request(Method::GET, Some("bytes=1-2"));
        twice
            .headers_mut()
            .append(header::RANGE, HeaderValue::from_static("bytes=3-4"));
        assert_eq!(
            get(twice, file.clone()).await.status(),
            StatusCode::RANGE_NOT_SATISFIABLE
        );
        assert_eq!(file.reads.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn head_and_empty_files_need_no_read() {
        let file = Arc::new(Sample::new(10));
        let response = get(request(Method::HEAD, Some("bytes=1-4")), file.clone()).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "4");
        assert!(bytes(response).await.is_empty());
        assert_eq!(file.reads.load(Ordering::Relaxed), 0);
        let empty = Arc::new(Sample::new(0));
        let response = get(request(Method::GET, None), empty.clone()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(bytes(response).await.is_empty());
        let response = get(request(Method::GET, Some("bytes=0-")), empty.clone()).await;
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */0");
        assert_eq!(empty.reads.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn first_read_diagnostics_distinguish_errors_but_never_log_a_pending_piece() {
        let log = crate::logging::testing::capture("off,melete::preview=debug");
        for kind in [
            ErrorKind::WouldBlock,
            ErrorKind::TimedOut,
            ErrorKind::UnexpectedEof,
            ErrorKind::ConnectionReset,
        ] {
            let file = Arc::new(Sample {
                fail: Some((0, kind)),
                ..Sample::new(10)
            });
            let response = get(request(Method::GET, Some("bytes=3-7")), file).await;
            let expected = if kind == ErrorKind::WouldBlock {
                503
            } else {
                502
            };
            assert_eq!(response.status(), expected);
            assert!(bytes(response).await.is_empty());
        }
        let text = log.written.text();
        assert_eq!(text.lines().count(), 3);
        for stage in ["ReadTimeout", "ShortRead", "FirstRead"] {
            assert!(text.contains(&format!("stage={stage}")));
        }
        assert!(!text.contains("private details") && !text.contains("bytes=3-7"));
    }

    #[tokio::test]
    async fn first_read_error_is_an_empty_response_and_a_late_error_breaks_the_body() {
        for (kind, status) in [
            (ErrorKind::WouldBlock, StatusCode::SERVICE_UNAVAILABLE),
            (ErrorKind::UnexpectedEof, StatusCode::BAD_GATEWAY),
        ] {
            let file = Arc::new(Sample {
                fail: Some((0, kind)),
                ..Sample::new(10)
            });
            let response = get(request(Method::GET, None), file).await;
            assert_eq!(response.status(), status);
            assert_eq!(
                response.headers().contains_key(header::RETRY_AFTER),
                kind == ErrorKind::WouldBlock
            );
            assert!(bytes(response).await.is_empty());
        }
        let file = Arc::new(Sample {
            fail: Some((1, ErrorKind::TimedOut)),
            ..Sample::new(MAX_READ as u64 + 1)
        });
        let response = get(request(Method::GET, None), file).await;
        let err = response.into_body().collect().await.unwrap_err();
        assert!(!err.to_string().contains("private details"));
    }

    #[tokio::test]
    async fn a_slow_player_holds_one_slot_and_only_one_block_until_it_reads() {
        let slots = Arc::new(Semaphore::new(1));
        let file = Arc::new(Sample::new(MAX_READ as u64 + 1));
        let permit = slots.clone().try_acquire_owned().unwrap();
        let response = serve(
            request(Method::GET, None),
            file.clone(),
            "video/mp4",
            permit,
        )
        .await;
        assert_eq!(slots.available_permits(), 0);
        assert_eq!(file.reads.load(Ordering::Relaxed), 1);
        let mut body = response.into_body();
        let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(first.len(), MAX_READ);
        assert_eq!(file.reads.load(Ordering::Relaxed), 1);
        drop(body);
        assert_eq!(slots.available_permits(), 1);
        let response = get(request(Method::GET, None), file).await;
        assert_eq!(bytes(response).await.len(), MAX_READ + 1);
    }
}
