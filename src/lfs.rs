//! Git LFS without git-lfs: pointer files, and moving objects with the LFS batch API.
//!
//! A file whose `.gitattributes` (the folder's own) say `filter=lfs` is committed as a small
//! pointer, and its content goes to the LFS store. soru writes pointers exactly as git-lfs
//! does, uploads before it pushes the commit, and downloads after a pull.
//!
//! Where the store is, by remote:
//! - `https://host/owner/repo(.git)`: the batch API at `https://host/owner/repo.git/info/lfs`.
//! - SSH: `ssh host git-lfs-authenticate <path> <operation>` says where, with a header to
//!   send; without it, the HTTPS address of the same repository.
//! - `file:///path`: git-lfs's local layout, `<repo>/lfs/objects/<aa>/<bb>/<oid>`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::exit::{Code, Exit, Failure, Result};

/// For an LFS file whose contents the store doesn't have.
const MISSING_OBJECT: &str = "the file's contents were never uploaded to the LFS store: \
    whoever committed it needs to push them (`git lfs push --all origin`)";

const VERSION_LINE: &str = "version https://git-lfs.github.com/spec/v1";
const MEDIA_TYPE: &str = "application/vnd.git-lfs+json";

/// What an LFS pointer names: the content's SHA-256 and size.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pointer {
    pub oid: String,
    pub size: u64,
}

/// An LFS file in a local folder: its path (relative to the folder) and pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalObject {
    pub path: String,
    pub pointer: Pointer,
}

impl Pointer {
    /// The pointer file, byte for byte as git-lfs writes it.
    pub fn text(&self) -> String {
        format!(
            "{VERSION_LINE}\noid sha256:{}\nsize {}\n",
            self.oid, self.size
        )
    }

    /// A pointer, if `data` is one (git-lfs's rules: at most 1024 bytes, the version line
    /// first, an `oid sha256:` and a `size`).
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() > 1024 {
            return None;
        }
        let text = std::str::from_utf8(data).ok()?;
        let mut lines = text.strip_suffix('\n')?.split('\n');
        if lines.next()? != VERSION_LINE {
            return None;
        }
        let (mut oid, mut size) = (None, None);
        for line in lines {
            let (key, value) = line.split_once(' ')?;
            match key {
                "oid" => oid = Some(value.strip_prefix("sha256:")?.to_string()),
                "size" => size = Some(value.parse().ok()?),
                _ => {}
            }
        }
        let oid = oid?;
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        (oid.len() == 64 && oid.bytes().all(hex)).then_some(Self { oid, size: size? })
    }

    /// The pointer for the file at `path` (read once, in chunks).
    pub fn of_file(path: &Path) -> Result<Self> {
        let fail = |e: std::io::Error| Failure::io("read", path, &e);
        let mut file = File::open(path).map_err(fail)?;
        let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha256);
        let mut buf = vec![0; 1 << 16];
        let mut size = 0u64;
        loop {
            let n = file.read(&mut buf).map_err(fail)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            size += n as u64;
        }
        let oid = hasher
            .try_finalize()
            .map_err(|e| Failure::bug(format!("couldn't hash {}: {e}", path.display())))?;
        Ok(Self {
            oid: oid.to_hex().to_string(),
            size,
        })
    }
}

/// What git-lfs commits for the file at `path`: its pointer (and the object to upload), or the
/// file itself when it's empty or already a pointer.
pub fn clean(path: &Path) -> Result<(Vec<u8>, Option<Pointer>)> {
    let fail = |e: std::io::Error| Failure::io("read", path, &e);
    let len = fs::metadata(path).map_err(fail)?.len();
    if len == 0 {
        return Ok((Vec::new(), None));
    }
    if len <= 1024 {
        let data = fs::read(path).map_err(fail)?;
        if Pointer::parse(&data).is_some() {
            return Ok((data, None));
        }
    }
    let pointer = Pointer::of_file(path)?;
    Ok((pointer.text().into_bytes(), Some(pointer)))
}

