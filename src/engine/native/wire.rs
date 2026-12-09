//! The Git wire protocol for the native engine. Fetching uses gix over protocol v2. Pushing is
//! soru's own: gix has no push, so this writes the pack and talks to receive-pack itself.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;

use gix::ObjectId;
use gix::objs::Kind;
use gix::protocol::fetch::{Arguments, Response};
use gix::protocol::transport::client::blocking_io::{Transport, TransportV2Ext, connect};
use gix::protocol::transport::client::{MessageKind, WriteMode};
use gix::protocol::transport::{Protocol, Service};
use gix::protocol::{Command, Handshake};

use super::auth::Auth;
use crate::exit::{Code, Failure, Result};

/// A reference as `ls-refs` lists it.
pub struct RemoteRef {
    pub name: String,
    pub target: ObjectId,
    /// What a symbolic ref (`HEAD`) points to.
    pub symref: Option<String>,
}

/// A connection to upload-pack (fetching), kept open for the whole run.
pub struct Upload {
    remote: String,
    transport: Box<dyn Transport + Send>,
    handshake: Handshake,
}

fn connect_to(remote: &str, version: Protocol) -> Result<Box<dyn Transport + Send>> {
    let options = connect::Options {
        version,
        ..Default::default()
    };
    connect::connect(remote, options).map_err(|e| {
        Failure::coded(Code::Network, format!("couldn't connect to {remote}"))
            .with_details(chain(&e))
            .with_hint("check the remote's address and your network connection")
    })
}

/// A failed conversation with the remote: refusals (auth, permissions, missing repository)
/// exit 4, everything else exits 1. Same rules as the git engine.
fn remote_failure(remote: &str, what: &str, e: &dyn std::error::Error) -> Failure {
    let lines = chain(e);
    if lines.iter().any(|l| l.contains("in clear text over http")) {
        return Failure::coded(
            Code::InsecureHttp,
            format!("{remote} wants a password, and soru won't send a token over plain http"),
        )
        .with_hint("use the https:// or SSH address of the repository");
    }
    if crate::engine::git_cli::is_refusal(&lines.join("\n")) || mentions_auth(&lines) {
        Failure::coded(Code::Auth, format!("{remote} refused to let soru {what}"))
            .with_details(lines)
            .with_hint(
                "check that the repository exists and that you can push to it: set SORU_TOKEN (or \
             the host's token variable), log in with gh or glab, or use an SSH remote",
            )
    } else {
        Failure::coded(Code::Network, format!("couldn't reach {remote} to {what}"))
            .with_details(lines)
            .with_hint("check the remote's address and your network connection")
    }
}

fn mentions_auth(lines: &[String]) -> bool {
    lines.iter().any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("authentication") || l.contains("credentials") || l.contains("unauthorized")
    })
}

/// Whether the server says its objects use SHA-256 (`object-format=sha256`).
fn is_sha256(caps: &gix::protocol::transport::client::Capabilities) -> bool {
    caps.capability("object-format")
        .and_then(|c| c.value().map(|v| v == "sha256"))
        .unwrap_or(false)
}

/// An error and its causes, one per line, without repeats.
pub fn chain(e: &dyn std::error::Error) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut next: Option<&dyn std::error::Error> = Some(e);
    while let Some(err) = next {
        let text = err.to_string();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if !lines.iter().any(|l| l == line) {
                lines.push(line.to_string());
            }
        }
        next = err.source();
    }
    lines
}

impl Upload {
    pub fn open(remote: &str) -> Result<Self> {
        let mut transport = connect_to(remote, Protocol::V2)?;
        let mut auth = Auth::new(remote);
        let handshake = gix::protocol::handshake(
            &mut transport,
            Service::UploadPack,
            |action| Ok(auth.answer(action)),
            Vec::new(),
            &mut gix::progress::Discard,
        )
        .map_err(|e| remote_failure(remote, "fetch", &e))?;
        if is_sha256(&handshake.capabilities) {
            return Err(crate::engine::sha256_unsupported(remote));
        }
        if handshake.server_protocol_version != Protocol::V2 {
            return Err(Failure::coded(
                Code::UnsupportedServer,
                format!("{remote} doesn't speak Git protocol v2, which the native engine needs"),
            )
            .with_hint("use --engine git for this remote"));
        }
        Ok(Self {
            remote: remote.to_string(),
            transport,
            handshake,
        })
    }

    /// Whether the server takes `filter` (partial clone) arguments.
    pub fn can_filter(&self) -> bool {
        let features = Command::Fetch.default_features(Protocol::V2, &self.handshake.capabilities);
        Arguments::new(Protocol::V2, features, false).can_use_filter()
    }

