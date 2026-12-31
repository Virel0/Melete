//! Serving a file as it is, byte ranges and all.

use std::path::Path;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{Method, header};
use axum::response::Response;
use tower_http::services::ServeFile;

/// The file at `path`, or the ranges of it `request` asks for. A download that goes on only if
/// the file is still the one it began (`If-Range`, naming its tag or the time it was changed) gets all of a
/// file that isn't, rather than the end of one after the start of another.
pub(super) async fn file(path: impl AsRef<Path>, request: Request) -> std::io::Result<Response> {
    let (mut parts, _) = request.into_parts();
    if let Some(named) = parts.headers.remove(header::IF_RANGE)
        && parts.headers.contains_key(header::RANGE)
    {
        let mut asked = Request::new(Body::empty());
        *asked.method_mut() = Method::HEAD;
        let now = ServeFile::new(&path).try_call(asked).await?;
        let same = [header::ETAG, header::LAST_MODIFIED]
            .iter()
            .any(|name| now.headers().get(name) == Some(&named));
        if !same {
            parts.headers.remove(header::RANGE);
        }
    }
    let request = Request::from_parts(parts, Body::empty());
    Ok(ServeFile::new(path).try_call(request).await?.map(Body::new))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use http_body_util::BodyExt;

    use super::*;

    #[tokio::test]
    async fn a_download_goes_on_only_in_the_file_it_began() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        std::fs::write(&path, b"0123456789").unwrap();
        let get = async |headers: &[(header::HeaderName, &str)]| {
            let mut request = Request::get("/");
            for (name, value) in headers {
                request = request.header(name, *value);
            }
            let request = request.body(Body::empty()).unwrap();
            let answer = file(&path, request).await.unwrap();
            let changed = answer.headers().clone();
            let status = answer.status();
            let body = answer.into_body().collect().await.unwrap().to_bytes();
            (status, changed, body)
        };
        let (_, changed, _) = get(&[]).await;
        let range = (header::RANGE, "bytes=4-");
        for name in [header::ETAG, header::LAST_MODIFIED] {
            let same = changed[&name].to_str().unwrap();
            let (status, _, body) = get(&[range.clone(), (header::IF_RANGE, same)]).await;
            assert_eq!(
                (status, &body[..]),
                (StatusCode::PARTIAL_CONTENT, &b"456789"[..])
            );
        }
        for other in ["Thu, 01 Jan 1970 00:00:00 GMT", "\"tag\""] {
            let (status, _, body) = get(&[range.clone(), (header::IF_RANGE, other)]).await;
            assert_eq!((status, &body[..]), (StatusCode::OK, &b"0123456789"[..]));
        }
    }
}
