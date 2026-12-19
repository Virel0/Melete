//! Approving a book request: placing it where the book request defaults say (or the approver
//! chooses) and putting it on the wanted list, or adding what it asks for to what's wanted
//! there already.

use super::*;

/// The work key a library scan gives a book: its first author and title, folded.
pub fn book_key(author: &str, title: &str) -> String {
    format!("name:{}\u{1f}{}", fold(author), fold(title))
}

/// Where a request's book goes: the kind of library, and the defaults' kind.
fn destination(asked: &Asked) -> (&'static str, &'static str) {
    match (asked.kind, asked.manga) {
        ("book", _) => ("books", "books"),
        ("audiobook", _) => ("audiobooks", "audiobooks"),
        (_, Some(true)) => ("comics", "manga"),
        _ => ("comics", "comics"),
    }
}

/// What's on the wanted list for it already: the request's column and the wanted row's id.
pub(crate) async fn wanted(
    pool: &SqlitePool,
    asked: &Asked,
) -> sqlx::Result<Option<(&'static str, i64)>> {
    let found: Option<i64> = match &asked.author {
        Some(author) => {
            sqlx::query_scalar("SELECT id FROM wanted_books WHERE kind = ? AND key = ?")
                .bind(asked.kind)
                .bind(book_key(author, &asked.title))
                .fetch_optional(pool)
                .await?
        }
        None => {
            sqlx::query_scalar("SELECT id FROM wanted_comics WHERE key = ? OR mu_series_id = ?")
                .bind(fold(&asked.title))
                .bind(asked.mu_series_id)
                .fetch_optional(pool)
                .await?
        }
    };
    let column = match asked.kind {
        "comic" => "wanted_comic_id",
        _ => "wanted_book_id",
    };
    Ok(found.map(|id| (column, id)))
}

/// Why `choice` doesn't fit a book request, if it doesn't: only where it goes, whether it's
/// monitored and whether it's searched for at once are chosen for a book.
pub fn misfit(choice: &Choice) -> Option<String> {
    (choice.profile_id.is_some() || choice.music_profile_id.is_some() || choice.seasons.is_some())
        .then(|| {
            "a book, audiobook or comic takes only library_id, monitored and search_now".into()
        })
}

#[derive(sqlx::FromRow)]
struct Kept {
    kind: String,
    state: String,
    title: String,
    author: Option<String>,
    isbn: Option<String>,
    ol_work_id: Option<String>,
    mu_series_id: Option<i64>,
    language: Option<String>,
    volumes: Option<String>,
    from_volume: Option<String>,
    follow: Option<bool>,
    manga: Option<bool>,
    colour: Option<String>,
}

