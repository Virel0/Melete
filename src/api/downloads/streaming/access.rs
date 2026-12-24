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
            shelf: Arc::downgrade(&state.watch),
        })
    }
    pub(super) fn key(&self, id: &str) -> Session {
        (self.token_hash.clone(), id.to_owned())
    }

    pub(super) async fn check(&self) -> Result<(), ApiError> {
        if self.shelf.upgrade().is_none()
            || !sqlx::query_scalar::<_, bool>(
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
        Ok(())
    }
    async fn recheck(&self, checked: &mut Instant) -> io::Result<()> {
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
