//! The account, import, backup and restore commands, run inside the container: `docker exec melete melete …`
//! (a restore with Melete stopped, through `docker compose run`).

use anyhow::{Context, bail};

use crate::{aoide, auth, backup, two_factor};

pub(crate) const USAGE: &str = "usage:
  melete                                  run the server
  melete --help                           show this
  melete user add <name> [--admin]        create a user with a generated password
  melete user reset-password <name> [--remove-second-factor | --keep-second-factor]
                                          set a new generated password and sign the user out everywhere;
                                          asks whether to remove their second factor, when they have one
  melete healthcheck                      whether the running server answers (the image's healthcheck)
  melete firewall off                     turn Melete's firewall off, for when it shuts you out; what it allows
                                          is kept, and a running server goes by it once restarted
  melete backup                           copy the database into the data folder's backups
  melete restore [<copy>]                 list the copies, or put one in place of the database, with
                                          Melete stopped (docker compose run --rm melete melete restore <copy>)
  melete secrets clear                    with Melete stopped, clear the stored secrets the data folder's
                                          secrets.key can't open (services' settings, indexers' keys, search links), to
                                          enter them again
  melete seedbox host-key <host> [port]   show the key the download server presents, to pin it (sends nothing;
                                          through the proxy when its SFTP is set to go through it)
  melete import aoide <aoide-sync.db> [--user <jellyfin-id>=<name>]... [--skip-user <jellyfin-id>]...
                     [--jellyfin <address> [--jellyfin-key-file <path>]] [--apply]
                                          import the Jellyfin aoide-sidecar's sync data (a dry run without --apply);
                                          with --jellyfin, playlists' chosen artwork is fetched from the old server,
                                          its API key read from the file or MELETE_IMPORT_JELLYFIN_KEY
  melete import jellyfin <address> [--user <jellyfin-id>=<name>]... [--skip-user <jellyfin-id>]...
                         [--key-file <path>] [--apply]
                                          import what each person watched, where they stopped and their
                                          favourites from the Jellyfin server at <address> (a dry run without
                                          --apply), its API key read from the file or MELETE_IMPORT_JELLYFIN_KEY";

/// Reads or draws a PDF and exits when that's what `args` ask (see [`crate::books::pdf`]).
/// Run before the log starts: that process's standard output is its answer, and nothing else
/// may be written there (a library's warning, carried into the log, would be).
pub(crate) fn pdf_child(args: &[String]) {
    if let Some(code) = crate::books::pdf::child(args) {
        std::process::exit(code);
    }
}

/// Runs the commands that open nothing and exit: the image's healthcheck (reading or drawing a
/// PDF ends earlier, in [`pdf_child`]). For anything else, notes this program as what draws
/// PDFs and returns.
pub(crate) fn quick_commands(args: &[String]) {
    if matches!(args, [only] if only == "healthcheck") {
        std::process::exit(crate::healthcheck::command());
    }
    if let Ok(exe) = std::env::current_exe() {
        crate::books::pdf::set_renderer(exe);
    }
}

/// Prints the usage, plainly, when the command line asks for it alone (`--help`, `-h` or
/// `help`), saying whether it did.
pub(crate) fn help(args: &[String]) -> bool {
    let asked = matches!(args, [only] if matches!(only.as_str(), "--help" | "-h" | "help"));
    if asked {
        println!("{USAGE}");
    }
    asked
}

/// The proxy's setup for a command that reaches outside (the seedbox's host key): the
/// environment's, with what the web UI saved where it's silent, so one set to go through the
/// proxy doesn't go direct. The database is only read, and needn't exist yet.
pub(crate) async fn proxy_setup() -> anyhow::Result<crate::proxy::Setup> {
    let env = |name: &str| std::env::var(name).ok();
    proxy_setup_in(&crate::config::Config::data_dir_from_env(), &env).await
}

/// [`proxy_setup`] with the database in `data_dir` and `env` for the environment.
async fn proxy_setup_in(
    data_dir: &std::path::Path,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> anyhow::Result<crate::proxy::Setup> {
    let path = data_dir.join("melete.db");
    if !path.exists() {
        return crate::proxy::Setup::from_lookup(&env);
    }
    crate::secrets::startup::load_existing(data_dir)?;
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .read_only(true);
    let pool = sqlx::SqlitePool::connect_with(options)
        .await
        .with_context(|| format!("opening {} to read the proxy's settings", path.display()))?;
    proxy_setup_from(&pool, env).await
}

/// [`proxy_setup`] with the settings saved in `pool` and `env` for the environment.
async fn proxy_setup_from(
    pool: &sqlx::SqlitePool,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
) -> anyhow::Result<crate::proxy::Setup> {
    crate::firewall::load_existing(pool)
        .await
        .context("reading the firewall's rules")?;
    let stored = crate::settings::stored(pool)
        .await
        .context("reading the proxy's settings")?;
    crate::proxy::Setup::from_lookup(&crate::settings::lookup(&stored, env))
}

/// Whether this is `melete firewall off`, which has to work when the rules can't be read.
pub(crate) fn turns_the_firewall_off(args: &[String]) -> bool {
    matches!(args, [firewall, off] if firewall == "firewall" && off == "off")
}

/// Account commands, run inside the container: `docker exec melete melete user add <name> --admin`.
pub(crate) async fn run_command(pool: &sqlx::SqlitePool, args: &[String]) -> anyhow::Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["user", "add", name, flags @ ..] if matches!(flags, [] | ["--admin"]) => {
            if let Err(rule) = auth::validate_username(name) {
                bail!("{rule}");
            }
            let password = auth::generate_password()?;
            let is_admin = !flags.is_empty();
            if auth::create_user(pool, name, password.clone(), is_admin)
                .await?
                .is_none()
            {
                bail!("the username {name:?} is taken");
            }
            let role = if is_admin { "admin" } else { "user" };
            println!("Created {role} {name}. Password: {password}");
            println!("Sign in and change it with PUT /api/v1/me/password.");
        }
        ["firewall", "off"] => {
            let off = crate::firewall::Change {
                on: Some(false),
                ..Default::default()
            };
            crate::firewall::change(pool, off).await?;
            println!("Melete's firewall is off. Restart Melete if it's running.");
        }
        ["user", "reset-password", name, flags @ ..] => {
            let Some(second_factor) = SecondFactor::from_flags(flags) else {
                bail!("{USAGE}");
            };
            let (user, password, second_factor) =
                reset_password(pool, name, second_factor, ask_on_terminal).await?;
            println!("New password for {}: {password}", user.username);
            println!("All of their sessions and API keys were signed out.");
            println!("A sign-in lockout already running ends within 15 minutes.");
            match second_factor {
                Outcome::NoneOn => {}
                Outcome::Removed => println!(
                    "Their two-factor sign-in was removed: the password alone signs in now."
                ),
                Outcome::Kept => {
                    println!(
                        "Their two-factor sign-in stays on: signing in still asks for a code."
                    );
                    println!("To remove it, run this again with --remove-second-factor.");
                }
            }
        }
        ["import", "aoide", rest @ ..] => aoide::import::run(pool, rest).await?,
        ["import", "jellyfin", rest @ ..] => crate::jellyfin_import::run(pool, rest).await?,
        ["backup"] => {
            let data_dir = crate::config::Config::data_dir_from_env();
            let copy = backup::by_hand(pool, &data_dir).await?;
            let path = backup::folder(&data_dir)?.join(&copy.file);
            println!(
                "Copied the database to {} ({} bytes).",
                path.display(),
                copy.bytes
            );
            println!("It's kept until you remove it.");
            say_key_apart(&data_dir);
        }
        ["secrets", "clear"] => clear_secrets(pool).await?,
        _ => bail!("{USAGE}"),
    }
    Ok(())
}

