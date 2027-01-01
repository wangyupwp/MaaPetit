//! Host-owned listener and shutdown.
use super::*;
use std::io;
use tokio::{net::TcpListener, task::JoinHandle};

/// Listen preferences before resolving host-specific policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSettings {
    /// Desktop opt-in or daemon default.
    pub enabled: bool,
    /// Preferred port. Zero requests automatic selection on desktop.
    pub port: u16,
    /// Requested network scope.
    pub allow_lan: bool,
    /// Optional trusted public origin behind a reverse proxy / tunnel.
    pub public_origin: Option<String>,
    /// Where the effective public origin came from: "config", "env" or "none".
    pub public_origin_source: &'static str,
}

/// Normalize a configured public origin to the exact browser `Origin` form
/// (`scheme://host[:port]`). Wildcards and loopback hosts are rejected so a
/// public trust entry can never blur the local-management boundary or turn
/// into a pattern match.
pub fn parse_public_origin(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('*') {
        return None;
    }
    let url = reqwest::Url::parse(raw).ok()?;
    let host = url.host_str()?;
    // A DNS root dot is significant for browser Origins (example.com != example.com.),
    // so only the host classification strips it; the returned Origin stays exact.
    let host_key = host.trim_end_matches('.');
    if !matches!(url.scheme(), "http" | "https")
        || host.is_empty()
        || host.contains('*')
        || is_loopback_host(host_key)
        || host_key.starts_with("127.")
        || host_key.eq_ignore_ascii_case("localhost")
        || host_key.to_ascii_lowercase().ends_with(".localhost")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    // reqwest::Url strips the default port; keep the exact serialized Origin.
    let origin = url.origin().ascii_serialization();
    (origin != "null").then_some(origin)
}

impl WebSettings {
    /// Parse preferences shared by both hosts.
    pub fn desktop(config: &serde_json::Value) -> Self {
        let settings = &config["settings"];
        let (public_origin, public_origin_source) = resolve_desktop_public_origin(settings);
        Self {
            enabled: settings["webServerEnabled"].as_bool().unwrap_or(false),
            port: settings["webServerPort"]
                .as_u64()
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or_default(),
            allow_lan: settings["allowLanHttp"].as_bool().unwrap_or(false),
            public_origin,
            public_origin_source,
        }
    }
}

/// Distinguish an explicit config value (including empty = disabled) from an
/// absent field that may fall back to an injected `MAAPETIT_PUBLIC_ORIGIN` value.
/// Keeping the environment input injectable avoids process-global env mutation in tests.
pub(super) fn resolve_desktop_public_origin_with_env(
    settings: &serde_json::Value,
    env_origin: Option<&str>,
) -> (Option<String>, &'static str) {
    match settings.get("publicOrigin") {
        // Only an absent field may fall back to the environment. Explicit empty strings
        // and invalid types (null/bool/number/object) must keep public trust disabled.
        Some(value) => match value.as_str().and_then(parse_public_origin) {
            Some(origin) => (Some(origin), "config"),
            None => (None, "none"),
        },
        None => match env_origin.and_then(parse_public_origin) {
            Some(origin) => (Some(origin), "env"),
            None => (None, "none"),
        },
    }
}

pub(super) fn resolve_desktop_public_origin(
    settings: &serde_json::Value,
) -> (Option<String>, &'static str) {
    let env_value = std::env::var("MAAPETIT_PUBLIC_ORIGIN").ok();
    resolve_desktop_public_origin_with_env(settings, env_value.as_deref())
}

/// A bound listener with a fully configured application.
pub struct WebServer {
    restart: Arc<tokio::sync::Notify>,
    pub(super) sessions: Arc<session::Sessions>,
    pub(super) listener: TcpListener,
    pub(super) router: Router,
    pub(super) address: SocketAddr,
    public_origin: Option<String>,
    public_origin_source: &'static str,
}