    /// `ls-refs` for refs starting with any of `prefixes`.
    pub fn ls_refs(&mut self, prefixes: &[&str]) -> Result<Vec<RemoteRef>> {
        let mut args: Vec<gix::bstr::BString> = vec!["symrefs".into()];
        args.extend(prefixes.iter().map(|p| format!("ref-prefix {p}").into()));
        let mut reader = self
            .transport
            .invoke(
                "ls-refs",
                std::iter::empty::<(&str, Option<&str>)>(),
                Some(args.into_iter()),
                false,
            )
            .map_err(|e| remote_failure(&self.remote, "list branches", &e))?;
        let mut text = String::new();
        reader
            .read_to_string(&mut text)
            .map_err(|e| remote_failure(&self.remote, "list branches", &e))?;
        let mut refs = Vec::new();
        for line in text.lines() {
            let mut fields = line.split(' ');
            let (Some(oid), Some(name)) = (fields.next(), fields.next()) else {
                continue;
            };
            let Ok(target) = ObjectId::from_hex(oid.as_bytes()) else {
                continue; // "unborn HEAD …"
            };
            let symref = fields
                .find_map(|f| f.strip_prefix("symref-target:"))
                .map(String::from);
            refs.push(RemoteRef {
                name: name.to_string(),
                target,
                symref,
            });
        }
        Ok(refs)
    }

    /// Fetch `wants` (and, with `deepen`, a depth of one) with an optional object filter, and
    /// store the pack in `pack_dir`. Returns the new pack's index, if the pack had objects.
    pub fn fetch(
        &mut self,
        wants: &[ObjectId],
        filter: Option<&str>,
        deepen: bool,
        pack_dir: &Path,
    ) -> Result<Option<PathBuf>> {
        let fail = |e: &dyn std::error::Error| remote_failure(&self.remote, "fetch", e);
        let version = self.handshake.server_protocol_version;
        let features = Command::Fetch.default_features(version, &self.handshake.capabilities);
        let mut args = Arguments::new(version, features, false);
        for want in wants {
            args.want(want);
        }
        if deepen {
            args.deepen(1);
        }
        if let Some(filter) = filter {
            args.filter(filter);
        }
        let mut reader = args.send(&mut self.transport, true).map_err(|e| fail(&e))?;
        let response =
            Response::from_line_reader(version, &mut reader, true, false).map_err(|e| fail(&e))?;
        if !response.has_pack() {
            return Err(
                Failure::error(format!("{} sent no objects for a fetch", self.remote))
                    .with_hint(super::TRY_GIT),
            );
        }
        let errors = Rc::new(RefCell::new(String::new()));
        let sink = Rc::clone(&errors);
        reader.set_progress_handler(Some(Box::new(move |is_err: bool, data: &[u8]| {
            if is_err {
                sink.borrow_mut().push_str(&String::from_utf8_lossy(data));
            }
            std::ops::ControlFlow::Continue(())
        })));
        let outcome = gix::odb::pack::Bundle::write_to_directory(
            &mut reader,
            Some(pack_dir),
            &mut gix::progress::Discard,
            &AtomicBool::new(false),
            None::<gix::odb::Handle>,
            gix::hash::Kind::Sha1,
            Default::default(),
        )
        .map_err(|e| {
            let mut f = fail(&e);
            f.details.extend(errors.borrow().lines().map(String::from));
            f
        })?;
        // Read up to the final flush, or the next request on this connection fails.
        if reader.stopped_at().is_none() {
            let mut rest = Vec::new();
            reader.read_to_end(&mut rest).map_err(|e| fail(&e))?;
        }
        Ok(outcome.index_path)
    }
}

/// How receive-pack answered.
#[derive(Debug, PartialEq, Eq)]
pub enum PushReport {
    Ok,
    /// The branch isn't where we built on.
    Stale,
    /// Refused, with the host's reasons.
    Refused(Vec<String>),
}

/// What to push: `new` to `refname`, only if it's still at `expected` (`None`: doesn't exist).
pub struct PushRequest<'a> {
    pub refname: &'a str,
    pub expected: Option<ObjectId>,
    pub new: ObjectId,
    pub pack: &'a [u8],
    pub options: &'a [String],
}