/// Finds HTTPS credentials for a URL (the engine's: token variables, or git's helpers).
pub type Credentials<'a> = &'a mut dyn FnMut(&str) -> Result<Option<(String, String)>>;

/// Upload every object in `objects` (pointer, file) that the store doesn't have yet. Returns
/// how many were sent.
pub fn upload(
    remote: &str,
    refname: &str,
    objects: &[(Pointer, PathBuf)],
    credentials: Credentials<'_>,
) -> Result<usize> {
    let mut unique: BTreeMap<&Pointer, &PathBuf> = BTreeMap::new();
    for (pointer, path) in objects {
        unique.entry(pointer).or_insert(path);
    }
    if unique.is_empty() {
        return Ok(0);
    }
    if let Some(store) = local_store(remote) {
        let mut sent = 0;
        for (pointer, path) in unique {
            let dest = store_path(&store, &pointer.oid);
            if dest.exists() {
                continue;
            }
            let parent = dest.parent().expect("store paths have parents");
            fs::create_dir_all(parent)
                .and_then(|()| fs::copy(path, temp_beside(&dest)))
                .and_then(|_| fs::rename(temp_beside(&dest), &dest))
                .map_err(|e| {
                    Failure::error(format!("couldn't store {} in LFS: {e}", path.display()))
                        .with_hint(format!(
                            "check that your user may write to the LFS store at {}",
                            store.display()
                        ))
                })?;
            sent += 1;
        }
        return Ok(sent);
    }
    let pointers: Vec<Pointer> = unique.keys().map(|p| (*p).clone()).collect();
    let mut api = Api::new(remote, "upload", credentials)?;
    let answer = api.batch(&pointers, Some(refname))?;
    let mut sent = 0;
    for object in answer {
        object.check()?;
        let pointer = Pointer {
            oid: object.oid.clone(),
            size: object.size,
        };
        let Some(actions) = object.actions else {
            continue; // the store has it
        };
        let Some(path) = unique.get(&pointer) else {
            continue;
        };
        if let Some(action) = actions.upload {
            let file = File::open(path).map_err(|e| Failure::io("read", path, &e))?;
            let body = reqwest::blocking::Body::sized(file, pointer.size);
            let request = api
                .client
                .put(&action.href)
                .header("Content-Type", "application/octet-stream")
                .body(body);
            api.send_action(request, &action, "upload")?;
            sent += 1;
        }
        if let Some(action) = actions.verify {
            let body = serde_json::to_vec(&pointer).expect("pointers serialize");
            let request = api
                .client
                .post(&action.href)
                .header("Accept", MEDIA_TYPE)
                .header("Content-Type", MEDIA_TYPE)
                .body(body);
            api.send_action(request, &action, "verify an upload")?;
        }
    }
    Ok(sent)
}

/// Download `wanted` (pointer, where the file goes), checking each against its pointer. A file
/// keeps the permissions of whatever is at its destination (the pointer file).
pub fn download(
    remote: &str,
    wanted: &[(Pointer, PathBuf)],
    credentials: Credentials<'_>,
) -> Result<usize> {
    let mut by_oid: BTreeMap<&Pointer, Vec<&PathBuf>> = BTreeMap::new();
    for (pointer, dest) in wanted {
        by_oid.entry(pointer).or_default().push(dest);
    }
    if by_oid.is_empty() {
        return Ok(0);
    }
    if let Some(store) = local_store(remote) {
        for (pointer, dests) in &by_oid {
            let mut src = File::open(store_path(&store, &pointer.oid)).map_err(|e| {
                Failure::coded(
                    Code::Lfs,
                    format!(
                        "the LFS store at {} doesn't have {} ({e})",
                        store.display(),
                        pointer.oid
                    ),
                )
                .with_hint(MISSING_OBJECT)
            })?;
            write_checked(&mut src, pointer, dests)?;
        }
        return Ok(by_oid.len());
    }
    let pointers: Vec<Pointer> = by_oid.keys().map(|p| (*p).clone()).collect();
    let mut api = Api::new(remote, "download", credentials)?;
    let answer = api.batch(&pointers, None)?;
    let mut done = 0;
    for object in answer {
        object.check()?;
        let pointer = Pointer {
            oid: object.oid.clone(),
            size: object.size,
        };
        let action = object.actions.and_then(|a| a.download).ok_or_else(|| {
            Failure::coded(
                Code::Lfs,
                format!("the LFS store offered no download for {}", pointer.oid),
            )
            .with_hint(MISSING_OBJECT)
        })?;
        let Some(dests) = by_oid.get(&pointer) else {
            continue;
        };
        let request = api.client.get(&action.href);
        let mut response = api.send_action(request, &action, "download")?;
        write_checked(&mut response, &pointer, dests)?;
        done += 1;
    }
    Ok(done)
}

