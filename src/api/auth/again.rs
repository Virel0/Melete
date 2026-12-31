//! Asking for the caller's password again before what a session alone shouldn't be able to do.

use super::*;

/// Checks that `password` is `current`'s, entered again. Wrong ones count with those of a
/// password change, so guesses here and there add up.
///
/// # Errors
///
/// 403 when it's wrong, 429 after too many.
pub(in crate::api) async fn password_again(
    state: &AppState,
    current: &CurrentUser,
    password: String,
) -> Result<(), ApiError> {
    let key = format!("password|{}", current.user.id);
    if !state.limiter.begin(&key) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many wrong passwords; try again in 15 minutes",
        ));
    }
    if auth::check_password(&state.pool, &current.user.username, password)
        .await?
        .is_none()
    {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "that isn't your password",
        ));
    }
    state.limiter.succeeded(&key);
    Ok(())
}

/// Before someone else's admin account is made, or its password known: while the firewall is on
/// the caller's password is asked for, or a session alone could make itself an admin whose
/// password it knows, and change the firewall with that.
pub(super) async fn before_an_admin(
    state: &AppState,
    current: &CurrentUser,
    password: Option<String>,
) -> Result<(), ApiError> {
    if !crate::firewall::rules().on {
        return Ok(());
    }
    match password {
        Some(password) => password_again(state, current, password).await,
        None => Err(ApiError::reasoned(
            StatusCode::FORBIDDEN,
            "password_needed",
            "while the firewall is on, this takes your password again",
        )),
    }
}