/// Connect to receive-pack (the host's receiving side) and read what it advertises. A login
/// that can't push is turned away here, before anything is sent.
fn receive(remote: &str) -> Result<(Box<dyn Transport + Send>, Handshake)> {
    let mut transport = connect_to(remote, Protocol::V1)?;
    let mut auth = Auth::new(remote);
    let handshake = gix::protocol::handshake(
        &mut transport,
        Service::ReceivePack,
        |action| Ok(auth.answer(action)),
        Vec::new(),
        &mut gix::progress::Discard,
    )
    .map_err(|e| remote_failure(remote, "push", &e))?;
    if is_sha256(&handshake.capabilities) {
        return Err(crate::engine::sha256_unsupported(remote));
    }
    Ok((transport, handshake))
}

/// Whether the host lets this login push, without pushing: connect to receive-pack, then
/// leave.
pub fn can_push(remote: &str) -> Result<()> {
    let (mut transport, _) = receive(remote)?;
    // Over HTTP that request stood alone. A connection (SSH, a local process) is now waiting
    // for commands: a flush says there are none, so it ends quietly instead of reporting
    // that we hung up.
    if transport.connection_persists_across_multiple_requests()
        && let Ok(request) = transport.request(WriteMode::Binary, MessageKind::Flush, false)
    {
        let (mut writer, mut reader) = request.into_parts();
        let _ = writer.write_all(b"0000").and_then(|()| writer.flush());
        drop(writer);
        let _ = reader.read_to_end(&mut Vec::new());
    }
    Ok(())
}

/// Push over receive-pack. The update is a compare-and-swap against `expected`, so a branch
/// that moved is never overwritten.
pub fn push(remote: &str, req: &PushRequest<'_>) -> Result<PushReport> {
    let fail = |e: &dyn std::error::Error| remote_failure(remote, "push", e);
    let (mut transport, handshake) = receive(remote)?;
    let advertised = handshake
        .refs
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find_map(|r| {
            let (name, target, _) = r.unpack();
            (name == req.refname.as_bytes())
                .then(|| target.map(ToOwned::to_owned))
                .flatten()
        });
    if advertised != req.expected {
        return Ok(PushReport::Stale);
    }
    let caps = &handshake.capabilities;
    if !caps.contains("report-status") {
        return Err(Failure::coded(
            Code::UnsupportedServer,
            format!("{remote} doesn't report push results, which the native engine needs"),
        )
        .with_hint("use --engine git for this remote"));
    }
    let sideband = caps.contains("side-band-64k");
    if !req.options.is_empty() && !caps.contains("push-options") {
        return Err(
            Failure::usage(format!("{remote} doesn't accept push options (-o)"))
                .with_hint("leave out -o for this host"),
        );
    }

    let zero = ObjectId::null(gix::hash::Kind::Sha1);
    let old = req.expected.unwrap_or(zero);
    let mut wanted = vec!["report-status"];
    if sideband {
        wanted.push("side-band-64k");
    }
    if !req.options.is_empty() {
        wanted.push("push-options");
    }
    let agent = format!("agent=soru/{}", env!("CARGO_PKG_VERSION"));
    wanted.push(&agent);
    let command = format!("{old} {} {}\0{}\n", req.new, req.refname, wanted.join(" "));

    let request = transport
        .request(WriteMode::Binary, MessageKind::Flush, false)
        .map_err(|e| fail(&e))?;
    let (mut writer, mut reader) = request.into_parts();
    let sent = (|| -> std::io::Result<()> {
        pkt_line(&mut writer, command.as_bytes())?;
        writer.write_all(b"0000")?;
        if !req.options.is_empty() {
            for option in req.options {
                pkt_line(&mut writer, option.as_bytes())?;
            }
            writer.write_all(b"0000")?;
        }
        writer.write_all(req.pack)?;
        writer.flush()
    })();
    drop(writer);
    sent.map_err(|e| fail(&e))?;

    let messages = Rc::new(RefCell::new(String::new()));
    let mut status = Vec::new();
    if sideband {
        let sink = Rc::clone(&messages);
        reader.set_progress_handler(Some(Box::new(move |_is_err: bool, data: &[u8]| {
            sink.borrow_mut().push_str(&String::from_utf8_lossy(data));
            std::ops::ControlFlow::Continue(())
        })));
        let mut band = Vec::new();
        reader.read_to_end(&mut band).map_err(|e| fail(&e))?;
        status = split_pkt_lines(&band);
    } else {
        let mut text = String::new();
        reader.read_to_string(&mut text).map_err(|e| fail(&e))?;
        status.extend(text.lines().map(String::from));
    }
    let remote_lines: Vec<String> = messages
        .borrow()
        .split(['\n', '\r'])
        .map(|l| l.trim().trim_start_matches("remote:").trim())
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    classify(&status, req.refname, remote_lines)
}

