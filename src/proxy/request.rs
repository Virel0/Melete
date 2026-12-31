//! A request as services build it: reqwest's own builder, sent through here so that what leaves
//! is noted for admins to see ([`crate::outgoing`]) and nothing can be sent without it.

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Body, Response};
use serde::Serialize;

use crate::outgoing::{self, Purpose};

/// A request being built, for a [`super::Http`].
#[must_use = "a request does nothing until it's sent"]
pub struct Request {
    pub(super) purpose: Purpose,
    pub(super) proxied: bool,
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

    /// Sends it, and notes that it left and how it was answered.
    ///
    /// # Errors
    ///
    /// As reqwest's own `send`.
    pub async fn send(self) -> reqwest::Result<Response> {
        let (client, request) = self.builder.build_split();
        let request = request?;
        let leaving = outgoing::request(self.purpose, self.proxied, &request);
        let answer = leaving.sending(client.execute(request)).await?;
        leaving.answered(&answer);
        Ok(answer)
    }
}
