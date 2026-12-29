//! Only the selecting login can observe a watch-only video's new piece
//! outcomes. An observer holds no ticket, media permit or remote handle.
use super::*;
use axum::response::sse::{Event, KeepAlive, Sse};
use std::{convert::Infallible, sync::Weak};
use tokio::sync::watch;

struct Observer {
    shelf: Weak<Shelf>,
    login: Lease,
    id: String,
    changes: watch::Receiver<bool>,
    _slot: OwnedSemaphorePermit,
}

impl Observer {
    fn active(&self) -> bool {
        let Some(shelf) = self.shelf.upgrade() else {
            return false;
        };
        let choices = shelf.entries.lock().expect("preview choices");
        choices.get(&self.login.key(&self.id)).is_some_and(|s| {
            matches!(&s.origin, Origin::Stream(key) if s.activity.live()
                && shelf.streams.live(&self.login.key(key)))
        })
    }

    async fn next(mut self) -> Option<(Result<Event, Infallible>, Self)> {
        // Collapse adjacent pieces to one recent outcome. Wake occasionally
        // to release a quiet observer after logout or ticket expiry.
        loop {
            match tokio::time::timeout(Duration::from_secs(15), self.changes.changed()).await {
                Ok(Ok(())) => break,
                Ok(Err(_)) => return None,
                Err(_) if !self.active() => return None,
                Err(_) => self.login.check().await.ok()?,
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.login.check().await.ok()?;
        if !self.active() {
            return None;
        }
        let state = if *self.changes.borrow_and_update() {
            "recovered"
        } else {
            "waiting"
        };
        Some((Ok(Event::default().data(state)), self))
    }
}

/// A private stream of two fixed labels, with no initial value or replay.
pub(in crate::api::downloads) async fn events(
    State(state): State<DownloadState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<String>,
    limit: Option<Extension<VideoLimit>>,
    request: Request,
) -> Result<Response, ApiError> {
    uncapped(limit)?;
    let login = Lease::new(&state, &current, &request)?;
    let busy = || ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "no free observer slot");
    let shelf = &state.watch;
    let events = {
        let choices = shelf.entries.lock().expect("preview choices");
        let selected = choices.get(&login.key(&id)).ok_or_else(missing)?;
        let Origin::Stream(key) = &selected.origin else {
            return Err(missing());
        };
        if !selected.activity.live() || !shelf.streams.live(&login.key(key)) {
            return Err(missing());
        }
        if selected.health.receiver_count() != 0 {
            return Err(busy());
        }
        Observer {
            shelf: Arc::downgrade(shelf),
            login,
            id,
            changes: selected.health.subscribe(),
            _slot: shelf
                .observers
                .clone()
                .try_acquire_owned()
                .map_err(|_| busy())?,
        }
    };
    let updates = futures_util::stream::unfold(events, Observer::next);
    let mut response = Sse::new(updates)
        .keep_alive(KeepAlive::default())
        .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(response)
}