/// Turn report-status lines into an outcome.
fn classify(status: &[String], refname: &str, remote_lines: Vec<String>) -> Result<PushReport> {
    for line in status {
        if let Some(problem) = line.strip_prefix("unpack ")
            && problem != "ok"
        {
            return Err(Failure::error("the host couldn't unpack what soru sent")
                .with_details(std::iter::once(problem.to_string()).chain(remote_lines))
                .with_hint(format!("nothing was pushed; {}", super::TRY_GIT)));
        }
    }
    for line in status {
        if line == &format!("ok {refname}") {
            return Ok(PushReport::Ok);
        }
        if let Some(reason) = line.strip_prefix(&format!("ng {refname} ")) {
            let lower = reason.to_ascii_lowercase();
            let moved = [
                "failed to update ref",
                "failed to lock",
                "cannot lock",
                "stale",
                "fetch first",
                "non-fast-forward",
            ]
            .iter()
            .any(|n| lower.contains(n));
            if moved {
                return Ok(PushReport::Stale);
            }
            let mut why = vec![reason.to_string()];
            why.extend(remote_lines);
            return Ok(PushReport::Refused(why));
        }
    }
    Err(
        Failure::error("the host didn't say whether the push worked")
            .with_details(status.iter().cloned().chain(remote_lines))
            .with_hint(
                "look at the branch on the host before pushing again; in a tracked folder, \
                 `soru status` shows whether it landed",
            ),
    )
}

fn pkt_line(out: &mut dyn Write, data: &[u8]) -> std::io::Result<()> {
    write!(out, "{:04x}", data.len() + 4)?;
    out.write_all(data)
}

/// The text of each pkt-line in `bytes` (flushes skipped).
fn split_pkt_lines(bytes: &[u8]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let len = std::str::from_utf8(&bytes[i..i + 4])
            .ok()
            .and_then(|h| usize::from_str_radix(h, 16).ok());
        let Some(len) = len else { break };
        if len < 4 {
            i += 4;
            continue;
        }
        let end = (i + len).min(bytes.len());
        lines.push(
            String::from_utf8_lossy(&bytes[i + 4..end])
                .trim_end()
                .to_string(),
        );
        i = end;
    }
    lines
}

/// A pack of whole (undeltified) objects, as receive-pack takes it.
pub fn write_pack(objects: &[(Kind, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(b"PACK");
    out.extend_from_slice(&2u32.to_be_bytes());
    out.extend_from_slice(&(objects.len() as u32).to_be_bytes());
    for (kind, data) in objects {
        let code: u8 = match kind {
            Kind::Commit => 1,
            Kind::Tree => 2,
            Kind::Blob => 3,
            Kind::Tag => 4,
        };
        let mut size = data.len();
        let mut byte = (code << 4) | (size & 0x0f) as u8;
        size >>= 4;
        while size > 0 {
            out.push(byte | 0x80);
            byte = (size & 0x7f) as u8;
            size >>= 7;
        }
        out.push(byte);
        let mut z = gix::zlib::stream::deflate::Write::new(Vec::new(), Default::default());
        z.write_all(data)
            .and_then(|()| z.flush())
            .map_err(|e| Failure::bug(format!("couldn't compress an object: {e}")))?;
        out.extend_from_slice(&z.into_inner());
    }
    let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha1);
    hasher.update(&out);
    let trailer = hasher
        .try_finalize()
        .map_err(|e| Failure::bug(format!("couldn't hash the pack: {e}")))?;
    out.extend_from_slice(trailer.as_slice());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkt_lines_split() {
        let bytes = b"000eunpack ok\n0016ok refs/heads/main\n0000";
        assert_eq!(split_pkt_lines(bytes), ["unpack ok", "ok refs/heads/main"]);
    }

    #[test]
    fn report_status() {
        let s = |lines: &[&str]| lines.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        let r = "refs/heads/main";
        assert_eq!(
            classify(&s(&["unpack ok", "ok refs/heads/main"]), r, vec![]).unwrap(),
            PushReport::Ok
        );
        assert_eq!(
            classify(
                &s(&["unpack ok", "ng refs/heads/main failed to update ref"]),
                r,
                vec![]
            )
            .unwrap(),
            PushReport::Stale
        );
        assert_eq!(
            classify(
                &s(&["unpack ok", "ng refs/heads/main pre-receive hook declined"]),
                r,
                vec!["GH006: Protected branch update failed".into()]
            )
            .unwrap(),
            PushReport::Refused(vec![
                "pre-receive hook declined".into(),
                "GH006: Protected branch update failed".into()
            ])
        );
        assert!(classify(&s(&["unpack index-pack failed"]), r, vec![]).is_err());
        assert!(classify(&s(&[]), r, vec![]).is_err());
    }
}