/// Copy `src` into each of `dests` (through a temp file), failing if it doesn't match.
fn write_checked(src: &mut dyn Read, pointer: &Pointer, dests: &[&PathBuf]) -> Result<()> {
    let first = dests[0];
    let temp = temp_beside(first);
    let fail = |e: std::io::Error| Failure::io("write", first, &e);
    let mut out = File::create(&temp).map_err(fail)?;
    let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha256);
    let mut buf = vec![0; 1 << 16];
    let mut size = 0u64;
    loop {
        let n = src.read(&mut buf).map_err(fail)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(fail)?;
        size += n as u64;
    }
    drop(out);
    let oid = hasher
        .try_finalize()
        .map_err(|e| Failure::bug(format!("couldn't hash a download: {e}")))?
        .to_hex()
        .to_string();
    if oid != pointer.oid || size != pointer.size {
        let _ = fs::remove_file(&temp);
        return Err(Failure::coded(
            Code::Lfs,
            format!(
                "the LFS download of {} didn't match its pointer (got {oid}, {size} bytes)",
                first.display()
            ),
        )
        .with_hint(
            "run it again; if it's the same, the copy in the LFS store is damaged, and \
             whoever has the file needs to upload it again",
        ));
    }
    for dest in dests {
        if let Ok(meta) = fs::metadata(dest) {
            let _ = fs::set_permissions(&temp, meta.permissions());
        }
        if *dest == first {
            continue;
        }
        fs::copy(&temp, dest).map_err(|e| Failure::io("write", dest, &e))?;
    }
    fs::rename(&temp, first).map_err(fail)
}

fn temp_beside(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".soru-lfs-tmp");
    path.with_file_name(name)
}

/// For `file://` remotes: the repository's LFS store, as git-lfs lays it out.
fn local_store(remote: &str) -> Option<PathBuf> {
    let path = PathBuf::from(remote.strip_prefix("file://")?);
    let git_dir = path.join(".git");
    Some(
        if git_dir.is_dir() { git_dir } else { path }
            .join("lfs")
            .join("objects"),
    )
}

fn store_path(store: &Path, oid: &str) -> PathBuf {
    store.join(&oid[..2]).join(&oid[2..4]).join(oid)
}

/// A batch API conversation for one operation.
struct Api<'a> {
    client: reqwest::blocking::Client,
    href: String,
    headers: Vec<(String, String)>,
    operation: &'static str,
    credentials: Credentials<'a>,
    login: Option<(String, String)>,
}

#[derive(Serialize)]
struct BatchRequest<'a> {
    operation: &'a str,
    transfers: [&'a str; 1],
    objects: &'a [Pointer],
    #[serde(skip_serializing_if = "Option::is_none", rename = "ref")]
    refspec: Option<RefName<'a>>,
}

#[derive(Serialize)]
struct RefName<'a> {
    name: &'a str,
}

#[derive(Deserialize)]
struct BatchResponse {
    objects: Vec<BatchObject>,
}

