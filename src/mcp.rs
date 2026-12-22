//! `soru mcp`: soru as a Model Context Protocol server, so an agent can push, pull or check a
//! folder in one tool call.
//!
//! - **Transport:** stdio. One JSON-RPC message per line on stdin; answers on stdout, one per
//!   line; progress goes to stderr. Paths are relative to the server's working directory.
//! - **Both protocol eras:** clients on the 2026-07-28 spec call `server/discover` and send
//!   `io.modelcontextprotocol/protocolVersion` in every request's `_meta`. Older clients
//!   (2025-11-25 and before) start with `initialize`.
//! - **Tools:** `soru_push`, `soru_pull`, `soru_status`. They never ask questions: a push that
//!   would delete more than 10 files needs `yes: true`. A failure is a tool result with
//!   `isError: true` and the same JSON as `soru --json` (stable `error.code`).

use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::{
    EngineKind, Failure, Mode, PrOutcome, PullOptions, PullRequest, PushOptions, StatusOptions,
    Target, Ui, output,
};

/// The current protocol version: no handshake, version and capabilities in each request.
pub const MODERN: &str = "2026-07-28";
/// Versions that start with `initialize`, newest first.
pub const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const UNSUPPORTED_VERSION: i64 = -32022;

/// Serve MCP on `input` and `output` until the input ends.
pub fn serve(input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    let mut server = Server { legacy: None };
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = server.handle(&line) {
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
    }
    Ok(())
}

struct Server {
    /// The version an `initialize` agreed on (older clients).
    legacy: Option<&'static str>,
}

fn server_info() -> Value {
    json!({ "name": "soru", "version": env!("CARGO_PKG_VERSION") })
}

fn error(id: &Value, code: i64, message: impl Into<String>, data: Option<Value>) -> Value {
    let mut error = json!({ "code": code, "message": message.into() });
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

fn result(id: &Value, mut result: Value) -> Value {
    if let Some(object) = result.as_object_mut() {
        object
            .entry("resultType")
            .or_insert_with(|| "complete".into());
        let meta = object.entry("_meta").or_insert_with(|| json!({}));
        meta[META_SERVER] = server_info();
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

impl Server {
    /// The answer to one line, or nothing (notifications).
    fn handle(&mut self, line: &str) -> Option<Value> {
        let message: Value = match serde_json::from_str(line) {
            Ok(m) => m,
            Err(e) => return Some(error(&Value::Null, PARSE_ERROR, e.to_string(), None)),
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            let id = message.get("id").cloned().unwrap_or(Value::Null);
            return Some(error(&id, INVALID_REQUEST, "not a JSON-RPC request", None));
        };
        // Notifications (no id) get no answer: initialized, cancelled, and anything else.
        let id = message.get("id")?.clone();
        let params = message.get("params").cloned().unwrap_or(json!({}));
        Some(match method {
            "initialize" => self.initialize(&id, &params),
            "server/discover" => result(
                &id,
                json!({
                    "supportedVersions": supported(),
                    "capabilities": { "tools": {} },
                    "instructions": INSTRUCTIONS,
                }),
            ),
            "ping" => result(&id, json!({})),
            "tools/list" | "tools/call" => match self.check_version(&id, &params) {
                Err(answer) => answer,
                Ok(()) if method == "tools/list" => result(&id, json!({ "tools": tools() })),
                Ok(()) => call(&id, &params),
            },
            other => error(
                &id,
                METHOD_NOT_FOUND,
                format!("unknown method {other}"),
                None,
            ),
        })
    }

    fn initialize(&mut self, id: &Value, params: &Value) -> Value {
        let asked = params.get("protocolVersion").and_then(Value::as_str);
        let version = LEGACY
            .iter()
            .find(|v| Some(**v) == asked)
            .copied()
            .unwrap_or(LEGACY[0]);
        self.legacy = Some(version);
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            },
        })
    }

    /// Modern requests name their version in `_meta`; older clients sent `initialize`.
    fn check_version(&self, id: &Value, params: &Value) -> Result<(), Value> {
        let asked = params
            .get("_meta")
            .and_then(|m| m.get(META_VERSION))
            .and_then(Value::as_str);
        match asked {
            Some(MODERN) => Ok(()),
            Some(v) if self.legacy.is_some() && LEGACY.contains(&v) => Ok(()),
            Some(v) => Err(error(
                id,
                UNSUPPORTED_VERSION,
                format!("protocol version {v} isn't supported"),
                Some(json!({ "supported": supported(), "requested": v })),
            )),
            None if self.legacy.is_some() => Ok(()),
            None => Err(error(
                id,
                INVALID_PARAMS,
                format!(
                    "missing _meta[\"{META_VERSION}\"] (send `initialize` first for protocol \
                     versions before {MODERN})"
                ),
                None,
            )),
        }
    }
}

fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN).chain(LEGACY).collect()
}

const INSTRUCTIONS: &str = "soru pushes a local folder into a Git repository at an exact path \
    without cloning it, and pulls one folder back. Targets look like \
    <remote>[@<branch>]:<path>, e.g. owner/repo@main:docs (owner/repo means GitHub). A folder \
    that was pushed or pulled before remembers its target. The first push to a path that already \
    has files deletes the ones your folder doesn't have, unless mode is overlay: use overlay to \
    add files to a shared folder, and dry_run when you don't know what's there. Results and \
    errors are JSON with a stable error.code.";

fn engine_schema() -> Value {
    json!({
        "type": "string",
        "enum": ["git", "native"],
        "description": "git: the system git. native: built in, no git needed. Default: \
                        SORU_ENGINE, else git."
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "soru_push",
            "title": "Push a folder",
            "description": "Push a local folder to <remote>[@<branch>]:<path> as one commit, \
                without cloning. To add files to a path that already has some, use mode overlay: \
                the default, replace, makes the path match the folder and DELETES files the \
                folder doesn't have (listed in unseen_deletions). add creates the path and never \
                overwrites. A folder pushed or pulled before sends only its changes and keeps \
                everyone else's. Use dry_run first when you don't know what's at the path.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dir": { "type": "string", "description": "The local folder." },
                    "target": { "type": "string", "description": "<remote>[@<branch>]:<path>. Default: the folder's saved target." },
                    "mode": { "type": "string", "enum": ["replace", "overlay", "add"], "description": "replace (default): the path becomes the folder, other files there are deleted. overlay: add and update, never delete. add: only create the path." },
                    "message": { "type": "string", "description": "Commit message. Default: soru: update <path>." },
                    "author": { "type": "string", "description": "Commit author, \"Name <email>\"." },
                    "dry_run": { "type": "boolean", "description": "Report what would change, push nothing." },
                    "yes": { "type": "boolean", "description": "Allow deleting more than 10 files upstream (replace mode)." },
                    "branch": { "type": "string", "description": "Push to this branch instead, starting it from the target branch." },
                    "pr": { "type": "boolean", "description": "Push to a soru/<path> branch (or branch) and open a pull request with gh, glab or tea." },
                    "sign": { "type": "boolean", "description": "Sign the commit (true) or not (false). Default: git's commit.gpgsign." },
                    "signoff": { "type": "boolean", "description": "Add a Signed-off-by trailer." },
                    "co_authors": { "type": "array", "items": { "type": "string" }, "description": "\"Name <email>\" for Co-authored-by trailers." },
                    "push_options": { "type": "array", "items": { "type": "string" }, "description": "Push options for the server (git push -o)." },
                    "engine": engine_schema()
                },
                "required": ["dir"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": true }
        },
        {
            "name": "soru_pull",
            "title": "Pull a folder",
            "description": "Download one folder of a repository without cloning it, or bring \
                upstream's changes into a folder that was pushed or pulled before (local changes \
                are kept). Files changed on both sides are left alone unless merge is true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "<remote>[@<branch>]:<path>. Default: the folder's saved target." },
                    "dir": { "type": "string", "description": "Where to. Default: the path's last segment." },
                    "merge": { "type": "boolean", "description": "Merge files changed on both sides (conflict markers where edits overlap)." },
                    "engine": engine_schema()
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true }
        },
        {
            "name": "soru_status",
            "title": "Folder status",
            "description": "For a folder that was pushed or pulled before: what a push would \
                send, what a pull would bring, and what conflicts. Downloads no file contents.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dir": { "type": "string", "description": "The folder." },
                    "engine": engine_schema()
                },
                "required": ["dir"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        }
    ])
}

/// Progress on stderr; never asks.
struct Stderr;

impl Ui for Stderr {
    fn info(&mut self, message: &str) {
        eprintln!("soru: {message}");
    }
    fn warn(&mut self, message: &str) {
        eprintln!("soru: warning: {message}");
    }
    fn confirm(&mut self, _question: &str) -> Option<bool> {
        None
    }
}

/// A tool's outcome: the summary, the JSON, and any failure.
struct Outcome {
    text: String,
    json: Value,
    problem: Option<Failure>,
}

