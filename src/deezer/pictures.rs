//! Pictures of music found on Deezer that isn't in the library: covers and artists' pictures,
//! only with `MELETE_DEEZER_PICTURES` on (and finding music on Deezer). Kept to the terms of
//! release groups' covers ([`crate::search_covers`]): one is served only to a user a search
//! listed it for in the last 30 days, so nobody learns what someone else searched for; at most
//! [`MOST`] are remembered. Each is fetched once from Deezer's image server, which learns which
//! picture and nothing else, and kept until it's forgotten. Browsers and apps never ask Deezer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use crate::search_covers::{MISS_FOR, MOST, SERVED_FOR};

/// The largest picture read; one of this size is about 100 kilobytes.
const MAX_BYTES: usize = 10 * 1024 * 1024;

/// Which picture: `cover-` or `artist-`, and Deezer's hash of it. Made only from those, so it
/// can name a file and be put in an address.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Picture(String);

impl Picture {
    /// The picture `name` says; None unless it's one of Deezer's hashes and what it's of.
    pub fn named(name: &str) -> Option<Self> {
        let (of, hash) = name.split_once('-')?;
        let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        let right = matches!(of, "cover" | "artist") && hash.len() == 32 && hash.bytes().all(hex);
        right.then(|| Self(name.to_owned()))
    }

    /// The picture at an address of Deezer's (`…/images/cover/<hash>/250x250-….jpg`), whose
    /// host is never used; None when there's no picture, which leaves the hash empty.
    pub fn at(address: &str) -> Option<Self> {
        let (_, path) = address.split_once("/images/")?;
        let mut parts = path.split('/');
        Self::named(&format!("{}-{}", parts.next()?, parts.next()?))
    }

    /// Its address on this server.
    pub fn url(&self) -> String {
        format!("/api/v1/music/deezer-pictures/{}", self.0)
    }

    /// Where it and the sizes made from it are kept, under the music covers' folder.
    pub fn folder(&self, covers: &Path) -> PathBuf {
        kept(covers).join(&self.0)
    }
}

fn kept(covers: &Path) -> PathBuf {
    covers.join("deezer-search")
}

impl super::Client {
    /// A picture, 500 pixels wide; None when Deezer has none there, or it isn't one Melete
    /// shows.
    ///
    /// # Errors
    ///
    /// When Deezer's image server can't be asked or answers with an error.
    pub async fn picture(&self, picture: &Picture) -> anyhow::Result<Option<Vec<u8>>> {
        let path = picture.0.replacen('-', "/", 1);
        let url = format!("{}/images/{path}/500x500-000000-80-0-0.jpg", self.images);
        let response = self.http.get(reqwest::Url::parse(&url)?).send().await;
        let response = response.map_err(super::failed)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let bytes = super::body(response, MAX_BYTES).await?;
        Ok(crate::named_covers::client::is_cover(&bytes).then_some(bytes))
    }
}

/// Notes `pictures` as listed for `user`, and gives those they may be offered: all but the ones
/// that couldn't be had when they asked lately; none while the setting is off. Nothing is
/// fetched here; past [`MOST`], the forgetting is woken.
pub async fn offer(
    pool: &SqlitePool,
    pictures: &HashSet<Picture>,
    user: i64,
    now: i64,
) -> anyhow::Result<HashSet<Picture>> {
    if pictures.is_empty() || !crate::settings::deezer_pictures(pool).await? {
        return Ok(HashSet::new());
    }
    let names: Vec<&str> = pictures.iter().map(|p| p.0.as_str()).collect();
    let listed: Vec<(String, i64)> = sqlx::query_as(
        "INSERT INTO deezer_pictures (picture, user_id, listed_at)
             SELECT value, ?2, ?3 FROM json_each(?1) WHERE true
         ON CONFLICT (picture, user_id) DO UPDATE SET listed_at = excluded.listed_at
         RETURNING picture, coalesce(missed_at, 0)",
    )
    .bind(serde_json::to_string(&names)?)
    .bind(user)
    .bind(now)
    .fetch_all(pool)
    .await?;
    let kept: i64 = sqlx::query_scalar("SELECT count(DISTINCT picture) FROM deezer_pictures")
        .fetch_one(pool)
        .await?;
    crate::picture_listings::over(kept, MOST);
    Ok(listed
        .into_iter()
        .filter(|(_, missed)| *missed < now - MISS_FOR)
        .map(|(name, _)| Picture(name))
        .collect())
}

/// Whether the picture route may fetch and serve `picture` to `user`: the setting on, listed
/// for them in the last 30 days, and not missed when they asked lately.
pub async fn servable(
    pool: &SqlitePool,
    picture: &Picture,
    user: i64,
    now: i64,
) -> anyhow::Result<bool> {
    if !crate::settings::deezer_pictures(pool).await? {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM deezer_pictures WHERE picture = ? AND user_id = ?
             AND listed_at >= ? AND coalesce(missed_at, 0) < ?)",
    )
    .bind(&picture.0)
    .bind(user)
    .bind(now - SERVED_FOR)
    .bind(now - MISS_FOR)
    .fetch_one(pool)
    .await?)
}

/// Whether `picture` is still remembered (not forgotten since it was listed).
pub async fn remembered(pool: &SqlitePool, picture: &Picture) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM deezer_pictures WHERE picture = ?)")
        .bind(&picture.0)
        .fetch_one(pool)
        .await
}

/// Notes that `picture` couldn't be had when `user` asked for it.
pub async fn missed(pool: &SqlitePool, picture: &Picture, user: i64, now: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE deezer_pictures SET missed_at = ? WHERE picture = ? AND user_id = ?")
        .bind(now)
        .bind(&picture.0)
        .bind(user)
        .execute(pool)
        .await?;
    Ok(())
}

/// Forgets pictures past their time, beyond [`MOST`], or all of them when the setting is off,
/// and deletes the files (under `covers`, the music covers' folder) of any not remembered, a
/// deleted user's among them. How many files' folders went.
pub async fn prune(pool: &SqlitePool, covers: &Path, now: i64) -> anyhow::Result<usize> {
    let on = crate::settings::deezer_pictures(pool).await?;
    sqlx::query(
        "DELETE FROM deezer_pictures WHERE NOT ?1 OR listed_at < ?2 OR picture NOT IN (
             SELECT picture FROM deezer_pictures GROUP BY picture
             ORDER BY max(listed_at) DESC, picture LIMIT ?3)",
    )
    .bind(on)
    .bind(now - SERVED_FOR)
    .bind(MOST)
    .execute(pool)
    .await?;
    let mut folders = match tokio::fs::read_dir(kept(covers)).await {
        Ok(folders) => folders,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err.into()),
    };
    let mut gone = 0;
    while let Some(folder) = folders.next_entry().await? {
        let picture = folder.file_name().to_str().and_then(Picture::named);
        let Some(picture) = picture else { continue };
        if !remembered(pool, &picture).await? {
            tokio::fs::remove_dir_all(folder.path()).await?;
            gone += 1;
        }
    }
    Ok(gone)
}

#[cfg(test)]
mod tests;
