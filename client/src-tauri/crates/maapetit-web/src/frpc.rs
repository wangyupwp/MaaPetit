//! Desktop-only FRPC supervisor. The web API never exposes the controller or token.
use super::{bind_non_inheritable_listener, trusted_proxy::Proxy, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const BINARY: &str = "2963409d1b4cdc60b00b36993fae695b2de2c5bebeafec6fdafc7b2c57094583";

#[derive(Clone)]
pub(super) struct Ingress(pub Proxy);

#[derive(Clone, Default)]
pub(super) struct Destination(Arc<Mutex<Option<Proxy>>>);
impl Destination {
    pub(super) fn active(&self) -> Option<Proxy> {
        self.0.lock().ok()?.clone()
    }
    fn set(&self, proxy: Option<Proxy>) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = proxy;
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    enabled: bool,
    server: String,
    server_port: u16,
    remote_port: u16,
    domain: String,
    auto_start: bool,
    reconnect: bool,
}

impl Settings {
    fn validate(&self) -> Result<Proxy, String> {
        if self.server_port == 0
            || self.remote_port == 0
            || self.remote_port == self.server_port
            || self.server.len() > 253
            || self.server.split('.').any(|part| {
                part.is_empty()
                    || part.len() > 63
                    || part.starts_with('-')
                    || part.ends_with('-')
                    || !part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
        {
            return Err("invalid".into());
        }
        Proxy::new(&self.domain, "127.0.0.1").ok_or_else(|| "invalid".into())
    }

    fn config(&self, port: u16) -> Value {
        json!({
            "serverAddr":self.server, "serverPort":self.server_port,
            "auth":{"method":"token","token":"{{ .Envs.MAAPETIT_FRPC_TOKEN }}"},
            "transport":{"tls":{"enable":true}},
            "loginFailExit":true,
            "log":{"to":"console","level":"info","disablePrintColor":true},
            "proxies":[{
                "name":format!("maapetit-{}",self.remote_port), "type":"tcp",
                "transport":{"useEncryption":true,"useCompression":true},
                "localIP":"127.0.0.1","localPort":port,"remotePort":self.remote_port
            }]
        })
    }
}

// Windows stores this profile separately from exported application settings.
#[derive(Default, Serialize, Deserialize)]
struct Profile {
    settings: Settings,
    token: String,
}

fn account() -> Result<String, String> {
    let path = maapetit_storage::get_app_data_dir()?;
    let hash = Sha256::digest(path.to_string_lossy().as_bytes());
    Ok(format!("frpc:v1:{hash:x}"))
}

fn save_profile(profile: &Profile) -> Result<(), String> {
    let raw = serde_json::to_string(profile).map_err(|_| "vault")?;
    #[cfg(windows)]
    let result = maapetit_credentials::device::set("frpc:profile", &raw);
    #[cfg(not(windows))]
    let result = maapetit_credentials::set(&account()?, &raw);
    result.map_err(|_| "vault".into())
}

fn load() -> Result<Profile, String> {
    #[cfg(windows)]
    if let Some(raw) = maapetit_credentials::device::get("frpc:profile").map_err(|_| "vault")? {
        return serde_json::from_str(&raw).map_err(|_| "vault".into());
    }
    match maapetit_credentials::get(&account()?).map_err(|_| "vault")? {
        None => Ok(Profile::default()),
        Some(raw) => {
            let profile: Profile = serde_json::from_str(&raw).map_err(|_| "vault")?;
            #[cfg(windows)]
            save_profile(&profile)?;
            Ok(profile)
        }
    }
}

fn binary() -> Result<PathBuf, String> {
    let path = std::env::current_exe()
        .map_err(|_| "binary")?
        .parent()
        .ok_or("binary")?
        .join("frp/frpc.exe");
    let bytes = std::fs::read(&path).map_err(|_| "binary")?;
    if format!("{:x}", Sha256::digest(bytes)) != BINARY {
        return Err("binary".into());
    }
    Ok(path)
}

#[derive(Default)]
struct Status {
    phase: &'static str,
    log: Vec<String>,
}
type Shared = Arc<Mutex<Status>>;
fn report(status: &Shared, phase: &'static str) {
    if let Ok(mut state) = status.lock() {
        if state.phase == phase {
            return;
        }
        state.phase = phase;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        state.log.push(format!("{now} {phase}"));
        if state.log.len() > 24 {
            state.log.remove(0);
        }
    }
}

struct Worker {
    stop: mpsc::Sender<()>,
    task: thread::JoinHandle<()>,
    listener: tokio::task::JoinHandle<()>,
}
impl Worker {
    fn stop(self) {
        let _ = self.stop.send(());
        self.listener.abort();
        let _ = self.task.join();
    }
}

#[derive(Default)]
pub struct Controller {
    host: Option<(Router, tokio::runtime::Handle)>,
    destination: Destination,
    status: Shared,
    worker: Option<Worker>,
    closed: bool,
}

impl Controller {
    pub(super) fn attach(&mut self, router: &mut Router) {
        self.host = Some((router.clone(), tokio::runtime::Handle::current()));
        *router = router
            .clone()
            .layer(axum::Extension(self.destination.clone()));
    }

    pub fn autostart(&mut self) {
        if !cfg!(all(windows, target_arch = "x86_64")) || self.closed || self.worker.is_some() {
            return;
        }
        match load() {
            Ok(p) if p.settings.enabled && p.settings.auto_start => {
                if let Err(e) = self.start(p) {
                    report(
                        &self.status,
                        match e.as_str() {
                            "binary" => "binary",
                            "lan" => "lan",
                            _ => "error",
                        },
                    );
                }
            }
            Err(_) => report(&self.status, "vault"),
            _ => {}
        }
    }

    fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
        self.destination.set(None);
        report(&self.status, "stopped");
    }

    pub fn shutdown(&mut self) {
        self.closed = true;
        self.stop();
        self.host = None;
    }

    fn start(&mut self, profile: Profile) -> Result<(), String> {
        if !profile.settings.enabled || profile.token.is_empty() {
            return Err("token".into());
        }
        let proxy = profile.settings.validate()?;
        let exe = binary()?;
        let (router, runtime) = self.host.clone().ok_or("lan")?;
        self.stop();
        let _context = runtime.enter();
        let socket = bind_non_inheritable_listener(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .map_err(|_| "listener")?;
        let port = socket.local_addr().map_err(|_| "listener")?.port();
        let router = router.layer(axum::Extension(Ingress(proxy.clone())));
        let status = self.status.clone();
        let dest = self.destination.clone();
        let (stop, rx) = mpsc::channel();
        report(&status, "starting");
        let task = thread::Builder::new()
            .name("maapetit-frpc".into())
            .spawn(move || {
                supervise(profile, port, exe, rx, &status, &dest, proxy);
                dest.set(None);
            })
            .map_err(|_| "worker")?;
        let listener = runtime.spawn(async move {
            let _ = axum::serve(
                socket,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });
        self.worker = Some(Worker {
            stop,
            task,
            listener,
        });
        Ok(())
    }

    pub fn command(
        &mut self,
        action: &str,
        settings: Option<Settings>,
        token: Option<String>,
    ) -> Result<Value, String> {
        if self.closed || !cfg!(all(windows, target_arch = "x86_64")) {
            return Err("unsupported".into());
        }
        if action == "stop" {
            self.stop();
        }
        let mut data = Value::Null;
        if action != "status" && action != "stop" {
            let mut p = load()?;
            match action {
                "load" => {}
                "test" => {
                    let s = settings.ok_or("invalid")?;
                    s.validate()?;
                    let mut addrs = (s.server.as_str(), s.server_port)
                        .to_socket_addrs()
                        .map_err(|_| "unreachable")?;
                    if !addrs
                        .any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
                    {
                        return Err("unreachable".into());
                    }
                }
                "save" => {
                    let next = settings.ok_or("invalid")?;
                    next.validate()?;
                    if let Some(secret) = token.filter(|s| !s.is_empty()) {
                        if secret.chars().any(char::is_control) {
                            return Err("token".into());
                        }
                        p.token = secret;
                    } else if next.server != p.settings.server
                        || next.server_port != p.settings.server_port
                    {
                        p.token.clear();
                    }
                    if next.enabled && p.token.is_empty() {
                        return Err("token".into());
                    }
                    p.settings = next;
                    save_profile(&p)?;
                    self.stop();
                }
                "start" => {}
                _ => return Err("invalid".into()),
            }
            data = json!({"settings":p.settings, "hasToken":!p.token.is_empty()});
            if action == "start" || (action == "save" && p.settings.enabled) {
                self.start(p)?;
            }
        }
        let s = self.status.lock().map_err(|_| "worker")?;
        Ok(
            json!({"profile":data, "phase":if s.phase.is_empty() {"stopped"} else {s.phase},
            "log":s.log, "available":self.host.is_some()}),
        )
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn supervise(
    profile: Profile,
    port: u16,
    exe: PathBuf,
    stop: mpsc::Receiver<()>,
    status: &Shared,
    dest: &Destination,
    proxy: Proxy,
) {
    let mut delay = 1;
    loop {
        if !matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        report(status, "starting");
        let result = run(&profile, port, &exe, &stop, status, dest, &proxy);
        dest.set(None);
        if result.is_ok() {
            return;
        }
        if !profile.settings.reconnect {
            report(status, "offline");
            return;
        }
        report(status, "retrying");
        if !matches!(
            stop.recv_timeout(Duration::from_secs(delay)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            return;
        }
        delay = (delay * 2).min(30);
    }
}

// Never record child output: only fixed, non-sensitive state transitions reach the UI.
fn run(
    profile: &Profile,
    port: u16,
    exe: &std::path::Path,
    stop: &mpsc::Receiver<()>,
    status: &Shared,
    dest: &Destination,
    proxy: &Proxy,
) -> Result<(), ()> {
    let dir = maapetit_storage::get_app_data_dir()
        .map_err(|_| ())?
        .join("cache/frpc");
    std::fs::create_dir_all(&dir).map_err(|_| ())?;
    let file = dir.join(format!("client-{port}.json"));
    maapetit_storage::write_atomic(&file, profile.settings.config(port).to_string().as_bytes())
        .map_err(|_| ())?;
    let escaped = serde_json::to_string(&profile.token).map_err(|_| ())?;
    let mut cmd = Command::new(exe);
    cmd.arg("-c")
        .arg(&file)
        .current_dir(&dir)
        .env("MAAPETIT_FRPC_TOKEN", &escaped[1..escaped.len() - 1])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().map_err(|_| ())?;
    #[cfg(windows)]
    let _job = maapetit_maa::child_process_job(&child).map_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    let (tx, events) = mpsc::channel();
    let stdout = child.stdout.take().ok_or(())?;
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let phase = if line.contains("start proxy success") {
                "online"
            } else if line.contains("login to server success") {
                "registering"
            } else if line.contains("start error")
                || line.contains("login to server failed")
                || line.contains("connect to server error")
                || line.contains("try to reconnect")
                || line.contains("control writer is closing")
            {
                "failed"
            } else {
                continue;
            };
            if tx.send(phase).is_err() {
                break;
            }
        }
    });
    let mut since = std::time::Instant::now();
    let mut online = false;
    let result = loop {
        if !matches!(
            stop.recv_timeout(Duration::from_millis(200)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            break Ok(());
        }
        if !matches!(child.try_wait(), Ok(None)) {
            break Err(());
        }
        let mut failed = false;
        for phase in events.try_iter() {
            report(status, phase);
            online = phase == "online";
            dest.set(online.then(|| proxy.clone()));
            since = std::time::Instant::now();
            if phase == "failed" {
                failed = true;
                break;
            }
        }
        if failed || (!online && since.elapsed() > Duration::from_secs(45)) {
            break Err(());
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    let _ = std::fs::remove_file(file);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(windows)]
    #[ignore = "requires verified frpc.exe and FRPS_TEST_EXE; run in a separate test process"]
    fn builtin_frpc_loopback_reconnect() {
        use std::os::windows::process::CommandExt;
        let root = tempfile::tempdir().unwrap();
        maapetit_storage::set_runtime_dirs(None, Some(root.path().to_owned()));
        let reserve = || std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let control = reserve();
        let remote = reserve();
        let mut settings = Settings::default();
        settings.enabled = true;
        settings.reconnect = true;
        settings.domain = "web.example.org".into();
        settings.server = "127.0.0.1".into();
        settings.server_port = control.local_addr().unwrap().port();
        settings.remote_port = remote.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{}/", settings.remote_port);
        let config = root.path().join("frps.json");
        let token = format!("test-{}", rand::random::<u64>());
        std::fs::write(
            &config,
            json!({
                "bindAddr":"127.0.0.1", "proxyBindAddr":"127.0.0.1",
                "bindPort":settings.server_port, "transport":{"tls":{"force":true}},
                "auth":{"method":"token","token":token}
            })
            .to_string(),
        )
        .unwrap();
        let launch = || {
            let server = Command::new(std::env::var_os("FRPS_TEST_EXE").unwrap())
                .arg("-c")
                .arg(&config)
                .creation_flags(0x08000000)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let job = maapetit_maa::child_process_job(&server).unwrap();
            (server, job)
        };
        drop((control, remote));
        let (mut server, _server_job) = launch();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut controller = Controller::default();
            let mut router = Router::new().route(
                "/",
                axum::routing::get(|_: axum::Extension<Ingress>| async { "isolated" }),
            );
            controller.attach(&mut router);
            controller.start(Profile { settings, token }).unwrap();
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(2))
                .build()
                .unwrap();
            async fn wait_for(dest: &Destination, online: bool) {
                for _ in 0..150 {
                    if dest.active().is_some() == online {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                panic!("FRPC state did not converge to online={online}");
            }
            wait_for(&controller.destination, true).await;
            assert_eq!(
                client.get(&url).send().await.unwrap().text().await.unwrap(),
                "isolated"
            );
            server.kill().unwrap();
            server.wait().unwrap();
            wait_for(&controller.destination, false).await;
            let (mut next, _job) = launch();
            wait_for(&controller.destination, true).await;
            assert_eq!(
                client.get(&url).send().await.unwrap().text().await.unwrap(),
                "isolated"
            );
            controller.shutdown();
            assert!(controller.destination.active().is_none());
            next.kill().unwrap();
            next.wait().unwrap();
        });
    }

    #[test]
    fn tunnel_only_targets_private_ingress() {
        let mut settings = Settings::default();
        assert!(!settings.enabled);
        assert!(!settings.auto_start && !settings.reconnect);
        assert!(settings.server.is_empty() && settings.domain.is_empty());
        assert_eq!((settings.server_port, settings.remote_port), (0, 0));
        assert!(settings.validate().is_err());
        settings.server = "127.0.0.1".into();
        settings.server_port = 7000;
        settings.remote_port = 8080;
        settings.domain = "web.example.org".into();
        assert!(settings.validate().is_ok());
        let cfg = settings.config(50505);
        assert_eq!(cfg["proxies"][0]["localIP"], "127.0.0.1");
        assert_eq!(cfg["proxies"][0]["localPort"], 50505);
        assert_eq!(cfg["transport"]["tls"]["enable"], true);
        assert_eq!(cfg["proxies"][0]["transport"]["useEncryption"], true);
        assert_eq!(cfg["proxies"][0]["transport"]["useCompression"], true);
        assert_eq!(cfg["auth"]["token"], "{{ .Envs.MAAPETIT_FRPC_TOKEN }}");
        settings.server = "{{ .Envs.SECRET }}".into();
        assert!(settings.validate().is_err());
    }
}
