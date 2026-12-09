//! Reading the server: its users, and each one's movies, series and episodes.

use super::*;

/// What Jellyfin has an item as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Series,
    Episode,
}

/// One Jellyfin item, with what one user did with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    /// Its name, for the report only.
    pub name: String,
    pub year: Option<i64>,
    pub tmdb: Option<i64>,
    /// An episode's series, by its Jellyfin id.
    pub series: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub played: bool,
    pub play_count: i64,
    pub position_seconds: f64,
    pub runtime_seconds: Option<f64>,
    pub favourite: bool,
    /// When it was last played, in seconds since 1970.
    pub last_played: Option<i64>,
}

impl Item {
    /// Whether the user did anything with it.
    pub(super) fn done_with(&self) -> bool {
        self.played || self.position_seconds > 0.0 || self.favourite
    }

    /// An item of the listing, when it's a movie, series or episode.
    fn from_json(value: &Value) -> Option<Self> {
        let kind = match value["Type"].as_str()? {
            "Movie" => Kind::Movie,
            "Series" => Kind::Series,
            "Episode" => Kind::Episode,
            _ => return None,
        };
        let data = &value["UserData"];
        let seconds = |ticks: &Value| {
            ticks
                .as_f64()
                .map(|t| t / TICKS_PER_SECOND)
                .filter(|s| s.is_finite() && *s > 0.0 && *s <= MAX_SECONDS)
        };
        let tmdb = value["ProviderIds"]
            .as_object()
            .and_then(|ids| {
                ids.iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("tmdb"))
            })
            .and_then(|(_, id)| id.as_str())
            .and_then(|id| id.trim().parse::<i64>().ok())
            .filter(|id| *id > 0);
        Some(Self {
            id: jellyfin_id(value["Id"].as_str()?),
            kind,
            name: value["Name"].as_str().unwrap_or_default().to_owned(),
            year: value["ProductionYear"].as_i64(),
            tmdb,
            series: value["SeriesId"].as_str().map(jellyfin_id),
            season: value["ParentIndexNumber"].as_i64(),
            episode: value["IndexNumber"].as_i64(),
            played: data["Played"].as_bool().unwrap_or(false),
            play_count: data["PlayCount"].as_i64().unwrap_or(0).max(0),
            position_seconds: seconds(&data["PlaybackPositionTicks"]).unwrap_or(0.0),
            runtime_seconds: seconds(&value["RunTimeTicks"]),
            favourite: data["IsFavorite"].as_bool().unwrap_or(false),
            last_played: data["LastPlayedDate"].as_str().and_then(unix_seconds),
        })
    }
}

/// Seconds since 1970 of an ISO 8601 moment in UTC as Jellyfin writes them
/// (`2024-05-03T21:14:07.1234567Z`); none for anything else.
pub(super) fn unix_seconds(text: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if !separators
        .iter()
        .all(|(at, c)| text.as_bytes().get(*at) == Some(c))
    {
        return None;
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let fits = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 61;
    fits.then(|| {
        crate::backup::dates::days_from_civil(year, month, day) * 86_400
            + hour * 3_600
            + minute * 60
            + second
    })
}

/// The server's users: Jellyfin id and name.
///
/// # Errors
///
/// When the server can't be asked, or answers otherwise than with a list of users.
pub async fn users(client: &Client) -> anyhow::Result<Vec<(String, String)>> {
    let answer = client.json(&["Users"], &[]).await.map_err(|f| {
        anyhow::anyhow!("couldn't list the Jellyfin server's users: {}", f.reason())
    })?;
    let list = answer
        .as_array()
        .context("the Jellyfin server's users aren't a list")?;
    Ok(list
        .iter()
        .filter_map(|u| {
            Some((
                jellyfin_id(u["Id"].as_str()?),
                u["Name"].as_str().unwrap_or_default().to_owned(),
            ))
        })
        .collect())
}

/// Every movie, series and episode on the server with what `user` did with it, a page at a
/// time; the series whatever was done with them, the rest only what something was done with.
///
/// # Errors
///
/// When a page can't be had or isn't a listing.
pub async fn items(client: &Client, user: &str) -> anyhow::Result<Vec<Item>> {
    let mut found = Vec::new();
    let mut start = 0_usize;
    loop {
        let (start_text, page_text) = (start.to_string(), PAGE.to_string());
        let query = [
            ("userId", user),
            ("IncludeItemTypes", "Movie,Series,Episode"),
            ("Recursive", "true"),
            ("Fields", "ProviderIds"),
            ("EnableUserData", "true"),
            ("SortBy", "SortName"),
            ("StartIndex", start_text.as_str()),
            ("Limit", page_text.as_str()),
        ];
        let answer = client
            .json(&["Items"], &query)
            .await
            .map_err(|f| anyhow::anyhow!("couldn't list a user's items: {}", f.reason()))?;
        let page = answer["Items"]
            .as_array()
            .context("the Jellyfin server's items aren't a list")?;
        let total = answer["TotalRecordCount"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0);
        found.extend(
            page.iter()
                .filter_map(Item::from_json)
                .filter(|i| i.kind == Kind::Series || i.done_with()),
        );
        start += page.len();
        if page.is_empty() || start >= total {
            return Ok(found);
        }
    }
}