/// A request as kept, read back as asked for.
async fn read(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<(String, Asked)>> {
    let kept: Option<Kept> = sqlx::query_as(
        "SELECT kind, state, title, author, isbn, ol_work_id, mu_series_id, language, volumes,
             from_volume, follow, manga, colour
         FROM requests WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(kept) = kept else {
        return Ok(None);
    };
    let Some(&kind) = KINDS.iter().find(|k| **k == kept.kind) else {
        anyhow::bail!("request {id} isn't for a book");
    };
    let volumes: Option<Vec<String>> = kept
        .volumes
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?;
    let isbns = match &kept.ol_work_id {
        Some(id) => crate::open_library::kept(pool, id)
            .await?
            .map(|w| w.isbns)
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let asked = Asked {
        kind,
        title: kept.title,
        author: kept.author,
        isbn: kept.isbn,
        ol_work_id: kept.ol_work_id,
        isbns,
        mu_series_id: kept.mu_series_id,
        language: kept.language,
        volumes: volumes.map(|v| v.iter().filter_map(|n| Number::parse(n)).collect()),
        from_volume: kept.from_volume.as_deref().and_then(Number::parse),
        follow: kept.follow,
        manga: kept.manga,
        colour: kept.colour,
    };
    Ok(Some((kept.state, asked)))
}

/// Approves book request `id`, `by` an admin or (None) at once: it joins the wanted list where
/// `choice` or the defaults say, or what it asks for is added to what's wanted already.
pub async fn approve_request(
    pool: &SqlitePool,
    id: i64,
    by: Option<i64>,
    choice: &Choice,
) -> anyhow::Result<Result<(), Refused>> {
    let Some((state, asked)) = read(pool, id).await? else {
        return Ok(Err(Refused::NotFound));
    };
    if state != "requested" {
        return Ok(Err(Refused::Decided));
    }
    if let Some(why) = misfit(choice) {
        return Ok(Err(Refused::Invalid(why)));
    }
    let (column, wanted_id) = match wanted(pool, &asked).await? {
        Some((column, wanted_id)) => {
            if column == "wanted_comic_id" {
                widen(pool, wanted_id, &asked).await?;
            }
            (column, wanted_id)
        }
        None => {
            let library = match place(pool, &asked, choice).await? {
                Ok(library) => library,
                Err(refused) => return Ok(Err(refused)),
            };
            want(pool, &asked, library).await?
        }
    };
    if column == "wanted_book_id" {
        keep_editions(pool, wanted_id, &asked).await?;
    }
    if let Some(monitored) = choice.monitored {
        let table = match column {
            "wanted_comic_id" => "wanted_comics",
            _ => "wanted_books",
        };
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET monitored = ? WHERE id = ?"
        )))
        .bind(monitored)
        .bind(wanted_id)
        .execute(pool)
        .await?;
    }
    requests::decided(pool, id, column, wanted_id, by).await
}

/// The library a new wanted book goes in: the approver's choice, else the defaults for its
/// kind, else (for manga) the one comics library of the manga category, else comics'
/// defaults, else the only library of its kind.
async fn place(
    pool: &SqlitePool,
    asked: &Asked,
    choice: &Choice,
) -> anyhow::Result<Result<i64, Refused>> {
    let (library_kind, defaults) = destination(asked);
    let set = |kind: &'static str| async move {
        sqlx::query_scalar::<_, Option<i64>>(
            "SELECT library_id FROM book_request_defaults WHERE kind = ?",
        )
        .bind(kind)
        .fetch_optional(pool)
        .await
        .map(Option::flatten)
    };
    let mut library = choice.library_id;
    if library.is_none() {
        library = set(defaults).await?;
    }
    let all: Vec<(i64, Option<String>)> =
        sqlx::query_as("SELECT id, category FROM libraries WHERE kind = ? ORDER BY id")
            .bind(library_kind)
            .fetch_all(pool)
            .await?;
    if library.is_none() && defaults == "manga" {
        let manga: Vec<i64> = all
            .iter()
            .filter(|(_, c)| c.as_deref() == Some("manga"))
            .map(|(id, _)| *id)
            .collect();
        library = match manga.as_slice() {
            [one] => Some(*one),
            _ => set("comics").await?,
        };
    }
    if let Some(id) = library {
        if !all.iter().any(|(each, _)| *each == id) {
            return Ok(Err(Refused::Invalid(format!(
                "library {id} isn't a {library_kind} library"
            ))));
        }
        return Ok(Ok(id));
    }
    match all.as_slice() {
        [(one, _)] => Ok(Ok(*one)),
        [] => Ok(Err(Refused::NoLibrary(format!(
            "there's no {library_kind} library to put it in"
        )))),
        _ => Ok(Err(Refused::NoLibrary(format!(
            "there's more than one {library_kind} library; choose one, or set where approved {defaults} go"
        )))),
    }
}