/// Says that a copy holds secrets sealed with the key file, which it doesn't hold.
fn say_key_apart(data_dir: &std::path::Path) {
    println!(
        "Its secrets (services' keys and passwords, indexers' keys, two-factor sign-in, search links) are sealed with {}, which no copy holds: keep that file, and back it up apart from the database.",
        data_dir.join(crate::secrets::KEY_FILE).display()
    );
}

/// `melete secrets clear`: clears the stored secrets the key can't open, with no server
/// running, and says what was cleared and what's left to do.
async fn clear_secrets(pool: &sqlx::SqlitePool) -> anyhow::Result<()> {
    let data_dir = crate::config::Config::data_dir_from_env();
    let _lock = backup::restore::lock(&data_dir)?;
    let cleared = crate::secrets::recovery::clear(pool, &data_dir).await?;
    let key = data_dir.join(crate::secrets::KEY_FILE);
    if cleared.is_empty() {
        println!(
            "Every stored secret opens with {}: nothing was cleared.",
            key.display()
        );
        return Ok(());
    }
    if !cleared.settings.is_empty() {
        let names: Vec<&str> = cleared.settings.iter().map(|(n, _)| n.as_str()).collect();
        println!("Cleared these settings: {}.", names.join(", "));
        println!("Enter them again in Settings, Outside services.");
    }
    if !cleared.indexers.is_empty() {
        let names: Vec<&str> = cleared
            .indexers
            .iter()
            .map(|(_, n, _)| n.as_str())
            .collect();
        println!("Cleared the keys of these indexers: {}.", names.join(", "));
        println!(
            "Import them from Prowlarr again, or remove a feed you added and add it again with its key."
        );
    }
    if !cleared.links.is_empty() {
        println!(
            "Cleared the download links of {} search results; search again to grab them.",
            cleared.links.len()
        );
    }
    if !cleared.setups.is_empty() {
        let names: Vec<&str> = cleared.setups.iter().map(|(_, n)| n.as_str()).collect();
        println!(
            "Removed the unconfirmed two-factor setups of: {}; they can start again from their account.",
            names.join(", ")
        );
    }
    if !cleared.two_factor.is_empty() {
        let names: Vec<&str> = cleared.two_factor.iter().map(|(n, _)| n.as_str()).collect();
        println!(
            "The two-factor sign-in of these users can't be read either: {}.",
            names.join(", ")
        );
        println!(
            "Remove it for each with: melete user reset-password <name> --remove-second-factor"
        );
    }
    Ok(())
}

