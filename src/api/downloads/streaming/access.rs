//! Authorize the exact token on each request. Long downloads recheck it on both sides
//! of a potentially slow read. The bearer or cookie never travels with the body.
use super::*;
use axum::body::Body;
use futures_util::{StreamExt, stream::try_unfold};
use std::io;

pub(super) struct Lease {
    pool: SqlitePool,
    user: i64,
    token_hash: Vec<u8>,
    shelf: std::sync::Weak<Shelf>,
    stream: Option<(String, Arc<downloads::Stream>)>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some((id, reader)) = self.stream.take()
            && let Some(shelf) = self.shelf.upgrade()
        {
            shelf.streams.released(&self.key(&id), reader);
        }
    }
}

impl Lease {
    pub(super) fn new(
        state: &DownloadState,
        current: &CurrentUser,
        request: &Request,
    ) -> Result<Self, ApiError> {
        Ok(Self {
            pool: state.pool.clone(),
            user: current.user.id,
            token_hash: crate::auth::token_hash(credential(request.method(), request.headers())?),
            stream: None,
            shelf: Arc::downgrade(&state.watch),
        })
    }
    pub(super) fn key(&self, id: &str) -> Session {
        (self.token_hash.clone(), id.to_owned())
    }

    pub(super) fn unbound(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            user: self.user,
            token_hash: self.token_hash.clone(),
            stream: None,
            shelf: self.shelf.clone(),
        }
    }

    pub(super) fn owns(&self, owner: &[u8]) -> bool {
        self.token_hash == owner
    }
    pub(super) fn bind(&mut self, key: &str, target: Arc<downloads::Stream>) {
        self.stream = Some((key.to_owned(), target));
    }
    fn active(&self) -> Result<(), ApiError> {
        let shelf = self.shelf.upgrade().ok_or_else(missing)?;
        if let Some((key, _)) = &self.stream {
            shelf.streams.get(&self.key(key))?;
        }
        Ok(())
    }

    pub(super) async fn check(&self) -> Result<(), ApiError> {
        if !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM users u JOIN tokens t ON u.id=t.user_id
             WHERE u.id=? AND t.token_hash=? AND t.scope='full' AND u.is_admin=1)",
        )
        .bind(self.user)
        .bind(&self.token_hash)
        .fetch_one(&self.pool)
        .await?
        {
            return Err(missing());
        }
        self.active()
    }
    async fn recheck(&self, checked: &mut Instant) -> io::Result<()> {
        if self.stream.is_some() {
            self.active().map_err(|_| io::ErrorKind::PermissionDenied)?;
        }
        if checked.elapsed() >= Duration::from_secs(1) {
            self.check()
                .await
                .map_err(|_| io::ErrorKind::PermissionDenied)?;
            *checked = Instant::now();
        }
        Ok(())
    }
    pub(super) fn guard(self, response: Response) -> Response {
        let (parts, body) = response.into_parts();
        let initial = (self, body.into_data_stream(), Instant::now());
        let stream = try_unfold(initial, |(lease, mut source, mut checked)| async move {
            lease.recheck(&mut checked).await?;
            let Some(chunk) = source.next().await else {
                return Ok::<_, io::Error>(None);
            };
            lease.recheck(&mut checked).await?;
            Ok(Some((
                chunk.map_err(io::Error::other)?,
                (lease, source, checked),
            )))
        });
        Response::from_parts(parts, Body::from_stream(stream))
    }
}