/// Bind directly so another process cannot claim the port between probing and use.
fn bind_desktop_port<T>(
    ip: Ipv4Addr,
    preferred: u16,
    mut bind: impl FnMut(SocketAddr) -> io::Result<T>,
) -> io::Result<T> {
    use rand::seq::SliceRandom;
    if preferred != 0 {
        match bind(SocketAddr::from((ip, preferred))) {
            Ok(listener) => return Ok(listener),
            Err(error) => {
                log::warn!("Web port {preferred} unavailable ({error}); selecting a random port")
            }
        }
    }
    let mut ports: Vec<u16> = (26000..=29999).collect();
    ports.shuffle(&mut rand::thread_rng());
    for port in ports.into_iter().filter(|&port| port != preferred) {
        match bind(SocketAddr::from((ip, port))) {
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
                ) =>
            {
                continue
            }
            result => return result,
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AddrInUse,
        "No available TCP port in 26000–29999",
    ))
}

impl WebServer {
    /// Only the desktop owns a bundled FRPC. The daemon keeps its original listener.
    pub fn attach_frpc(&mut self, controller: &mut frpc::Controller) {
        if self.address.ip().is_unspecified() {
            controller.attach(&mut self.router);
        }
    }
    /// A successful return guarantees the port was acquired.
    pub async fn bind(
        settings: WebSettings,
        desktop_port_policy: bool,
        app_config: Arc<AppConfigState>,
        maa_state: Arc<MaaState>,
        events: Arc<EventBus>,
        aggregator: Arc<AggregatorState>,
    ) -> io::Result<Self> {
        if !settings.enabled || (!desktop_port_policy && settings.port == 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "disabled listener or zero port",
            ));
        }
        let ip = if settings.allow_lan {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        };
        let listener = if desktop_port_policy {
            bind_desktop_port(ip, settings.port, bind_non_inheritable_listener)?
        } else {
            bind_non_inheritable_listener(SocketAddr::from((ip, settings.port)))?
        };
        let address = listener.local_addr()?;
        let sessions_path = app_config.data().join("config/web-devices.json");
        let sessions = Arc::new(
            tokio::task::spawn_blocking(move || session::Sessions::open(sessions_path))
                .await
                .map_err(io::Error::other)??,
        );
        let restart = Arc::new(tokio::sync::Notify::new());
        let router = router(WebState {
            restart: restart.clone(),
            sessions: sessions.clone(),
            app_config,
            maa_state,
            events,
            aggregator,
            actual_port: address.port(),
            allow_lan_access: settings.allow_lan,
            public_origin: settings.public_origin.clone(),
            public_origin_source: settings.public_origin_source,
        });
        log::info!("Web server listening on {address}");
        Ok(Self {
            restart,
            sessions,
            listener,
            router,
            address,
            public_origin: settings.public_origin,
            public_origin_source: settings.public_origin_source,
        })
    }

    /// Start the server on the current runtime.
    pub fn spawn(self) -> ServerHandle {
        let address = self.address;
        let task = tokio::spawn(async move {
            axum::serve(
                self.listener,
                self.router
                    .into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
        });
        ServerHandle {
            restart: self.restart,
            address,
            task,
            sessions: self.sessions,
            public_origin: self.public_origin,
            public_origin_source: self.public_origin_source,
        }
    }
}

/// Owns the serving task. Dropping the handle stops accepting requests.
pub struct ServerHandle {
    restart: Arc<tokio::sync::Notify>,
    sessions: Arc<session::Sessions>,
    /// Actual bound address, including fallback.
    address: SocketAddr,
    /// Serving task retained until joined.
    task: JoinHandle<io::Result<()>>,
    public_origin: Option<String>,
    public_origin_source: &'static str,
}
impl ServerHandle {
    /// Effective trusted public origin and its source ("config", "env", "none").
    pub fn public_origin(&self) -> (Option<String>, &'static str) {
        (self.public_origin.clone(), self.public_origin_source)
    }

