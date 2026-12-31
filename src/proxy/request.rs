//! A request as services build it: reqwest's own builder, sent through here so that what leaves
//! is noted for admins to see ([`crate::outgoing`]) and nothing can be sent without it.

use std::sync::LazyLock;

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Body, Response};
use serde::Serialize;

use crate::firewall;
use crate::outgoing::{self, Purpose};

/// What a request the firewall refuses is given to: it never connects, nor looks a name up, and
/// its error says why. None when it can't be made.
static REFUSING: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    super::nowhere(super::bare(), super::Unreachable::NotAllowed)
        .build()
        .ok()
});

/// Whether the firewall lets a request for `purpose` go to `url`, through `proxy` when given.
fn allowed(purpose: Purpose, url: &reqwest::Url, proxy: Option<&str>) -> bool {
    let there = firewall::check(purpose, url.host_str().unwrap_or_default());
    let through = proxy.map(|host| firewall::check(Purpose::Proxy, host));
    there.is_ok() && through.is_none_or(|checked| checked.is_ok())
}

/// A request being built, for a [`super::Http`].
#[must_use = "a request does nothing until it's sent"]
pub struct Request {
    pub(super) purpose: Purpose,
    pub(super) proxied: bool,
    /// The host of the proxy it goes through.
    pub(super) proxy: Option<String>,
    pub(super) builder: reqwest::RequestBuilder,
}

impl Request {
    fn with(self, change: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder) -> Self {
        Request {
            builder: change(self.builder),
            ..self
        }
    }

    pub fn header<K, V>(self, name: K, value: V) -> Self
    where
        HeaderName: TryFrom<K>,
        <HeaderName as TryFrom<K>>::Error: Into<::http::Error>,
        HeaderValue: TryFrom<V>,
        <HeaderValue as TryFrom<V>>::Error: Into<::http::Error>,
    {
        self.with(|b| b.header(name, value))
    }

    pub fn query<T: Serialize + ?Sized>(self, query: &T) -> Self {
        self.with(|b| b.query(query))
    }

    pub fn json<T: Serialize + ?Sized>(self, body: &T) -> Self {
        self.with(|b| b.json(body))
    }

    pub fn form<T: Serialize + ?Sized>(self, body: &T) -> Self {
        self.with(|b| b.form(body))
    }

    pub fn body<T: Into<Body>>(self, body: T) -> Self {
        self.with(|b| b.body(body))
    }

    pub fn bearer_auth<T: std::fmt::Display>(self, token: T) -> Self {
        self.with(|b| b.bearer_auth(token))
    }

    pub fn basic_auth<U, P>(self, user: U, password: Option<P>) -> Self
    where
        U: std::fmt::Display,
        P: std::fmt::Display,
    {
        self.with(|b| b.basic_auth(user, password))
    }

    pub fn timeout(self, limit: std::time::Duration) -> Self {
        self.with(|b| b.timeout(limit))
    }

    /// Sends it, unless the firewall refuses it, and notes that it left and how it was answered.
    ///
    /// # Errors
    ///
    /// As reqwest's own `send`; a refused one's holds [`super::Unreachable::NotAllowed`].
    pub async fn send(self) -> reqwest::Result<Response> {
        let Request {
            purpose,
            proxied,
            proxy,
            builder,
        } = self;
        let (client, request) = builder.build_split();
        let request = request?;
        let proxy = match proxied {
            true => proxy,
            false => super::environments(request.url(), |name| std::env::var(name).ok()),
        };
        if !allowed(purpose, request.url(), proxy.as_deref()) {
            outgoing::refused(purpose, proxied, &request);
            return match &*REFUSING {
                Some(refusing) => refusing.execute(request).await,
                // An address that's none fails before anything is contacted, too.
                None => client.get("").send().await,
            };
        }
        let leaving = outgoing::request(purpose, proxied, &request);
        let answer = leaving.sending(client.execute(request)).await?;
        leaving.answered(&answer);
        Ok(answer)
    }
}