#[derive(Deserialize)]
struct BatchObject {
    oid: String,
    size: u64,
    actions: Option<Actions>,
    error: Option<ObjectError>,
}

impl BatchObject {
    fn check(&self) -> Result<()> {
        match &self.error {
            Some(e) => Err(Failure::coded(
                Code::Lfs,
                format!(
                    "the LFS store refused {}: {} ({})",
                    self.oid, e.message, e.code
                ),
            )
            .with_hint(if e.code == 404 {
                MISSING_OBJECT
            } else {
                "check that your login may read and write Git LFS files in this repository"
            })),
            None => Ok(()),
        }
    }
}

#[derive(Deserialize)]
struct ObjectError {
    code: u32,
    message: String,
}

#[derive(Deserialize)]
struct Actions {
    upload: Option<Action>,
    download: Option<Action>,
    verify: Option<Action>,
}

#[derive(Deserialize)]
struct Action {
    href: String,
    #[serde(default)]
    header: BTreeMap<String, String>,
}

/// SSH's answer: where the store is and what to send.
#[derive(Deserialize)]
struct SshAuth {
    href: String,
    #[serde(default)]
    header: BTreeMap<String, String>,
}

impl<'a> Api<'a> {
    fn new(remote: &str, operation: &'static str, credentials: Credentials<'a>) -> Result<Self> {
        let (href, headers) = endpoint(remote, operation)?;
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("soru/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .timeout(None)
            .build()
            .map_err(|e| Failure::bug(format!("couldn't set up HTTPS for LFS: {e}")))?;
        Ok(Self {
            client,
            href,
            headers,
            operation,
            credentials,
            login: None,
        })
    }

    fn batch(&mut self, objects: &[Pointer], refname: Option<&str>) -> Result<Vec<BatchObject>> {
        let body = serde_json::to_vec(&BatchRequest {
            operation: self.operation,
            transfers: ["basic"],
            objects,
            refspec: refname.map(|name| RefName { name }),
        })
        .expect("batch requests serialize");
        let url = format!("{}/objects/batch", self.href);
        for attempt in 0..2 {
            let mut request = self
                .client
                .post(&url)
                .header("Accept", MEDIA_TYPE)
                .header("Content-Type", MEDIA_TYPE)
                .body(body.clone());
            for (k, v) in &self.headers {
                request = request.header(k, v);
            }
            if let Some((user, password)) = &self.login {
                request = request.basic_auth(user, Some(password));
            }
            let response = request.send().map_err(|e| {
                Failure::coded(
                    Code::Lfs,
                    format!("couldn't reach the LFS store at {url}: {e}"),
                )
                .with_hint(
                    "check your network connection, and that the host has Git LFS turned on \
                     for this repository",
                )
            })?;
            let status = response.status();
            let has_auth = self
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("authorization"));
            if status.as_u16() == 401 && attempt == 0 && !has_auth {
                if url.starts_with("http://") {
                    return Err(Failure::coded(
                        Code::InsecureHttp,
                        format!(
                            "the LFS store at {url} wants a password, and soru won't send one over \
                         plain http"
                        ),
                    )
                    .with_hint("use the https:// or SSH address of the repository"));
                }
                self.login = (self.credentials)(&self.href)?;
                if self.login.is_some() {
                    continue;
                }
            }
            if !status.is_success() {
                return Err(http_failure(&url, status, response));
            }
            let unreadable = |e: &dyn std::fmt::Display| {
                Failure::error(format!("couldn't read the LFS store's answer: {e}")).with_hint(
                    "run it again; if it's the same, check that the address is a Git LFS \
                     store (a login page or a proxy answers like this)",
                )
            };
            let text = response.bytes().map_err(|e| unreadable(&e))?;
            let parsed: BatchResponse =
                serde_json::from_slice(&text).map_err(|e| unreadable(&e))?;
            return Ok(parsed.objects);
        }
        unreachable!("the loop returns")
    }

