//! A stub provider on 127.0.0.1 and a temp $HOME, for the end-to-end tests. No real network, and
//! only fake keys.
#![allow(dead_code)]
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard};

pub const FAKE_KEY: &str = "sk-test-not-a-key";

#[derive(Clone, Debug)]
pub struct Req {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub struct Stub {
    pub port: u16,
    pub seen: Arc<Mutex<Vec<Req>>>,
}

impl Stub {
    /// Answers every request with `reply(request) -> (status, headers, body)`.
    pub fn start(reply: impl Fn(&Req) -> (u16, Vec<(String, String)>, String) + Send + 'static) -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                    match conn.read(&mut chunk) {
                        Ok(0) | Err(_) => break buf.len(),
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                };
                let head = String::from_utf8_lossy(&buf[..head_end.min(buf.len())]).to_string();
                let mut lines = head.lines();
                let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or_default().to_string();
                let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
                let len: usize = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
                while buf.len() < head_end + len {
                    match conn.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let body = String::from_utf8_lossy(&buf[head_end.min(buf.len())..]).to_string();
                let req = Req { path, headers, body };
                log.lock().unwrap().push(req.clone());
                let (status, extra, out) = reply(&req);
                let mut resp = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n", out.len());
                for (k, v) in extra {
                    resp += &format!("{k}: {v}\r\n");
                }
                let _ = conn.write_all(format!("{resp}\r\n{out}").as_bytes());
            }
        });
        Stub { port, seen }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

static HOME_LOCK: Mutex<()> = Mutex::new(());

/// $HOME is process-wide: tests that change it take turns.
pub struct TempHome(pub std::path::PathBuf, #[allow(dead_code)] MutexGuard<'static, ()>);

impl TempHome {
    pub fn new(name: &str) -> TempHome {
        let guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("iskra-ai-it-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".config/iskra")).unwrap();
        std::env::set_var("HOME", &dir);
        TempHome(dir, guard)
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn sse(body: &'static str) -> impl Fn(&Req) -> (u16, Vec<(String, String)>, String) + Send + 'static {
    move |_| (200, vec![("content-type".into(), "text/event-stream".into())], body.to_string())
}