/// What `user reset-password` does about a second factor the user has on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SecondFactor {
    /// Remove it too: the way back for a lost device.
    Remove,
    /// Leave it on.
    Keep,
    /// Ask, when there's someone at a terminal to answer.
    Ask,
}

/// What `user reset-password` did about a second factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The user had none on.
    NoneOn,
    /// It was removed.
    Removed,
    /// It stays on.
    Kept,
}

impl SecondFactor {
    /// What the command line's flags say; None for flags it doesn't take.
    fn from_flags(flags: &[&str]) -> Option<Self> {
        match flags {
            [] => Some(Self::Ask),
            ["--remove-second-factor"] => Some(Self::Remove),
            ["--keep-second-factor"] => Some(Self::Keep),
            _ => None,
        }
    }
}

/// Sets a new password for `name` and signs them out everywhere; with a second factor on,
/// removes it too when told to or when `ask` says yes. Asked before anything changes, so one
/// run does both. Answers the user, their new password and what happened to the second factor.
pub(crate) async fn reset_password(
    pool: &sqlx::SqlitePool,
    name: &str,
    second_factor: SecondFactor,
    ask: impl FnOnce() -> anyhow::Result<bool>,
) -> anyhow::Result<(auth::User, String, Outcome)> {
    let Some(user) = auth::find_user(pool, name).await? else {
        bail!("no user named {name:?}");
    };
    let has_one = two_factor::is_on(pool, user.id).await?;
    // Told to remove it, a setup still waiting for its first code goes too: its secret may be
    // one the key can't open, and it's worth nothing then.
    let remove = match second_factor {
        SecondFactor::Remove => true,
        SecondFactor::Keep => false,
        SecondFactor::Ask => has_one && ask()?,
    };
    let password = auth::generate_password()?;
    auth::set_password(pool, user.id, password.clone(), None).await?;
    let outcome =
        if remove && two_factor::remove(pool, user.id, two_factor::MadeFrom::Server).await? {
            Outcome::Removed
        } else if remove {
            Outcome::NoneOn
        } else if has_one {
            Outcome::Kept
        } else {
            Outcome::NoneOn
        };
    Ok((user, password, outcome))
}

