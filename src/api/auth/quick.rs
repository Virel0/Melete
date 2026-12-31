//! Quick Connect: a device shows a code, a signed-in user approves it, and the device gets a
//! session.

use super::*;

#[derive(Deserialize)]
pub(super) struct QuickStart {
    /// Shown to whoever approves it and in their device list, e.g. "Living room TV".
    pub(super) device_name: String,
    /// Who's signing in, when the device knows: they're shown it, if it asks from home.
    #[serde(default)]
    pub(super) username: Option<String>,
}

/// A device asks for a Quick Connect code to show. Nobody is signed in yet; the code waits
/// for someone who is to approve it.
pub(super) async fn quick_start(
    State(state): State<QuickState>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    client: Option<Extension<ClientAddr>>,
    opens: Option<Extension<Opens>>,
    came: Came,
    Json(body): Json<QuickStart>,
) -> Result<Response, ApiError> {
    let device = auth::validate_label(&body.device_name).map_err(bad_request)?;
    match state
        .quick
        .start(device, &address(client, peer), from_home(opens))?
    {
        Ok(started) => {
            // The answer never says whether there's such a user, or that they were shown it.
            if let Some(name) = body.username.as_deref()
                && let Some(user) = auth::find_user(&state.auth.pool, name.trim()).await?
                && came.is_home_for(user.id)
            {
                state.quick.offer(&started.code, user.id);
            }
            let body = json!({
                "code": started.code,
                "secret": started.secret,
                "expires_in": quick_connect::LIFETIME.as_secs(),
            });
            Ok((StatusCode::CREATED, Json(body)).into_response())
        }
        Err(StartError::Busy) => Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many Quick Connect codes are waiting; try again in a few minutes",
        )),
    }
}

#[derive(Deserialize)]
pub(super) struct QuickPoll {
    pub(super) secret: String,
}

/// The device asks, with the secret only it was given, whether its code was approved; once
/// it was, it gets its session here, once.
pub(super) async fn quick_poll(
    State(state): State<QuickState>,
    Json(body): Json<QuickPoll>,
) -> Result<Response, ApiError> {
    Ok(match collect(&state, &body.secret).await? {
        None => waiting(),
        Some((user, token)) => Json(json!({ "token": token, "user": user })).into_response(),
    })
}

/// The web UI's poll: the same code, limits and single use as an app's, but once approved the
/// session goes into the cookie a password sign-in sets (`web_session`), never into the body.
/// Like the changes a cookie may make, it needs the web header, which another site's page
/// can't send.
pub(super) async fn quick_web_poll(
    State(state): State<QuickState>,
    headers: HeaderMap,
    Json(body): Json<QuickPoll>,
) -> Result<Response, ApiError> {
    if !headers.contains_key(WEB_HEADER) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only the web UI signs in to a cookie",
        ));
    }
    Ok(match collect(&state, &body.secret).await? {
        None => waiting(),
        Some((user, token)) => web_session(&user, &token, &headers),
    })
}

fn waiting() -> Response {
    (StatusCode::ACCEPTED, Json(json!({ "status": "waiting" }))).into_response()
}

/// What asking with `secret` gives: None while nobody has approved its code, else the
/// approver and a new session for the device, named as it asked, handed over this once.
///
/// # Errors
///
/// 404 for an unknown secret, a code that ran out, or an approver deleted or signed out since.
async fn collect(state: &QuickState, secret: &str) -> Result<Option<(User, String)>, ApiError> {
    let gone = || {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "no such code, or it ran out; start again",
        )
    };
    let (found, approved_with) = state.quick.collect(secret);
    match found {
        Poll::Waiting => Ok(None),
        Poll::Unknown => Err(gone()),
        Poll::Approved {
            user_id,
            device_name,
        } => {
            // Whoever approved it may have been deleted since, or their session ended, as by a
            // new password: what it approved ends with it.
            let approver = approved_with.unwrap_or_default();
            let pool = &state.auth.pool;
            match auth::issue_for(pool, user_id, &approver, &device_name).await? {
                Some(signed_in) => Ok(Some(signed_in)),
                None => Err(gone()),
            }
        }
    }
}

#[derive(Deserialize)]
pub(super) struct QuickCode {
    pub(super) code: String,
}

/// Someone signed in looks up the code a device shows: which device it is, where it asked
/// from and how long ago, to check before approving it. Each user gets ten lookups an hour,
/// found or not, so codes can't be guessed.
pub(super) async fn quick_lookup(
    State(state): State<QuickState>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<QuickCode>,
) -> Result<Response, ApiError> {
    match state.quick.lookup(&body.code, current.user.id) {
        Ok(seen) => Ok(Json(json!({
            "device_name": seen.device_name,
            "address": seen.address,
            "age_seconds": seen.age.as_secs(),
            "expires_in": seen.expires_in.as_secs(),
        }))
        .into_response()),
        Err(LookupError::NotFound) => Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no code waiting is that one; check it, or start again on the device",
        )),
        Err(LookupError::Limited) => Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "that's ten codes looked up this hour; try again later",
        )),
    }
}

/// Approves a code the same user has looked up, signing that device in as them.
pub(super) async fn quick_approve(
    State(state): State<QuickState>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<QuickCode>,
) -> Result<Response, ApiError> {
    let user = current.user.id;
    let approved = auth::hash_of(&state.auth.pool, user, current.token_id)
        .await?
        .and_then(|session| state.quick.approve_with(&body.code, user, session));
    let Some(device_name) = approved else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no code you've looked up is waiting as that one; look it up again, or start again on the device",
        ));
    };
    Ok(Json(json!({ "device_name": device_name })).into_response())
}

/// The devices waiting for the signed-in user to let them in, newest first: those that named
/// them and asked from home. Their codes are shown to be compared, so only a full session or key
/// is told.
pub(super) async fn quick_waiting(
    State(state): State<QuickState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Response, ApiError> {
    if !current.scope.reaches(Scope::Full) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "this API key can't sign devices in",
        ));
    }
    Ok(Json(state.quick.waiting_for(current.user.id)).into_response())
}

/// Turns away a device that waits for the signed-in user, or whose code they looked up. Nothing
/// more from its address is shown to them for an hour.
pub(super) async fn quick_refuse(
    State(state): State<QuickState>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<QuickCode>,
) -> Result<Response, ApiError> {
    let Some(device_name) = state.quick.refuse(&body.code, current.user.id) else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "no device waiting for you shows that code; it may have run out",
        ));
    };
    Ok(Json(json!({ "device_name": device_name })).into_response())
}

mod came;
use came::Came;

#[cfg(test)]
mod tests;