    /// A successful host-controlled installation requests an orderly relaunch.
    pub fn restart_requested(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let restart = self.restart.clone();
        async move { restart.notified().await }
    }
    /// List connected clients without their authentication credentials.
    pub fn sessions(&self) -> super::SessionSnapshot {
        self.sessions.list(None)
    }
    /// Disconnect a device by its public identifier.
    pub fn revoke(&self, id: &str) -> io::Result<()> {
        self.sessions.revoke(id)
    }
    /// Show only through local IPC or the controlling terminal.
    pub fn pair(&self) -> String {
        self.sessions.issue()
    }
    /// Rotate after redemption or expiry without blocking the serving task.
    pub async fn serve_terminal(&mut self, mut display: impl FnMut(String)) -> io::Result<()> {
        let port = self.address.port();
        eprintln!("MaaPetit Web: http://127.0.0.1:{port}/");
        if self.address.ip().is_unspecified() {
            for address in web_server_info(
                self.listener(),
                self.public_origin.clone(),
                self.public_origin_source,
            )
            .lan_addresses
            {
                eprintln!(
                    "MaaPetit LAN: http://{}:{port}/ ({})",
                    address.ip, address.name
                );
            }
        }
        loop {
            display(self.pair());
            tokio::select! {
                result=&mut self.task=>return result.map_err(io::Error::other)?,
                ()=self.sessions.wait_redeemed()=>{},
                ()=tokio::time::sleep(std::time::Duration::from_secs(600))=>{},
            }
        }
    }
    /// Only report an active listener.
    pub fn listener(&self) -> Option<(u16, bool)> {
        (!self.task.is_finished())
            .then_some((self.address.port(), self.address.ip().is_unspecified()))
    }
    /// Release the socket before the host restarts.
    pub async fn stop(mut self) -> io::Result<()> {
        self.sessions.close();
        self.task.abort();
        match (&mut self.task).await {
            Err(err) if err.is_cancelled() => Ok(()),
            Err(err) => Err(io::Error::other(err)),
            Ok(result) => result,
        }
    }
}
impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.sessions.close();
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_requires_explicit_http_consent_after_upgrade() {
        let mut config = serde_json::json!({"settings": {
            "webServerEnabled": true,
            "allowLanAccess": true
        }});
        assert!(!WebSettings::desktop(&config).allow_lan);
        config["settings"]["allowLanHttp"] = true.into();
        assert!(WebSettings::desktop(&config).allow_lan);
    }

    #[test]
    fn desktop_reads_and_normalizes_public_origin() {
        let config = serde_json::json!({"settings": {
            "publicOrigin": "  https://maa.example.com:443/  "
        }});
        assert_eq!(
            WebSettings::desktop(&config).public_origin.as_deref(),
            Some("https://maa.example.com")
        );
    }

    #[test]
    fn parse_public_origin_rejects_invalid_values() {
        for raw in [
            "",
            "maa.example.com",
            "ftp://maa.example.com",
            "https://maa.example.com/path",
            "https://maa.example.com?x=1",
            "https://user@maa.example.com",
            "https://",
            "https://*.example.com",
            "https://maa.*.com",
            "http://127.0.0.1:8443",
            "http://127.0.0.2:12701",
            "http://[::1]:12701",
            "http://localhost:12701",
            "http://localhost.:12701",
            "http://printer.localhost:12701",
            "http://printer.localhost.:12701",
            "http://127.0.0.1.:12701",
            "http://[::1].:12701",
            "https://maa.example.com:99999",
            "https://bad authority",
        ] {
            assert_eq!(parse_public_origin(raw), None, "should reject: {raw}");
        }
        assert_eq!(
            parse_public_origin("https://maa.example.com:443").as_deref(),
            Some("https://maa.example.com")
        );
        assert_eq!(
            parse_public_origin("https://maa.example.com:8443").as_deref(),
            Some("https://maa.example.com:8443")
        );
        assert_eq!(
            parse_public_origin("https://maa.example.com.").as_deref(),
            Some("https://maa.example.com.")
        );
        assert_eq!(
            parse_public_origin("https://[2001:db8::1]").as_deref(),
            Some("https://[2001:db8::1]")
        );
    }

    #[test]
    fn public_origin_distinguishes_explicit_clear_from_env_fallback() {
        let env = Some("https://env.example.com");

        // Explicit empty config disables public trust without env fallback.
        let empty = serde_json::json!({"settings": {"publicOrigin": ""}});
        assert_eq!(
            resolve_desktop_public_origin_with_env(&empty["settings"], env),
            (None, "none")
        );
        let config = serde_json::json!({"settings": {"publicOrigin": "https://cfg.example.com"}});
        assert_eq!(
            resolve_desktop_public_origin_with_env(&config["settings"], env),
            (Some("https://cfg.example.com".to_owned()), "config")
        );
        // Absent config field falls back to the injected environment value.
        let absent = serde_json::json!({"settings": {}});
        assert_eq!(
            resolve_desktop_public_origin_with_env(&absent["settings"], env),
            (Some("https://env.example.com".to_owned()), "env")
        );
        assert_eq!(
            resolve_desktop_public_origin_with_env(&absent["settings"], None),
            (None, "none")
        );
        // Present but non-string values are invalid config, never an env fallback.
        for invalid in [
            serde_json::Value::Null,
            serde_json::Value::Bool(true),
            serde_json::json!(42),
            serde_json::json!({"origin": "https://cfg.example.com"}),
            serde_json::json!(["https://cfg.example.com"]),
        ] {
            let settings = serde_json::json!({"settings": {"publicOrigin": invalid}});
            assert_eq!(
                resolve_desktop_public_origin_with_env(&settings["settings"], env),
                (None, "none"),
                "should not fall back for {invalid}"
            );
        }
    }

    #[tokio::test]
    async fn lifecycle_shutdown_releases_listener_immediately() {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let listener = bind_non_inheritable_listener(addr).unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = WebServer {
            restart: Arc::default(),
            listener,
            router: Router::new(),
            address: addr,
            sessions: Arc::default(),
            public_origin: None,
            public_origin_source: "none",
        }
        .spawn();
        assert!(bind_non_inheritable_listener(addr).is_err());
        handle.stop().await.unwrap();
        bind_non_inheritable_listener(addr).unwrap();
    }
}

