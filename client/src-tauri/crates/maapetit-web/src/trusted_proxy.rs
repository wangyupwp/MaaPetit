//! Optional same-origin HTTPS endpoint. Never derive the trusted peer from forwarding headers.
use super::*;
use axum::extract::ConnectInfo;

#[derive(Clone)]
pub(super) struct Proxy {
    domain: String,
    pub(super) origin: String,
    pub(super) peer: IpAddr,
}

impl Proxy {
    pub(super) fn from_env() -> Option<Self> {
        let domain = std::env::var("MAAPETIT_HTTPS_HOST").ok()?;
        let peer = std::env::var("MAAPETIT_PROXY_IP").unwrap_or_default();
        let proxy = Self::new(&domain, &peer);
        if proxy.is_none() {
            log::warn!("Invalid MAAPETIT_HTTPS_HOST or MAAPETIT_PROXY_IP; HTTPS proxy disabled");
        }
        proxy
    }

    pub(super) fn new(domain: &str, peer: &str) -> Option<Self> {
        let domain = domain.to_ascii_lowercase();
        let peer: IpAddr = peer.parse().ok()?;
        if !domain.contains('.')
            || domain.len() > 253
            || domain.ends_with(".localhost")
            || domain.parse::<IpAddr>().is_ok()
            || is_lan_host(&domain)
            || !domain.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            || peer.is_unspecified()
            || peer.is_multicast()
        {
            return None;
        }
        Some(Self {
            origin: format!("https://{domain}"),
            domain,
            peer,
        })
    }

    pub(super) fn matches_host(&self, headers: &HeaderMap) -> bool {
        headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .is_some_and(|host| {
                host.strip_suffix(":443")
                    .unwrap_or(host)
                    .eq_ignore_ascii_case(&self.domain)
            })
    }

    pub(super) fn transport_ok(&self, req: &Request) -> bool {
        let headers = req.headers();
        let peer = req.extensions().get::<ConnectInfo<SocketAddr>>();
        peer.is_some_and(|addr| addr.0.ip() == self.peer)
            && headers.get_all("x-forwarded-proto").iter().count() == 1
            && headers["x-forwarded-proto"] == "https"
    }

    pub(super) fn accepts(&self, req: &Request) -> bool {
        let headers = req.headers();
        if !self.transport_ok(req)
            || headers
                .get_all("sec-fetch-site")
                .iter()
                .any(|v| v != "same-origin")
        {
            return false;
        }
        // Browser GETs (including heartbeat) normally omit Origin. Pairing, writes
        // and WebSocket upgrades must always prove an exact origin match.
        let mut origins = headers.get_all(header::ORIGIN).iter();
        match origins.next() {
            Some(value) => origins.next().is_none() && value == self.origin.as_str(),
            None => {
                matches!(*req.method(), Method::GET | Method::HEAD)
                    && !headers.contains_key(header::UPGRADE)
                    && !headers.contains_key("sec-websocket-key")
            }
        }
    }
}

pub(super) fn secure_cookies(headers: &mut HeaderMap) {
    for (name, value) in headers.iter_mut() {
        if name == header::SET_COOKIE && value.as_bytes().starts_with(b"maapetit_session=") {
            let mut cookie = value.as_bytes().to_vec();
            cookie.extend_from_slice(b"; Secure");
            *value = HeaderValue::from_bytes(&cookie).expect("valid cookie with Secure suffix");
            value.set_sensitive(true);
        }
    }
}