fn call(id: &Value, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let run = match name {
        "soru_push" => push(&args),
        "soru_pull" => pull(&args),
        "soru_status" => status(&args),
        other => return error(id, INVALID_PARAMS, format!("Unknown tool: {other}"), None),
    };
    let command = name.trim_start_matches("soru_");
    let (text, mut json, problem) = match run {
        Ok(outcome) => (outcome.text, outcome.json, outcome.problem),
        Err(failure) => (String::new(), json!({}), Some(failure)),
    };
    if let Some(object) = json.as_object_mut() {
        object.insert("ok".into(), problem.is_none().into());
        object.insert("command".into(), command.into());
        if let Some(problem) = &problem {
            object.insert("error".into(), problem.to_json());
        }
    }
    let mut summary = text;
    if let Some(problem) = &problem {
        summary.push_str(&problem.to_string());
        summary.push('\n');
    }
    result(
        id,
        json!({
            "content": [
                { "type": "text", "text": summary },
                { "type": "text", "text": json.to_string() },
            ],
            "structuredContent": json,
            "isError": problem.is_some(),
        }),
    )
}

/// Read tool arguments with clear errors for wrong types.
/// An argument of the wrong shape: the tool's schema is the place to look.
fn bad_argument(message: impl Into<String>) -> Failure {
    Failure::usage(message).with_hint("check the arguments against the tool's input schema")
}

struct Args<'a>(&'a Value);

impl Args<'_> {
    fn string(&self, key: &str) -> crate::Result<Option<String>> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(bad_argument(format!("{key} should be a string"))),
        }
    }
    fn flag(&self, key: &str) -> crate::Result<Option<bool>> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(bad_argument(format!("{key} should be true or false"))),
        }
    }
    fn strings(&self, key: &str) -> crate::Result<Vec<String>> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(String::from)
                        .ok_or_else(|| bad_argument(format!("{key} should be a list of strings")))
                })
                .collect(),
            Some(_) => Err(bad_argument(format!("{key} should be a list of strings"))),
        }
    }
    fn target(&self) -> crate::Result<Option<Target>> {
        self.string("target")?
            .map(|t| {
                t.parse::<Target>().map_err(|e| {
                    Failure::coded(
                        crate::Code::InvalidTarget,
                        format!("invalid target `{t}`: {e}"),
                    )
                    .with_hint(crate::target::EXAMPLE)
                })
            })
            .transpose()
    }
    fn engine(&self) -> crate::Result<Option<EngineKind>> {
        match self.string("engine")?.as_deref() {
            None => Ok(None),
            Some("git") => Ok(Some(EngineKind::Git)),
            Some("native") => Ok(Some(EngineKind::Native)),
            Some(other) => Err(bad_argument(format!(
                "engine is `{other}`, but it can only be `git` or `native`"
            ))),
        }
    }
    fn known(&self, keys: &[&str]) -> crate::Result<()> {
        if let Some(object) = self.0.as_object()
            && let Some(unknown) = object.keys().find(|k| !keys.contains(&k.as_str()))
        {
            return Err(Failure::usage(format!("unknown argument `{unknown}`"))
                .with_hint(format!("this tool takes: {}", keys.join(", "))));
        }
        Ok(())
    }
}

fn push(args: &Value) -> crate::Result<Outcome> {
    let a = Args(args);
    a.known(&[
        "dir",
        "target",
        "mode",
        "message",
        "author",
        "dry_run",
        "yes",
        "branch",
        "pr",
        "sign",
        "signoff",
        "co_authors",
        "push_options",
        "engine",
    ])?;
    let dir = a
        .string("dir")?
        .ok_or_else(|| bad_argument("dir is required"))?;
    let mut options = PushOptions::new(dir);
    options.target = a.target()?;
    options.mode = match a.string("mode")?.as_deref() {
        None | Some("replace") => Mode::Replace,
        Some("overlay") => Mode::Overlay,
        Some("add") => Mode::Add,
        Some(other) => {
            return Err(bad_argument(format!(
                "mode is `{other}`, but it can only be replace, overlay or add"
            )));
        }
    };
    options.message = a.string("message")?;
    options.author = a.string("author")?;
    options.dry_run = a.flag("dry_run")?.unwrap_or(false);
    options.yes = a.flag("yes")?.unwrap_or(false);
    options.branch = a.string("branch")?;
    options.pr = a.flag("pr")?.unwrap_or(false);
    options.sign = a.flag("sign")?;
    options.signoff = a.flag("signoff")?.unwrap_or(false);
    options.co_authors = a.strings("co_authors")?;
    options.push_options = a.strings("push_options")?;
    options.engine = a.engine()?;
    let mut pushed = crate::push(&options, &mut Stderr)?;
    let mut text = output::render(&pushed.report);
    if let Some(pr) = &pushed.pull_request {
        text.push_str(&output::render_pull_request(pr));
    }
    let json = serde_json::to_value(&pushed).expect("reports serialize");
    let problem = match pushed.pull_request.take() {
        Some(PullRequest {
            outcome: PrOutcome::Failed(failure),
            ..
        }) => Some(failure),
        _ => None,
    };
    Ok(Outcome {
        text,
        json,
        problem,
    })
}

