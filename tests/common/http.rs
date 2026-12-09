//! A smart-HTTP Git server for tests: `git http-backend` behind a tiny HTTP/1.1 front end, so
//! the native engine can be tested over HTTP, with and without credentials.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

/// Something going wrong with a push, on purpose (failure injection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// The connection drops as the pack arrives: the next push is never applied. Once.
    DropBeforeApplying,
    /// The push is applied, and the connection drops before the answer goes out. Once.
    DropAfterApplying,
    /// Fetching is open, but pushing wants a login (a token that expired, say). Stays on.
    PushNeedsLogin,
}

/// A server for the bare repositories in a folder. Runs until the test process ends.
pub struct HttpServer {
    /// `http://127.0.0.1:<port>`
    pub base: String,
    /// The usernames clients sent with an accepted password, in order.
    pub users: Arc<Mutex<Vec<String>>>,
    /// What goes wrong with the next push. Set it from a test.
    pub fault: Arc<Mutex<Fault>>,
}

impl HttpServer {
    /// Serve the repositories under `root`. With `password`, every request needs basic auth
    /// with that password (any username).
    pub fn start(root: &Path, password: Option<&str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a local port");
        let base = format!("http://{}", listener.local_addr().unwrap());
        let users = Arc::new(Mutex::new(Vec::new()));
        let fault = Arc::new(Mutex::new(Fault::None));
        let (root, password, seen, faults) = (
            root.to_path_buf(),
            password.map(String::from),
            users.clone(),
            fault.clone(),
        );
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (root, password, seen, faults) =
                    (root.clone(), password.clone(), seen.clone(), faults.clone());
                thread::spawn(move || {
                    let _ = serve(stream, &root, password.as_deref(), &seen, &faults);
                });
            }
        });
        Self { base, users, fault }
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn read_request(reader: &mut impl BufRead) -> std::io::Result<Request> {
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target, String::new()),
    };
    let mut headers = Vec::new();
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let mut req = Request {
        method,
        path,
        query,
        headers,
        body: Vec::new(),
    };
    if req
        .header("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
    {
        loop {
            line.clear();
            reader.read_line(&mut line)?;
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or("0"), 16)
                .unwrap_or(0);
            if size == 0 {
                line.clear();
                reader.read_line(&mut line)?;
                break;
            }
            let mut chunk = vec![0; size];
            reader.read_exact(&mut chunk)?;
            req.body.extend_from_slice(&chunk);
            line.clear();
            reader.read_line(&mut line)?;
        }
    } else if let Some(len) = req.header("content-length").and_then(|v| v.parse().ok()) {
        let mut body = vec![0; len];
        reader.read_exact(&mut body)?;
        req.body = body;
    }
    Ok(req)
}