    /// Send a transfer request with the action's headers (and our login, when the action has
    /// none and goes to the same host as the batch API).
    fn send_action(
        &self,
        mut request: reqwest::blocking::RequestBuilder,
        action: &Action,
        what: &str,
    ) -> Result<reqwest::blocking::Response> {
        for (k, v) in &action.header {
            request = request.header(k, v);
        }
        let has_auth = action
            .header
            .keys()
            .any(|k| k.eq_ignore_ascii_case("authorization"));
        if !has_auth
            && same_host(&action.href, &self.href)
            && let Some((user, password)) = &self.login
        {
            request = request.basic_auth(user, Some(password));
        }
        let response = request.send().map_err(|e| {
            Failure::coded(Code::Lfs, format!("couldn't {what} an LFS file: {e}"))
                .with_hint("check your network connection, then run it again")
        })?;
        if !response.status().is_success() {
            let status = response.status();
            return Err(http_failure(&action.href, status, response));
        }
        Ok(response)
    }
}

fn same_host(a: &str, b: &str) -> bool {
    let host = |u: &str| {
        gix::url::parse(gix::bstr::BStr::new(u))
            .ok()
            .and_then(|u| u.host().map(str::to_ascii_lowercase))
    };
    host(a).is_some() && host(a) == host(b)
}

fn http_failure(
    url: &str,
    status: reqwest::StatusCode,
    response: reqwest::blocking::Response,
) -> Failure {
    #[derive(Deserialize)]
    struct Message {
        message: String,
    }
    let body = response.bytes().unwrap_or_default();
    let detail = serde_json::from_slice::<Message>(&body)
        .map(|m| m.message)
        .unwrap_or_else(|_| {
            String::from_utf8_lossy(&body)
                .trim()
                .chars()
                .take(300)
                .collect()
        });
    let code = match status.as_u16() {
        401 | 403 => Code::Auth,
        _ => Code::Lfs,
    };
    let exit = code.exit();
    let mut failure = Failure::coded(code, format!("the LFS store said {status} for {url}"));
    if !detail.is_empty() {
        failure = failure.with_details([detail]);
    }
    if status.as_u16() == 404 {
        failure = failure.with_hint("check that Git LFS is enabled for this repository");
    } else if exit == Exit::Rejected {
        failure = failure.with_hint(
            "check that your credentials can write to this repository (for the native engine: \
             SORU_TOKEN or the host's token variable, or a gh/glab login)",
        );
    } else {
        failure = failure.with_hint(
            "run it again in a while; if it's the same, the host's Git LFS service is the \
             place to look",
        );
    }
    failure
}

/// The batch API's base URL and extra headers for `remote`.
fn endpoint(remote: &str, operation: &str) -> Result<(String, Vec<(String, String)>)> {
    let url = gix::url::parse(gix::bstr::BStr::new(remote)).map_err(|e| {
        Failure::error(format!("couldn't read the remote URL {remote}: {e}"))
            .with_hint("check the remote's address")
    })?;
    let host = url.host().unwrap_or_default().to_string();
    let path = url.path.to_string();
    let path = path.trim_start_matches('/').trim_end_matches('/');
    let path = if path.ends_with(".git") {
        path.to_string()
    } else {
        format!("{path}.git")
    };
    match url.scheme {
        gix::url::Scheme::Https | gix::url::Scheme::Http => {
            let port = url.port.map(|p| format!(":{p}")).unwrap_or_default();
            let scheme = url.scheme.as_str();
            Ok((
                format!("{scheme}://{host}{port}/{path}/info/lfs"),
                Vec::new(),
            ))
        }
        gix::url::Scheme::Ssh => {
            if let Some(auth) = ssh_authenticate(&url, &path, operation) {
                let headers = auth.header.into_iter().collect();
                return Ok((auth.href.trim_end_matches('/').to_string(), headers));
            }
            Ok((format!("https://{host}/{path}/info/lfs"), Vec::new()))
        }
        other => Err(Failure::coded(
            Code::Lfs,
            format!(
                "soru can't reach an LFS store for {} remotes",
                other.as_str()
            ),
        )
        .with_hint("use the https://, SSH or file:// address of the repository")),
    }
}