fn pull(args: &Value) -> crate::Result<Outcome> {
    let a = Args(args);
    a.known(&["target", "dir", "merge", "engine"])?;
    let options = PullOptions {
        target: a.target()?,
        dir: a.string("dir")?.map(PathBuf::from),
        merge: a.flag("merge")?.unwrap_or(false),
        engine: a.engine()?,
    };
    let report = crate::pull(&options, &mut Stderr)?;
    Ok(Outcome {
        text: output::render_pull(&report),
        json: serde_json::to_value(&report).expect("reports serialize"),
        problem: report.problem(),
    })
}

fn status(args: &Value) -> crate::Result<Outcome> {
    let a = Args(args);
    a.known(&["dir", "engine"])?;
    let dir = a
        .string("dir")?
        .ok_or_else(|| bad_argument("dir is required"))?;
    let options = StatusOptions {
        dir: PathBuf::from(dir),
        engine: a.engine()?,
    };
    let report = crate::status(&options, &mut Stderr)?;
    Ok(Outcome {
        text: output::render_status(&report),
        json: serde_json::to_value(&report).expect("reports serialize"),
        problem: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(server: &mut Server, message: Value) -> Value {
        server.handle(&message.to_string()).expect("an answer")
    }

    fn modern(method: &str, params: Value) -> Value {
        let mut params = params;
        params["_meta"] = json!({
            META_VERSION: MODERN,
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
    }

    #[test]
    fn modern_clients_discover_and_list() {
        let mut server = Server { legacy: None };
        let discover = ask(&mut server, modern("server/discover", json!({})));
        assert_eq!(discover["result"]["supportedVersions"][0], MODERN);
        assert_eq!(discover["result"]["resultType"], "complete");
        assert_eq!(discover["result"]["_meta"][META_SERVER]["name"], "soru");
        let list = ask(&mut server, modern("tools/list", json!({})));
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["soru_push", "soru_pull", "soru_status"]);
    }

    #[test]
    fn modern_requests_need_a_known_version() {
        let mut server = Server { legacy: None };
        let bare = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        assert_eq!(ask(&mut server, bare)["error"]["code"], INVALID_PARAMS);
        let mut old = modern("tools/list", json!({}));
        old["params"]["_meta"][META_VERSION] = "2099-01-01".into();
        let answer = ask(&mut server, old);
        assert_eq!(answer["error"]["code"], UNSUPPORTED_VERSION);
        assert_eq!(answer["error"]["data"]["requested"], "2099-01-01");
    }

    #[test]
    fn legacy_clients_initialize_first() {
        let mut server = Server { legacy: None };
        let init = ask(
            &mut server,
            json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
                    "params": { "protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": { "name": "t", "version": "1" } } }),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["serverInfo"]["name"], "soru");
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(server.handle(&note.to_string()).is_none());
        let list = ask(
            &mut server,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        );
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 3);

        // an unknown version gets the newest legacy one
        let mut other = Server { legacy: None };
        let init = ask(
            &mut other,
            json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
                    "params": { "protocolVersion": "1999-01-01" } }),
        );
        assert_eq!(init["result"]["protocolVersion"], LEGACY[0]);
    }

    #[test]
    fn bad_messages() {
        let mut server = Server {
            legacy: Some(LEGACY[0]),
        };
        assert_eq!(
            server.handle("{not json").unwrap()["error"]["code"],
            PARSE_ERROR
        );
        let unknown = json!({ "jsonrpc": "2.0", "id": 3, "method": "nope" });
        assert_eq!(ask(&mut server, unknown)["error"]["code"], METHOD_NOT_FOUND);
        let tool = json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call",
                           "params": { "name": "rm_rf", "arguments": {} } });
        assert_eq!(ask(&mut server, tool)["error"]["code"], INVALID_PARAMS);
        let bad = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call",
                          "params": { "name": "soru_status", "arguments": { "dir": 7 } } });
        let answer = ask(&mut server, bad);
        assert_eq!(answer["result"]["isError"], true);
        assert_eq!(
            answer["result"]["structuredContent"]["error"]["code"],
            "usage"
        );
    }
}
