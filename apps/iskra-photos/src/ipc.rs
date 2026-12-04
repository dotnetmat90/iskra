//! The agent socket of an Iskra app: $XDG_RUNTIME_DIR/<name>.sock, one JSON line per call,
//! {"tool": "...", "params": {...}} -> {"ok": ...} or {"error": "..."}. iskra-agent forwards its
//! photos_*, player_* and pdf_* tools here. Shared by iskra-photos, iskra-player and iskra-pdf.

use cosmic::iced::futures::{SinkExt, channel::mpsc::Sender, executor::block_on};
use serde_json::{Map, Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

pub type Reply = Result<Value, String>;

pub fn path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into())).join(format!("{name}.sock"))
}

/// One call from an agent; the app answers it with `reply` (once; dropping it answers an error).
#[derive(Clone)]
pub struct Req {
    pub tool: String,
    pub params: Map<String, Value>,
    tx: Arc<Mutex<Option<mpsc::Sender<Reply>>>>,
}

impl std::fmt::Debug for Req {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Req({})", self.tool)
    }
}

#[allow(dead_code)]
impl Req {
    pub fn reply(&self, r: Reply) {
        if let Some(tx) = self.tx.lock().unwrap().take() {
            let _ = tx.send(r);
        }
    }
    pub fn str(&self, k: &str) -> Option<&str> {
        self.params.get(k).and_then(Value::as_str)
    }
    pub fn num(&self, k: &str) -> Option<f64> {
        self.params.get(k).and_then(Value::as_f64)
    }
    pub fn flag(&self, k: &str) -> Option<bool> {
        self.params.get(k).and_then(Value::as_bool)
    }
}

/// ~/ expanded, relative paths made absolute.
#[allow(dead_code)]
pub fn expand(p: &str) -> PathBuf {
    let p = match p.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(p),
    };
    std::path::absolute(&p).unwrap_or(p)
}

/// The socket, as a subscription of calls. The newest instance of an app owns it.
pub fn serve(name: &'static str) -> cosmic::iced::Subscription<Req> {
    cosmic::iced::Subscription::run_with(name, |name: &&'static str| {
        let name = *name;
        cosmic::iced::stream::channel(8, move |out: Sender<Req>| async move {
            let p = path(name);
            let _ = std::fs::remove_file(&p);
            match UnixListener::bind(&p) {
                Ok(l) => {
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
                    std::thread::spawn(move || {
                        for conn in l.incoming().flatten() {
                            let out = out.clone();
                            std::thread::spawn(move || answer(conn, out));
                        }
                    });
                }
                Err(e) => eprintln!("{name}: agent socket: {e}"),
            }
            std::future::pending::<()>().await
        })
    })
}

fn answer(conn: UnixStream, mut out: Sender<Req>) {
    let Ok(mut w) = conn.try_clone() else { return };
    for line in BufReader::new(conn).lines().map_while(Result::ok) {
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(v) => {
                let (tx, rx) = mpsc::channel();
                let req = Req {
                    tool: v["tool"].as_str().unwrap_or("").into(),
                    params: v["params"].as_object().cloned().unwrap_or_default(),
                    tx: Arc::new(Mutex::new(Some(tx))),
                };
                if block_on(out.send(req)).is_err() {
                    return;
                }
                rx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| Err("the app did not answer".into()))
            }
            Err(e) => Err(format!("bad request: {e}")),
        };
        let v = match reply {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "error": e }),
        };
        if writeln!(w, "{v}").is_err() {
            return;
        }
    }
}

/// Runs blocking work (decoding, disk) off the UI thread.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = cosmic::iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("worker thread")
}
