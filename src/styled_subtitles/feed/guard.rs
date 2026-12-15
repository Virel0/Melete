//! Where a feed's answers may send Melete for attachments: only to public addresses. An
//! attachment host named as an address (`https://192.168.1.10/…`) or as this machine
//! (`localhost`) is refused outright, and a name is looked up when the connection is made, with
//! every address on this machine or a private network dropped then ([`PublicOnly`]), so a name
//! that changes what it points to between a check and the connection can't get round it. Through
//! the proxy, which looks names up itself, each name is looked up first and refused when any of
//! its addresses is off limits ([`PublicOnly::vet`]). The address the admin entered is exempt:
//! it's spoken to with a client of its own.

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// Whether `ip` is off limits to attachments: this machine, a private network, link-local,
/// unique-local, shared address space (100.64.0.0/10) or unspecified, also when mapped into
/// IPv6.
pub fn off_limits(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    let shared = match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && b & 0xc0 == 64
        }
        IpAddr::V6(_) => false,
    };
    crate::proxy::addresses::local(ip) || ip.is_unspecified() || shared
}

/// Whether `url`'s host is written as an address, or names this machine: never an attachment's.
pub fn literal_or_local(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let name = bare.trim_end_matches('.').to_ascii_lowercase();
    bare.parse::<IpAddr>().is_ok() || name == "localhost" || name.ends_with(".localhost")
}

/// How a name is looked up: the system's resolver, or a test's.
pub type Lookup = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>>
        + Send
        + Sync,
>;

/// Looks names up and keeps only public addresses; a name with none fails. The proxy's own name
/// is looked up as it is when the feed goes through it (then targets are looked up by the proxy).
#[derive(Clone)]
pub struct PublicOnly {
    lookup: Lookup,
}

impl PublicOnly {
    /// With the system's resolver.
    pub fn system() -> PublicOnly {
        PublicOnly::with(Arc::new(|name: String| {
            Box::pin(
                async move { Ok(tokio::net::lookup_host((name.as_str(), 0)).await?.collect()) },
            )
        }))
    }

    /// With `lookup` in place of the system's resolver.
    pub fn with(lookup: Lookup) -> PublicOnly {
        PublicOnly { lookup }
    }

    /// Looks `name` up as a check before the proxy is asked for it (the proxy looks it up
    /// itself, so [`Resolve`] never sees it): fails when it can't be found or when any of its
    /// addresses is off limits.
    ///
    /// # Errors
    ///
    /// When the lookup fails or finds an off-limits address.
    pub async fn vet(&self, name: &str) -> anyhow::Result<()> {
        let found = (self.lookup)(name.to_owned())
            .await
            .map_err(|_| anyhow::anyhow!("{name} couldn't be looked up"))?;
        anyhow::ensure!(
            !found.is_empty() && !found.iter().any(|a| off_limits(a.ip())),
            "{name} leads to an address on a private network"
        );
        Ok(())
    }
}

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let name = name.as_str().to_owned();
        let applied = crate::proxy::current();
        let proxy = applied
            .setup
            .at
            .as_ref()
            .filter(|_| applied.setup.uses(crate::proxy::Service::StyledSubtitles))
            .is_some_and(|p| p.host.eq_ignore_ascii_case(&name));
        let lookup = self.lookup.clone();
        Box::pin(async move {
            let found = lookup(name.clone()).await?;
            if proxy {
                return Ok(Box::new(found.into_iter()) as Addrs);
            }
            let public: Vec<SocketAddr> =
                found.into_iter().filter(|a| !off_limits(a.ip())).collect();
            if public.is_empty() {
                return Err(format!("{name} has no public address").into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}