#[cfg(test)]
mod random_port_tests {
    use super::*;

    #[test]
    fn prefers_explicit_port_and_skips_it_after_failure() {
        let ip = Ipv4Addr::LOCALHOST;
        assert_eq!(
            bind_desktop_port(ip, 13701, |a| Ok(a.port())).unwrap(),
            13701
        );
        let mut calls = Vec::new();
        let selected = bind_desktop_port(ip, 26001, |addr| {
            calls.push(addr.port());
            if calls.len() == 1 {
                Err(io::ErrorKind::AddrInUse.into())
            } else {
                Ok(addr.port())
            }
        })
        .unwrap();
        assert_eq!(calls, [26001, selected]);
        assert_ne!(selected, 26001);
        assert!((26000..=29999).contains(&selected));
        assert_eq!(WebSettings::desktop(&serde_json::json!({})).port, 0);
    }

    #[test]
    fn skips_reserved_and_busy_ports_without_repeats() {
        let mut seen = std::collections::BTreeSet::new();
        let result = bind_desktop_port(Ipv4Addr::UNSPECIFIED, 0, |addr| {
            assert!(addr.ip().is_unspecified());
            assert!(seen.insert(addr.port()));
            Err::<(), _>(io::Error::from(if seen.len().is_multiple_of(2) {
                io::ErrorKind::PermissionDenied
            } else {
                io::ErrorKind::AddrInUse
            }))
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AddrInUse);
        assert!(seen.into_iter().eq(26000..=29999));
    }

    #[test]
    fn binds_loopback_after_denial() {
        let mut first = true;
        let socket = bind_desktop_port(Ipv4Addr::LOCALHOST, 12701, |addr| {
            if std::mem::take(&mut first) {
                assert_eq!(addr.port(), 12701);
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            std::net::TcpListener::bind(addr)
        })
        .unwrap();
        let addr = socket.local_addr().unwrap();
        assert!(addr.ip().is_loopback());
        assert!((26000..=29999).contains(&addr.port()));
    }
}