/// Asks on the terminal whether to remove the user's second factor; no when nobody is there to
/// answer (`docker exec` without `-it`).
fn ask_on_terminal() -> anyhow::Result<bool> {
    use std::io::{BufRead, IsTerminal, Write};
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return Ok(false);
    }
    print!("They have two-factor sign-in on. Remove it too, for a lost device? [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    stdin.lock().read_line(&mut answer)?;
    Ok(says_yes(&answer))
}

/// Whether a typed answer is yes; anything else, an empty line included, is no.
fn says_yes(answer: &str) -> bool {
    matches!(answer.trim(), "y" | "Y" | "yes" | "Yes")
}

/// Runs `melete restore [<copy>]` when that's the command, saying whether it was. It never
/// opens the database the usual way, which would migrate it first.
pub(crate) async fn restore_command(args: &[String]) -> anyhow::Result<bool> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let data_dir = crate::config::Config::data_dir_from_env();
    let folder = data_dir.join(backup::FOLDER);
    match args.as_slice() {
        ["restore"] => {
            let copies = backup::restore::copies(&data_dir)?;
            if copies.is_empty() {
                println!("There are no copies in {}.", folder.display());
                return Ok(true);
            }
            println!("Copies in {}, newest first:", folder.display());
            for (name, bytes, _) in &copies {
                println!("  {name}  ({bytes} bytes)");
            }
            println!("Restore one, with Melete stopped: melete restore <copy>");
        }
        ["restore", chosen] => {
            let restored = backup::restore::restore(&data_dir, chosen, &sqlx::migrate!()).await?;
            say_restored(&data_dir, &restored);
        }
        ["restore", ..] => bail!("{USAGE}"),
        _ => return Ok(false),
    }
    Ok(true)
}

/// Says what a restore did, step by step.
fn say_restored(data_dir: &std::path::Path, restored: &backup::restore::Restored) {
    use backup::restore::Kept;
    let folder = data_dir.join(backup::FOLDER);
    println!(
        "Checked {}: it passes SQLite's integrity check and holds migrations up to {:04}.",
        restored.from.display(),
        restored.version
    );
    match &restored.kept {
        Kept::Nothing => println!("There was no database to keep."),
        Kept::Copied(copy) => println!(
            "Kept the database that was there as {} ({} bytes), until you remove it.",
            folder.join(&copy.file).display(),
            copy.bytes
        ),
        Kept::Moved { files, why } => {
            println!("SQLite couldn't copy the database that was there ({why}),");
            println!(
                "so its files were moved as they were into {}:",
                folder.display()
            );
            for file in files {
                println!("  {file}");
            }
        }
    }
    for file in &restored.removed {
        println!("Removed {}.", data_dir.join(file).display());
    }
    println!(
        "Put the copy in place of {}.",
        data_dir.join("melete.db").display()
    );
    if restored.behind {
        println!(
            "The copy is from an older version: when Melete starts it copies it again, then applies the newer migrations."
        );
    }
    println!(
        "Its stored secrets open only with the {} they were sealed with: keep it in {} (it isn't in any copy), or Melete won't start and says which secrets it can't read.",
        crate::secrets::KEY_FILE,
        data_dir.display()
    );
    println!("Start Melete again to use it.");
}

/// `seedbox host-key <host> [port]`: prints the key the seedbox presents, so it can be pinned.
pub async fn show_seedbox_host_key(args: &[String]) -> anyhow::Result<bool> {
    // Needs no configuration but the proxy's: it's how the seedbox's key is found before it's
    // pinned.
    if let ["seedbox", "host-key", host, rest @ ..] = args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        let port = match rest {
            [] => 22,
            [port] => port
                .parse()
                .with_context(|| format!("{port:?} isn't a port"))?,
            _ => bail!("{}", USAGE),
        };
        crate::proxy::apply(proxy_setup().await?);
        let key = crate::seedbox::host_key(host, port).await?;
        println!("{host}:{port} presents the host key {key}");
        println!(
            "Check it with your download server's provider, then set MELETE_SEEDBOX_HOST_KEY={key}"
        );
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