fn serve(
    stream: TcpStream,
    root: &Path,
    password: Option<&str>,
    seen: &Mutex<Vec<String>>,
    faults: &Mutex<Fault>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    let req = read_request(&mut reader)?;

    // Failure injection, for requests that belong to a push.
    let pushing = req.path.ends_with("/git-receive-pack") || req.query.contains("git-receive-pack");
    let sending = pushing && req.method == "POST";
    let fault = {
        let mut fault = faults.lock().unwrap();
        let now = *fault;
        if sending && matches!(now, Fault::DropBeforeApplying | Fault::DropAfterApplying) {
            *fault = Fault::None;
        }
        now
    };
    if pushing && fault == Fault::PushNeedsLogin {
        return out.write_all(
            b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"soru\"\r\n\
              Content-Length: 0\r\nConnection: close\r\n\r\n",
        );
    }
    if sending && fault == Fault::DropBeforeApplying {
        return Ok(()); // hang up
    }
    let mut user = None;
    if let Some(expected) = password {
        let given = req
            .header("authorization")
            .and_then(|v| v.strip_prefix("Basic "))
            .and_then(decode_base64)
            .and_then(|pair| String::from_utf8(pair).ok());
        match given.as_deref().and_then(|p| p.split_once(':')) {
            Some((u, p)) if p == expected => user = Some(u.to_string()),
            _ => {
                return out.write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"soru\"\r\n\
                      Content-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        }
        seen.lock().unwrap().push(user.clone().unwrap());
    }

    if req.path.ends_with("/info/lfs/objects/batch") || req.path.starts_with("/lfs-store/") {
        return lfs(&mut out, &req, root);
    }

    let mut cmd = Command::new("git");
    cmd.arg("http-backend")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_COUNT", "2")
        .env("GIT_CONFIG_KEY_0", "http.receivepack")
        .env("GIT_CONFIG_VALUE_0", "true")
        .env("GIT_CONFIG_KEY_1", "uploadpack.allowFilter")
        .env("GIT_CONFIG_VALUE_1", "true")
        .env("GIT_PROJECT_ROOT", root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REQUEST_METHOD", &req.method)
        .env("PATH_INFO", &req.path)
        .env("QUERY_STRING", &req.query)
        .env("CONTENT_LENGTH", req.body.len().to_string())
        .env("REMOTE_USER", user.as_deref().unwrap_or("tester"))
        .env("REMOTE_ADDR", "127.0.0.1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(t) = req.header("content-type") {
        cmd.env("CONTENT_TYPE", t);
    }
    if let Some(p) = req.header("git-protocol") {
        cmd.env("GIT_PROTOCOL", p);
    }
    if let Some(e) = req.header("content-encoding") {
        cmd.env("HTTP_CONTENT_ENCODING", e);
    }
    let mut child = cmd.spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let body = req.body;
    let feeder = thread::spawn(move || {
        let _ = stdin.write_all(&body);
    });
    let output = child.wait_with_output()?;
    let _ = feeder.join();
    if sending && fault == Fault::DropAfterApplying {
        return Ok(()); // the push is in, and the answer never leaves
    }

    // CGI output: headers, a blank line, the body.
    let raw = output.stdout;
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, 4))
        .or_else(|| raw.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2)));
    let (head, body) = match split {
        Some((i, n)) => (
            String::from_utf8_lossy(&raw[..i]).into_owned(),
            &raw[i + n..],
        ),
        None => (String::new(), &raw[..]),
    };
    let mut status = "200 OK".to_string();
    let mut response = Vec::new();
    for line in head.lines() {
        if let Some(s) = line.strip_prefix("Status:") {
            status = s.trim().to_string();
        } else if !line.trim().is_empty() {
            response.extend_from_slice(line.trim_end().as_bytes());
            response.extend_from_slice(b"\r\n");
        }
    }
    write!(out, "HTTP/1.1 {status}\r\n")?;
    out.write_all(&response)?;
    write!(
        out,
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    out.write_all(body)?;
    out.flush()
}

/// A minimal Git LFS server: the batch API, plus uploads and downloads under `/lfs-store/`.
fn lfs(out: &mut TcpStream, req: &Request, root: &Path) -> std::io::Result<()> {
    let store = root.join("lfs-store");
    std::fs::create_dir_all(&store)?;
    let host = req.header("host").unwrap_or("127.0.0.1").to_string();
    let reply = |out: &mut TcpStream, status: &str, kind: &str, body: &[u8]| {
        write!(
            out,
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )?;
        out.write_all(body)
    };
    if let Some(oid) = req.path.strip_prefix("/lfs-store/") {
        let file = store.join(oid);
        return match req.method.as_str() {
            "PUT" => {
                std::fs::write(&file, &req.body)?;
                reply(out, "200 OK", "text/plain", b"")
            }
            "GET" => match std::fs::read(&file) {
                Ok(bytes) => reply(out, "200 OK", "application/octet-stream", &bytes),
                Err(_) => reply(out, "404 Not Found", "text/plain", b""),
            },
            _ => reply(out, "405 Method Not Allowed", "text/plain", b""),
        };
    }
    let batch: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
    let operation = batch["operation"].as_str().unwrap_or_default().to_string();
    let objects: Vec<serde_json::Value> = batch["objects"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|o| {
            let oid = o["oid"].as_str().unwrap_or_default().to_string();
            let href = format!("http://{host}/lfs-store/{oid}");
            let have = store.join(&oid).exists();
            match (operation.as_str(), have) {
                ("upload", true) => serde_json::json!({"oid": oid, "size": o["size"]}),
                ("upload", false) => serde_json::json!({
                    "oid": oid, "size": o["size"],
                    "actions": {"upload": {"href": href, "header": {"X-Test": "upload"}}}
                }),
                (_, true) => serde_json::json!({
                    "oid": oid, "size": o["size"],
                    "actions": {"download": {"href": href}}
                }),
                (_, false) => serde_json::json!({
                    "oid": oid, "size": o["size"],
                    "error": {"code": 404, "message": "Object does not exist"}
                }),
            }
        })
        .collect();
    let body =
        serde_json::to_vec(&serde_json::json!({"transfer": "basic", "objects": objects})).unwrap();
    reply(out, "200 OK", "application/vnd.git-lfs+json", &body)
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.trim().bytes().filter(|c| *c != b'=') {
        let value = ALPHABET.iter().position(|a| *a == c)? as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}
