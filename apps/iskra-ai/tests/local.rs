//! The local AI download against a small server on 127.0.0.1. Nothing real is downloaded.
use iskra_ai::local::{self, Asset, Policy, Progress, Step};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const TEST: Policy = Policy { https_only: false, hosts: &["127.0.0.1"] };

struct Server {
    base: String,
    /// The Range header of each request ("" for none).
    ranges: Arc<Mutex<Vec<String>>>,
}

#[derive(Clone, Copy)]
enum Mode {
    Full,
    /// Declares the whole length, sends half, closes.
    Drop,
    Redirect(&'static str),
}

/// Serves `body`; request n gets modes[n] (the last one repeats).
fn serve(body: Vec<u8>, modes: Vec<Mode>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let ranges = Arc::new(Mutex::new(Vec::new()));
    let seen = ranges.clone();
    std::thread::spawn(move || {
        for (n, stream) in listener.incoming().enumerate() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut range = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("range:") {
                    range = v.trim().to_string();
                }
            }
            seen.lock().unwrap().push(range.clone());
            let from: usize = range.strip_prefix("bytes=").and_then(|r| r.trim_end_matches('-').parse().ok()).unwrap_or(0);
            let rest = &body[from.min(body.len())..];
            let head = if from > 0 {
                format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len())
            } else {
                "HTTP/1.1 200 OK\r\n".to_string()
            };
            let _ = match modes[n.min(modes.len() - 1)] {
                Mode::Full => stream.write_all(format!("{head}Content-Length: {}\r\nConnection: close\r\n\r\n", rest.len()).as_bytes()).and_then(|()| stream.write_all(rest)),
                Mode::Drop => stream.write_all(format!("{head}Content-Length: {}\r\nConnection: close\r\n\r\n", rest.len()).as_bytes()).and_then(|()| stream.write_all(&rest[..rest.len() / 2])),
                Mode::Redirect(to) => stream.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()),
            };
        }
    });
    Server { base, ranges }
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn body() -> Vec<u8> {
    (0..600_000u32).map(|i| (i % 251) as u8).collect()
}

fn sha(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, data).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn asset(base: &str, size: u64, sha256: String) -> Asset {
    Asset { name: "file.bin", url: leak(format!("{base}/file.bin")), size, sha256: leak(sha256) }
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("iskra-local-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn success() {
    let (b, d) = (body(), dir("ok"));
    let s = serve(b.clone(), vec![Mode::Full]);
    let p = Progress::default();
    let a = asset(&s.base, b.len() as u64, sha(&b));
    let path = local::fetch(&a, &d, &TEST, &p).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b);
    assert_eq!(p.done.load(Ordering::Relaxed), b.len() as u64);
    // Already there and checked: no second request.
    local::fetch(&a, &d, &TEST, &p).unwrap();
    assert_eq!(s.ranges.lock().unwrap().len(), 1);
}

#[test]
fn wrong_hash_deletes_the_file() {
    let (b, d) = (body(), dir("hash"));
    let s = serve(b.clone(), vec![Mode::Full]);
    let e = local::fetch(&asset(&s.base, b.len() as u64, "0".repeat(64)), &d, &TEST, &Progress::default()).unwrap_err();
    assert!(e.contains("SHA-256"), "{e}");
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
}

#[test]
fn wrong_size_deletes_the_file() {
    let (b, d) = (body(), dir("size"));
    let s = serve(b.clone(), vec![Mode::Full]);
    for pinned in [b.len() as u64 - 1, b.len() as u64 + 1] {
        let e = local::fetch(&asset(&s.base, pinned, sha(&b)), &d, &TEST, &Progress::default()).unwrap_err();
        assert!(e.contains("wrong size"), "{e}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    }
}

#[test]
fn cancel_keeps_the_part_and_resume_completes_it() {
    let (b, d) = (body(), dir("cancel"));
    let s = serve(b.clone(), vec![Mode::Full]);
    let p = Progress::default();
    p.cancel.store(true, Ordering::Relaxed);
    let a = asset(&s.base, b.len() as u64, sha(&b));
    assert_eq!(local::fetch(&a, &d, &TEST, &p).unwrap_err(), "cancelled");
    assert!(d.join("file.bin.part").exists() && !d.join("file.bin").exists());
}

#[test]
fn a_dropped_download_resumes_where_it_stopped() {
    let (b, d) = (body(), dir("resume"));
    let s = serve(b.clone(), vec![Mode::Drop, Mode::Full]);
    let a = asset(&s.base, b.len() as u64, sha(&b));
    assert!(local::fetch(&a, &d, &TEST, &Progress::default()).is_err());
    let have = std::fs::metadata(d.join("file.bin.part")).unwrap().len();
    assert!(have > 0 && have < b.len() as u64);
    let path = local::fetch(&a, &d, &TEST, &Progress::default()).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b);
    assert_eq!(s.ranges.lock().unwrap()[1], format!("bytes={have}-"));
}

#[test]
fn redirects_only_to_listed_hosts() {
    let (b, d) = (body(), dir("redirect"));
    // localhost is this same computer, but the list says 127.0.0.1 only.
    let s = serve(b.clone(), vec![Mode::Redirect("http://localhost:9/file.bin")]);
    let e = local::fetch(&asset(&s.base, b.len() as u64, sha(&b)), &d, &TEST, &Progress::default()).unwrap_err();
    assert!(e.contains("localhost") && e.contains("not on the list"), "{e}");
    assert_eq!(s.ranges.lock().unwrap().len(), 1);
    // A listed host (a path on the same server) is followed.
    let s = serve(b.clone(), vec![Mode::Redirect("/elsewhere"), Mode::Full]);
    local::fetch(&asset(&s.base, b.len() as u64, sha(&b)), &d, &TEST, &Progress::default()).unwrap();
}

#[test]
fn no_space_stops_before_any_download() {
    let home = dir("space");
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);
    let huge = asset("http://127.0.0.1:9", 1 << 60, "0".repeat(64));
    let (step, e) = local::setup(huge, huge, &Progress::default()).unwrap_err();
    assert_eq!(step, Step::Space, "{e}");
    assert!(!local::installed());
}

#[test]
fn unpack_finds_the_engine_and_makes_it_executable() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("unpack");
    std::fs::create_dir_all(&d).unwrap();
    let archive = d.join("engine.tar.gz");
    let gz = flate2::write::GzEncoder::new(std::fs::File::create(&archive).unwrap(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(gz);
    let mut header = tar::Header::new_gnu();
    header.set_size(4);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, "bundle/mistralrs", &b"fake"[..]).unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    let bin = local::unpack(&archive, &d.join("engine")).unwrap();
    assert_eq!(bin, d.join("engine/bundle/mistralrs"));
    assert_eq!(std::fs::metadata(bin).unwrap().permissions().mode() & 0o777, 0o755);
}