/// `ssh [user@]host git-lfs-authenticate <path> <operation>`, if the server answers.
fn ssh_authenticate(url: &gix::Url, path: &str, operation: &str) -> Option<SshAuth> {
    let host = url.host()?;
    let target = match url.user() {
        Some(user) => format!("{user}@{host}"),
        None => host.to_string(),
    };
    let mut cmd = Command::new("ssh");
    if let Some(port) = url.port {
        cmd.args(["-p", &port.to_string()]);
    }
    let path = path.trim_start_matches('/');
    // As git-lfs sends it: the path bare when it's plain, quoted otherwise.
    let plain = path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-~".contains(&b));
    let path = if plain {
        path.to_string()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    };
    cmd.arg(target)
        .arg(format!("git-lfs-authenticate {path} {operation}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, write};

    #[test]
    fn pointers_match_git_lfs() {
        let tmp = TempDir::new("lfs-pointer");
        let file = tmp.join("a.bin");
        write(&file, "hello lfs\n");
        let (blob, pointer) = clean(&file).unwrap();
        let pointer = pointer.unwrap();
        // `printf 'hello lfs\n' | git lfs clean`, byte for byte
        let expected = "version https://git-lfs.github.com/spec/v1\n\
                        oid sha256:4859402c258b836d02e955d1090e29f586e58b2040504d68afec3d8d43757bba\n\
                        size 10\n";
        assert_eq!(pointer.text(), expected);
        assert_eq!(pointer.size, 10);
        assert_eq!(String::from_utf8(blob).unwrap(), pointer.text());
        assert_eq!(
            Pointer::parse(pointer.text().as_bytes()),
            Some(pointer.clone())
        );

        // empty files and pointers stay as they are
        let empty = tmp.join("empty.bin");
        write(&empty, "");
        assert_eq!(clean(&empty).unwrap(), (Vec::new(), None));
        let already = tmp.join("ptr.bin");
        write(&already, pointer.text());
        assert_eq!(
            clean(&already).unwrap(),
            (pointer.text().into_bytes(), None)
        );
    }

    #[test]
    fn pointer_parsing_is_strict() {
        let ok = format!("{VERSION_LINE}\noid sha256:{}\nsize 3\n", "a".repeat(64));
        assert!(Pointer::parse(ok.as_bytes()).is_some());
        assert!(
            Pointer::parse(ok.trim_end().as_bytes()).is_none(),
            "needs the newline"
        );
        let upper = ok.replace(&"a".repeat(64), &"A".repeat(64));
        assert!(Pointer::parse(upper.as_bytes()).is_none());
        assert!(Pointer::parse(b"hello\n").is_none());
        let no_size = format!("{VERSION_LINE}\noid sha256:{}\n", "a".repeat(64));
        assert!(Pointer::parse(no_size.as_bytes()).is_none());
    }

    #[test]
    fn endpoints() {
        let e = |r| endpoint(r, "upload").unwrap().0;
        assert_eq!(
            e("https://github.com/o/r.git"),
            "https://github.com/o/r.git/info/lfs"
        );
        assert_eq!(
            e("https://github.com/o/r"),
            "https://github.com/o/r.git/info/lfs"
        );
        assert_eq!(
            e("http://127.0.0.1:8080/remote.git"),
            "http://127.0.0.1:8080/remote.git/info/lfs"
        );
        assert_eq!(
            local_store("file:///srv/r.git"),
            Some(PathBuf::from("/srv/r.git/lfs/objects"))
        );
        assert_eq!(
            store_path(Path::new("/s"), "abcdef"),
            PathBuf::from("/s/ab/cd/abcdef")
        );
    }
}
