//! Reading keys: one per e-reader, made and revoked by its person, for KOReader's progress sync
//! and OPDS catalogues. A reader signs in with the user name and its key, never the account's
//! password, and a key reaches only those routes. KOReader sends the MD5 of what's typed as its
//! password (as lowercase hex) and an OPDS reader the key itself over HTTP Basic, so what's kept
//! is the SHA-256 of that MD5: either form is checked against it, and the key itself is never
//! stored. A key is 20 random characters (about 116 bits), so the MD5 in between costs nothing.

use md5::Md5;

use super::*;

/// A reading key as its person's list shows it; the key itself is shown once, when it's made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct ReadingKey {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// The MD5 of `key` as lowercase hex: what KOReader sends for it.
pub fn key_md5(key: &str) -> String {
    Md5::digest(key.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What's kept of a key, from its MD5 as KOReader sends it.
fn kept_hash(md5_hex: &str) -> Vec<u8> {
    Sha256::digest(md5_hex.to_ascii_lowercase().as_bytes()).to_vec()
}

/// Makes a reading key named `name` for the user; its row and the key, which isn't kept.
pub async fn make_reading_key(
    pool: &SqlitePool,
    user_id: i64,
    name: &str,
) -> anyhow::Result<(ReadingKey, String)> {
    let key = generate_password()?;
    let made: ReadingKey = sqlx::query_as(
        "INSERT INTO reading_keys (user_id, name, key_hash, created_at) VALUES (?, ?, ?, ?)
         RETURNING id, name, created_at, last_used_at",
    )
    .bind(user_id)
    .bind(name)
    .bind(kept_hash(&key_md5(&key)))
    .bind(unix_now())
    .fetch_one(pool)
    .await?;
    Ok((made, key))
}

/// The user's reading keys, newest first.
pub async fn reading_keys(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<ReadingKey>> {
    sqlx::query_as(
        "SELECT id, name, created_at, last_used_at FROM reading_keys WHERE user_id = ?
         ORDER BY created_at DESC, id DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// Revokes the user's reading key `id`; whether there was one.
pub async fn revoke_reading_key(pool: &SqlitePool, user_id: i64, id: i64) -> sqlx::Result<bool> {
    Ok(
        sqlx::query("DELETE FROM reading_keys WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(user_id)
            .execute(pool)
            .await?
            .rows_affected()
            == 1,
    )
}

/// The user named `username` (in any case) when `md5_hex` is the MD5 of one of their reading
/// keys, with the key's id; the key is noted as used.
pub async fn reader_of(
    pool: &SqlitePool,
    username: &str,
    md5_hex: &str,
) -> anyhow::Result<Option<(User, i64)>> {
    let row: Option<(i64, String, bool, i64, Option<i64>)> = sqlx::query_as(
        "SELECT u.id, u.username, u.is_admin, k.id, k.last_used_at
         FROM reading_keys k JOIN users u ON u.id = k.user_id
         WHERE k.key_hash = ? AND u.username = ? COLLATE NOCASE",
    )
    .bind(kept_hash(md5_hex))
    .bind(username)
    .fetch_optional(pool)
    .await?;
    let Some((id, username, is_admin, key_id, last_used)) = row else {
        return Ok(None);
    };
    let now = unix_now();
    if last_used.is_none_or(|t| now - t >= LAST_USED_RESOLUTION) {
        sqlx::query("UPDATE reading_keys SET last_used_at = ? WHERE id = ?")
            .bind(now)
            .bind(key_id)
            .execute(pool)
            .await?;
    }
    let user = User {
        id,
        username,
        is_admin,
    };
    Ok(Some((user, key_id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn a_keys_md5_is_lowercase_hex() {
        // RFC 1321's own example.
        assert_eq!(key_md5("abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[tokio::test]
    async fn a_key_signs_its_person_in_by_its_md5_and_nothing_else_does() {
        let pool = db::open_in_memory().await;
        let (alice, password) = testing::user_with_password(&pool, "alice", false).await;
        let (made, key) = make_reading_key(&pool, alice.id, "Kobo").await.unwrap();
        assert_eq!(key.len(), 20);
        let reader = reader_of(&pool, "ALICE", &key_md5(&key)).await.unwrap();
        assert_eq!(reader.map(|(u, k)| (u.id, k)), Some((alice.id, made.id)));
        // Upper-case hex is the same MD5.
        let upper = key_md5(&key).to_ascii_uppercase();
        assert!(reader_of(&pool, "alice", &upper).await.unwrap().is_some());
        // The account's password isn't a reading key, nor is another user's name with the key.
        let refused = [
            ("alice", key_md5(&password)),
            ("bob", key_md5(&key)),
            ("alice", key.clone()),
        ];
        for (name, md5) in refused {
            assert!(
                reader_of(&pool, name, &md5).await.unwrap().is_none(),
                "{name}"
            );
        }
        let listed = reading_keys(&pool, alice.id).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].last_used_at.is_some(), "noted as used");
        assert!(revoke_reading_key(&pool, alice.id, made.id).await.unwrap());
        assert!(
            reader_of(&pool, "alice", &key_md5(&key))
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_new_password_revokes_reading_keys_and_only_the_owner_revokes_one() {
        let pool = db::open_in_memory().await;
        let alice = testing::user(&pool, "alice", false).await;
        let bob = testing::user(&pool, "bob", false).await;
        let (made, key) = make_reading_key(&pool, alice.id, "Kobo").await.unwrap();
        assert!(!revoke_reading_key(&pool, bob.id, made.id).await.unwrap());
        set_password(&pool, alice.id, "a new password".into(), None)
            .await
            .unwrap();
        assert!(
            reader_of(&pool, "alice", &key_md5(&key))
                .await
                .unwrap()
                .is_none()
        );
    }
}
