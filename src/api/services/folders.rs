//! A read-only suggestion for one admin's form. Never give a stored password
//! to a changed account or host key, including when using unsaved form values.
use super::*;
use crate::{config, deluge, downloads, seedbox};
use axum::extract::rejection::JsonRejection;
use std::time::Duration;

const FIELDS: [&str; 5] = [
    "MELETE_SEEDBOX_HOST",
    "MELETE_SEEDBOX_PORT",
    "MELETE_SEEDBOX_USER",
    "MELETE_SEEDBOX_HOST_KEY",
    "MELETE_SEEDBOX_PASSWORD",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    values: HashMap<String, Option<String>>,
    #[serde(default)]
    check_cleanup: bool,
}

fn invalid() -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        "Check the SFTP host, port, user, verified host key and password.",
    )
}

fn connection_settings(
    stored: &HashMap<String, String>,
    env: &(dyn Fn(&str) -> Option<String> + Sync),
    request: &Request,
) -> Result<(config::Downloads, Option<String>), ApiError> {
    let saved = settings::lookup(stored, env);
    for (name, value) in &request.values {
        if !FIELDS.contains(&name.as_str())
            || env(name).is_some_and(|s| !s.trim().is_empty())
            || value.as_deref().is_some_and(|s| {
                settings::address_error(name, s).is_some()
                    || s.len() > 4096
                    || s.contains(['\n', '\r', '\0'])
            })
        {
            return Err(invalid());
        }
    }
    let proposed = |name: &str| match request.values.get(name) {
        Some(change) => change
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        None => saved(name),
    };
    // One snapshot supplies both the comparison and the configuration. A
    // concurrent settings save cannot swap in another account's credentials.
    settings::check_seedbox_identity(&request.values, &saved, env)
        .map_err(|why| ApiError::new(StatusCode::CONFLICT, why))?;
    let own = saved(downloads::FOLDER_SETTING).filter(|s| !s.trim().is_empty());
    let config = config::Config::from_env_and(|name| match name {
        // The normal validator requires a mapping before it can construct
        // the SFTP configuration. Discovery never uses or saves this value.
        "MELETE_SEEDBOX_PATHS" => Some("/unused=/unused".to_owned()),
        _ => proposed(name),
    })
    .map_err(|_| invalid())?;
    let downloads = config.downloads.ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "Set up Deluge and turn on downloads first.",
        )
    })?;
    Ok((downloads, own))
}

async fn discover(
    config: config::Downloads,
    own: Option<String>,
    check_cleanup: bool,
) -> Result<seedbox::folders::Suggestions, ApiError> {
    let sftp = seedbox::Seedbox::new(config.seedbox.ok_or_else(invalid)?);
    let client = deluge::Client::new(&config.deluge_url, config.deluge_password)
        .map_err(|_| ApiError::new(StatusCode::CONFLICT, "Check the saved Deluge setup."))?;
    let (paths, check) = client
        .folder_settings(check_cleanup, own.as_deref())
        .await
        .map_err(|_| {
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                "Could not read download folders. Check the Deluge login and daemon connection.",
            )
        })?;
    let mut suggestions = sftp.suggest_folders(paths, own.as_deref()).await.map_err(|_| {
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            "Could not verify folders. Check the SFTP login, host key and absolute download paths.",
        )
    })?;
    suggestions.set_check(check);
    Ok(suggestions)
}

pub(super) async fn suggest(
    State(state): State<ServicesState>,
    body: Result<Json<Request>, JsonRejection>,
) -> Result<Response, ApiError> {
    static JOBS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let Json(request) = body.map_err(|_| invalid())?;
    let _permit = JOBS.try_acquire().map_err(|_| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "Folder discovery is already running. Try again shortly.",
        )
    })?;
    let stored = settings::stored(&state.pool).await?;
    let (config, own) = connection_settings(&stored, &env, &request)?;
    let result = tokio::time::timeout(
        Duration::from_secs(30),
        discover(config, own, request.check_cleanup),
    )
    .await
    .map_err(|_| ApiError::new(StatusCode::BAD_GATEWAY, "Folder discovery timed out."))??;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(result)).into_response())
}

#[cfg(test)]
#[test]
fn changing_the_identity_never_reuses_a_login() {
    let mut stored = HashMap::new();
    for name in ["HOST", "PORT", "USER", "HOST_KEY", "PASSWORD"] {
        let old = if name == "PORT" { "22" } else { "old" };
        stored.insert(format!("MELETE_SEEDBOX_{name}"), old.into());
    }
    for changed in ["HOST", "PORT", "USER", "HOST_KEY"] {
        let new = if changed == "PORT" { "2222" } else { "new" };
        let values = HashMap::from([(format!("MELETE_SEEDBOX_{changed}"), Some(new.into()))]);
        let result = connection_settings(
            &stored,
            &|_| None,
            &Request {
                values,
                check_cleanup: false,
            },
        );
        assert!(matches!(
            result,
            Err(ApiError::Client(StatusCode::CONFLICT, _))
        ));
    }
}
