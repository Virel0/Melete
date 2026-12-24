//! A long response can carry a whole movie without a second HTTP request.
//! Share only the idle clock with the response, never the file or its selector.
use axum::{body::Body, response::Response};
use http_body_util::BodyExt;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_secs(30 * 60);

#[derive(Clone)]
pub(super) struct Activity(Arc<Mutex<Instant>>);

impl Activity {
    pub(super) fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    pub(super) fn latest(&self) -> Instant {
        *self.0.lock().expect("preview activity")
    }

    pub(super) fn live(&self) -> bool {
        self.latest().elapsed() < IDLE
    }

    // An old body must never revive a selector after a long pause, even
    // when the next request hasn't yet pruned it from the session map.
    fn record(&self, now: Instant) {
        let mut last = self.0.lock().expect("preview activity");
        if now > *last && now.duration_since(*last) < IDLE {
            *last = now;
        }
    }

    pub(super) fn touch(&self) {
        self.record(Instant::now());
    }

    // Observe only successful data frames after the login guard has
    // checked the read. A pending read or an open socket is not progress.
    pub(super) fn track(self, response: Response) -> Response {
        if !response.status().is_success() {
            return response;
        }
        response.map(|body| {
            Body::new(body.map_frame(move |frame| {
                if frame.data_ref().is_some_and(|bytes| !bytes.is_empty()) {
                    self.touch();
                }
                frame
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_keeps_a_long_response_live_but_cannot_revive_an_idle_one() {
        let activity = Activity::new();
        let body = activity.clone();
        let start = activity.latest();
        let interval = IDLE - Duration::from_secs(1);
        body.record(start + interval);
        body.record(start + interval * 2);
        // Another response may submit an older observation out of order.
        body.record(start + interval);
        let last = start + interval * 2;
        assert_eq!(activity.latest(), last);
        body.record(last + IDLE);
        body.record(last + IDLE + Duration::from_secs(1));
        assert_eq!(activity.latest(), last);
    }

    #[tokio::test]
    async fn only_consumed_successful_data_advances_the_clock() {
        let start = Instant::now() - Duration::from_secs(5);
        let activity = Activity(Arc::new(Mutex::new(start)));
        let pending = activity.clone().track(Response::new(Body::from("data")));
        let empty = activity.clone().track(Response::new(Body::empty()));
        empty.into_body().collect().await.unwrap();
        let mut failed = Response::new(Body::from("unavailable"));
        *failed.status_mut() = axum::http::StatusCode::SERVICE_UNAVAILABLE;
        activity
            .clone()
            .track(failed)
            .into_body()
            .collect()
            .await
            .unwrap();
        let broken = Body::from_stream(futures_util::stream::once(async {
            Err::<axum::body::Bytes, _>(std::io::Error::other("interrupted"))
        }));
        let stream = activity.clone().track(Response::new(broken));
        assert!(stream.into_body().collect().await.is_err());
        assert_eq!(activity.latest(), start);
        let data = pending.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(data, "data");
        assert!(activity.latest() > start);
    }
}
