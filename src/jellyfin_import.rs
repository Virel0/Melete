//! `melete import jellyfin`: each person's video history from the Jellyfin server Melete
//! replaces, read once from its API while it still runs: movies and episodes watched, where
//! each was stopped, and favourite movies and series.
//!
//! The server's address is given on the command line; its API key (an admin's, made under
//! Dashboard → API Keys) is read from `--key-file <path>`, else from `MELETE_IMPORT_JELLYFIN_KEY`,
//! never from the command line, and kept nowhere (`crate::jellyfin`). Users are mapped by hand,
//! Jellyfin user id to Melete name, and every user on the server must be mapped or skipped;
//! none is created.
//!
//! A title is found by its TMDB id, as Melete matched it, and an episode by its series' TMDB id
//! with its season and episode numbers; never by name. What isn't found is listed and left. A
//! movie's every present file takes what was done with it, and a multi-episode file what was
//! done with the episode it starts with or any it holds. Nothing goes back: a file Melete has
//! as watched stays so, a position Melete has further along stays, and a play count only rises,
//! so running it twice changes nothing more. Episodes have no favourites in Melete, so those
//! are counted and left.
//!
//! Without `--apply` nothing is written: it reports what it would do.

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::{Context, bail};
use serde_json::Value;
use sqlx::SqlitePool;

use crate::aoide::import::KEY_VARIABLE;
use crate::db::unix_now;
use crate::jellyfin::Client;

mod applying;
mod planning;
mod reading;
mod reporting;

pub use applying::*;
pub use planning::*;
pub use reading::*;
pub use reporting::*;

/// How to run the import, shown when its arguments don't parse.
pub const USAGE: &str = "melete import jellyfin <address> [--user <jellyfin-id>=<name>]... [--skip-user <jellyfin-id>]... [--key-file <path>] [--apply]";

/// Items asked for in one request.
const PAGE: usize = 500;

/// Jellyfin counts time in ticks of 100 nanoseconds.
const TICKS_PER_SECOND: f64 = 10_000_000.0;

/// The longest position or running time kept, as progress reports allow: a week.
const MAX_SECONDS: f64 = 7.0 * 24.0 * 60.0 * 60.0;

/// What `melete import jellyfin` was asked to do.
#[derive(Debug, Default)]
pub struct Request {
    /// The Jellyfin server's address, e.g. `http://192.168.1.10:8096`.
    pub address: String,
    /// Jellyfin user id (32 lowercase hex digits) to Melete username.
    pub users: HashMap<String, String>,
    /// Jellyfin user ids whose history is left out.
    pub skipped: HashSet<String>,
    /// A file holding the server's API key; without one, it's read from [`KEY_VARIABLE`].
    pub key_file: Option<String>,
    /// Whether to write; without it the import only reports what it would do.
    pub apply: bool,
}

/// Jellyfin shows ids with and without dashes, in either case.
fn jellyfin_id(text: &str) -> String {
    text.replace('-', "").to_ascii_lowercase()
}

/// Reads `melete import jellyfin`'s arguments (after `jellyfin`).
///
/// # Errors
///
/// Fails, with the usage, when the address is missing or a flag is unknown; and when a flag has
/// no value, or `--user`'s value has no `=`.
pub fn parse(args: &[&str]) -> anyhow::Result<Request> {
    let [address, flags @ ..] = args else {
        bail!("{USAGE}");
    };
    if address.starts_with("--") {
        bail!("{USAGE}");
    }
    let mut request = Request {
        address: (*address).to_owned(),
        ..Request::default()
    };
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match *flag {
            "--apply" => request.apply = true,
            "--user" => {
                let pair = flags.next().context("--user needs <jellyfin-id>=<name>")?;
                let (id, name) = pair
                    .split_once('=')
                    .context("--user needs <jellyfin-id>=<name>")?;
                request.users.insert(jellyfin_id(id), name.to_owned());
            }
            "--skip-user" => {
                let id = flags
                    .next()
                    .context("--skip-user needs a Jellyfin user id")?;
                request.skipped.insert(jellyfin_id(id));
            }
            "--key-file" => {
                let path = flags.next().context("--key-file needs a path")?;
                request.key_file = Some((*path).to_owned());
            }
            // A stray value isn't repeated: it may be a key typed where it doesn't belong.
            other if other.starts_with("--") => bail!("unknown option {other:?}\n{USAGE}"),
            _ => bail!("an argument here isn't an option (it isn't repeated)\n{USAGE}"),
        }
    }
    Ok(request)
}

/// A client for the server, with its API key from the file named or else from
/// [`KEY_VARIABLE`] in `env`.
///
/// # Errors
///
/// When there's no key, the file can't be read, or the address or key can't be used. The
/// errors never hold the key.
pub fn client(request: &Request, env: &dyn Fn(&str) -> Option<String>) -> anyhow::Result<Client> {
    let key = match &request.key_file {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|err| anyhow::anyhow!("couldn't read the key file {path}: {}", err.kind()))?,
        None => env(KEY_VARIABLE).with_context(|| {
            format!("the import needs the server's API key: set {KEY_VARIABLE}, or pass --key-file <path>")
        })?,
    };
    let key = crate::config::Secret::new(key.trim());
    Client::new(&request.address, &key)
}

/// `melete import jellyfin …`, inside the container.
pub async fn run(melete: &SqlitePool, args: &[&str]) -> anyhow::Result<()> {
    let request = parse(args)?;
    let env = |name: &str| std::env::var(name).ok();
    let client = client(&request, &env)?;
    let plan = plan(melete, &client, &request).await?;
    print!("{}", report(&plan));
    if request.apply {
        apply(melete, &plan).await?;
        println!("Imported.");
    } else {
        println!("Nothing written. Run again with --apply to import.");
    }
    Ok(())
}

/// Reads the server's users and each mapped one's items, and plans what to write.
///
/// # Errors
///
/// When the server can't be read, a user isn't mapped or skipped, or Melete's database can't be
/// read.
pub async fn plan(melete: &SqlitePool, client: &Client, request: &Request) -> anyhow::Result<Plan> {
    let on_server = users(client).await?;
    let mut plan = Plan::default();
    for (jellyfin_id, jellyfin_name, melete_name, melete_id) in
        mapped(melete, request, &on_server).await?
    {
        let items = items(client, &jellyfin_id).await?;
        let mut person = plan_person(melete, melete_id, &items).await?;
        person.jellyfin_name = jellyfin_name;
        person.melete_name = melete_name;
        plan.people.push(person);
    }
    Ok(plan)
}

#[cfg(test)]
mod tests;