/// Puts what's asked for on the wanted list in `library`, monitored: its column and row id.
async fn want(
    pool: &SqlitePool,
    asked: &Asked,
    library: i64,
) -> anyhow::Result<(&'static str, i64)> {
    if let Some(author) = &asked.author {
        let id = sqlx::query_scalar(
            "INSERT INTO wanted_books (kind, title, author, key, isbn, language, library_id,
                 monitored, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, 1, ?) RETURNING id",
        )
        .bind(asked.kind)
        .bind(&asked.title)
        .bind(author)
        .bind(book_key(author, &asked.title))
        .bind(&asked.isbn)
        .bind(&asked.language)
        .bind(library)
        .bind(unix_now())
        .fetch_one(pool)
        .await?;
        return Ok(("wanted_book_id", id));
    }
    let wants = match (&asked.volumes, &asked.from_volume) {
        (Some(_), _) => "listed",
        (_, Some(_)) => "from",
        _ => "all",
    };
    let mut tx = crate::db::write(pool).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO wanted_comics (title, key, manga, colour, language, library_id, monitored,
             wants, from_volume, from_order, follow_new, added_at, mu_series_id, volumes_known)
         VALUES (?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?, ?, ?,
             (SELECT volumes FROM mangaupdates_series WHERE id = ?12)) RETURNING id",
    )
    .bind(&asked.title)
    .bind(fold(&asked.title))
    .bind(asked.manga.unwrap_or(false))
    .bind(&asked.colour)
    .bind(&asked.language)
    .bind(library)
    .bind(wants)
    .bind(asked.from_volume.as_ref().map(|n| &n.text))
    .bind(asked.from_volume.as_ref().map(|n| n.value))
    .bind(asked.follow.unwrap_or(false))
    .bind(unix_now())
    .bind(asked.mu_series_id)
    .fetch_one(&mut *tx)
    .await?;
    add_volumes(&mut tx, id, asked).await?;
    tx.commit().await?;
    Ok(("wanted_comic_id", id))
}

/// Keeps with a wanted book the Open Library work a request named, when it has none yet, and
/// the ISBNs it was asked for by: what a download is checked against.
async fn keep_editions(pool: &SqlitePool, book_id: i64, asked: &Asked) -> sqlx::Result<()> {
    let mut tx = crate::db::write(pool).await?;
    sqlx::query("UPDATE wanted_books SET ol_work_id = coalesce(ol_work_id, ?) WHERE id = ?")
        .bind(&asked.ol_work_id)
        .bind(book_id)
        .execute(&mut *tx)
        .await?;
    for isbn in asked.isbn.iter().chain(&asked.isbns) {
        sqlx::query("INSERT OR IGNORE INTO wanted_book_isbns (wanted_book_id, isbn) VALUES (?, ?)")
            .bind(book_id)
            .bind(isbn)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

/// Adds what a request asks for to a comic wanted already: all of it, volumes from an earlier
/// one on, or more volumes listed. Nothing wanted already stops being wanted.
async fn widen(pool: &SqlitePool, comic_id: i64, asked: &Asked) -> anyhow::Result<()> {
    let mut tx = crate::db::write(pool).await?;
    match (&asked.volumes, &asked.from_volume) {
        (Some(_), _) => add_volumes(&mut tx, comic_id, asked).await?,
        (_, Some(from)) => {
            sqlx::query(
                "UPDATE wanted_comics SET wants = 'from', from_volume = ?, from_order = ?
                 WHERE id = ? AND (wants = 'listed' OR (wants = 'from' AND from_order > ?))",
            )
            .bind(&from.text)
            .bind(from.value)
            .bind(comic_id)
            .bind(from.value)
            .execute(&mut *tx)
            .await?;
        }
        _ => {
            sqlx::query(
                "UPDATE wanted_comics SET wants = 'all', from_volume = NULL, from_order = NULL
                 WHERE id = ?",
            )
            .bind(comic_id)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query("UPDATE wanted_comics SET mu_series_id = coalesce(mu_series_id, ?) WHERE id = ?")
        .bind(asked.mu_series_id)
        .bind(comic_id)
        .execute(&mut *tx)
        .await?;
    if asked.follow == Some(true) {
        sqlx::query("UPDATE wanted_comics SET follow_new = 1 WHERE id = ?")
            .bind(comic_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Wants each volume a request lists.
async fn add_volumes(
    tx: &mut sqlx::SqliteConnection,
    comic_id: i64,
    asked: &Asked,
) -> sqlx::Result<()> {
    for number in asked.volumes.iter().flatten() {
        sqlx::query(
            "INSERT INTO wanted_comic_volumes (comic_id, number, number_order) VALUES (?, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(comic_id)
        .bind(&number.text)
        .bind(number.value)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}
