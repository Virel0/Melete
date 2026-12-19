//! Signing in on the reading routes (KOReader's progress sync, and OPDS catalogues): with the
//! user name and a reading key ([`crate::auth::ReadingKey`]), as HTTP Basic from an OPDS reader
//! or KOReader's `x-auth-user` and `x-auth-key` headers, or with a token as anywhere else. A
//! reading key reaches only routes this layer guards, and only what its person may see; the
//! account's password is never taken here. Failed key attempts count per user name and address
//! in the limiter sign-ins use.

use base64::Engine;

use super::*;

/// Who a request on a reading route is for, set by [`require_reader`].
#[derive(Clone)]
#[expect(
    dead_code,
    reason = "read by the progress sync and catalogue routes that follow"
)]
pub struct Reader {
    /// Whose key or token it came with.
    pub user: User,
    /// What they may see, read afresh on every request.
    pub access: crate::access::Access,
}

/// The user name and the key's MD5 (as KOReader sends it) a request signs in with, if it
/// gives a reading key at all.
fn reading_key(headers: &HeaderMap) -> Option<(String, String)> {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if let (Some(user), Some(md5)) = (text("x-auth-user"), text("x-auth-key")) {
        return Some((user.to_owned(), md5.trim().to_owned()));
    }
    let (scheme, given) = text(header::AUTHORIZATION.as_str())?.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(given.trim())
        .ok()?;
    let (user, key) = std::str::from_utf8(&decoded).ok()?.split_once(':')?;
    Some((user.to_owned(), auth::key_md5(key)))
}

/// A 401 that asks an OPDS reader for its user name and key.
fn sign_in_please(message: &str) -> Response {
    let mut response = ApiError::new(StatusCode::UNAUTHORIZED, message.to_owned()).into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static("Basic realm=\"Melete reading\", charset=\"UTF-8\""),
    );
    response
}

/// A layer for the reading routes: lets through a request with its person's reading key, or a
/// token that reaches what the route needs (reading for GET, playback for what changes
/// something, as progress does), and hands the handler its [`Reader`].
///
/// # Errors
/// 401 without a key or token, or with a wrong one (asking for HTTP Basic); 429 after too many
/// wrong keys for a user name from one address; 403 as [`require_user`] says.
pub async fn require_reader(
    State(state): State<AppState>,
    client: Option<Extension<ClientAddr>>,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let needed = if request.method().is_safe() {
        Scope::Read
    } else {
        Scope::Playback
    };
    #[cfg(test)]
    note_scope(&request, needed);
    let reader = match reading_key(request.headers()) {
        None => match signed_in(&state, Asked::of(&request), needed).await {
            Ok(current) => Reader {
                user: current.user,
                access: current.access,
            },
            Err(ApiError::Client(StatusCode::UNAUTHORIZED, _)) => {
                return Ok(sign_in_please(
                    "sign in with your user name and a reading key",
                ));
            }
            Err(err) => return Err(err),
        },
        Some((username, md5)) => {
            let wrong = || sign_in_please("wrong user name or reading key");
            // A name that can't exist never reaches the limiter or the lookup.
            if auth::validate_username(&username).is_err() {
                return Ok(wrong());
            }
            let address = signing_in::address(client, peer);
            let key = format!("reading|{}|{address}", username.to_ascii_lowercase());
            if !state.limiter.begin(&key) {
                return Err(ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "too many wrong reading keys; try again in 15 minutes",
                ));
            }
            let Some((user, _)) = auth::reader_of(&state.pool, &username, &md5).await? else {
                return Ok(wrong());
            };
            state.limiter.succeeded(&key);
            let arrival: Option<crate::tunnel::Arrival> = request.extensions().get().cloned();
            if arrival.is_some_and(|a| !a.signs_in(user.id)) {
                return Err(ApiError::new(
                    StatusCode::FORBIDDEN,
                    "this tunnel config is another user's device; use a key of its user",
                ));
            }
            let access = crate::access::Access::of(&state.pool, user.id, user.is_admin).await?;
            Reader { user, access }
        }
    };
    request.extensions_mut().insert(reader);
    Ok(next.run(request).await)
}
