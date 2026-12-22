//! What 0.9 froze, and 1.0 promises: the commands and their flags, the `--json` fields, the
//! error and exit codes, the MCP tools, the GitHub Action's inputs and outputs, and the
//! `.soru/` files of every 0.x release. `docs/src/docs/reference/stability.md` says the same
//! for users.
//!
//! Each list here is the frozen part. Adding is fine (a new flag, field, code, check or tool
//! passes), but a name that goes away, changes type or changes meaning fails: that needs a
//! new major version. When something is added on purpose, add it to its list too, so it's
//! frozen from then on. Runs on whichever engine `SORU_ENGINE` names.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[path = "common/bin.rs"]
mod bin;
#[path = "common/files.rs"]
mod files;

use bin::{Run, arguments, flags, flat, p, shorts, soru, soru_in};
use common::{BareRemote, Mirror, TempDir, seed, write};
use serde_json::Value;

// ── the commands ───────────────────────────────────────────────────────────

/// A command: its positional arguments in order, and its long flags with their short ones.
struct Frozen {
    name: &'static str,
    args: &'static [&'static str],
    flags: &'static [(&'static str, Option<&'static str>)],
    /// Flags whose values are frozen too.
    values: &'static [(&'static str, &'static [&'static str])],
}

/// On every command.
const GLOBAL: &[(&str, Option<&str>)] =
    &[("--engine", None), ("--json", None), ("--help", Some("-h"))];
const ENGINES: (&str, &[&str]) = ("--engine", &["git", "native"]);

const COMMANDS: &[Frozen] = &[
    Frozen {
        name: "push",
        args: &["DIR", "TARGET"],
        flags: &[
            ("--message", Some("-m")),
            ("--author", None),
            ("--mode", None),
            ("--dry-run", None),
            ("--yes", Some("-y")),
            ("--branch", None),
            ("--pr", None),
            ("--sign", None),
            ("--no-sign", None),
            ("--signoff", None),
            ("--co-author", None),
            ("--push-option", Some("-o")),
        ],
        values: &[("--mode", &["replace", "overlay", "add"]), ENGINES],
    },
    Frozen {
        name: "pull",
        args: &["TARGET", "DIR"],
        flags: &[("--merge", None)],
        values: &[ENGINES],
    },
    Frozen {
        name: "status",
        args: &["DIR"],
        flags: &[],
        values: &[ENGINES],
    },
    Frozen {
        name: "doctor",
        args: &["TARGET"],
        flags: &[],
        values: &[ENGINES],
    },
    Frozen {
        name: "mcp",
        args: &[],
        flags: &[],
        values: &[ENGINES],
    },
    Frozen {
        name: "completions",
        args: &["SHELL"],
        flags: &[],
        values: &[ENGINES],
    },
    Frozen {
        name: "man",
        args: &["COMMAND"],
        flags: &[("--dir", None)],
        values: &[ENGINES],
    },
    Frozen {
        name: "self update",
        args: &[],
        flags: &[("--check", None)],
        values: &[ENGINES],
    },
];

/// The values a choice has in `--help`: `- git: …` lines, or `[possible values: a, b]`.
fn offers(help: &str, value: &str) -> bool {
    let help = flat(help);
    help.contains(&format!("- {value}:"))
        || help
            .split("[possible values: ")
            .skip(1)
            .filter_map(|rest| rest.split(']').next())
            .any(|list| list.split(", ").any(|v| v == value))
}

#[test]
fn the_commands_and_their_flags_stay() {
    let root = soru(&["--help"]);
    root.ok();
    let listed: BTreeSet<&str> = root
        .stdout
        .lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    for command in COMMANDS {
        let first = command.name.split(' ').next().unwrap();
        assert!(listed.contains(first), "`soru {}` is gone", command.name);
    }
    let root_flags = flags(&root.stdout);
    for flag in ["--engine", "--json", "--help", "--version"] {
        assert!(root_flags.contains(flag), "`soru {flag}` is gone");
    }
    assert_eq!(
        shorts(&root.stdout).get("--version").map(String::as_str),
        Some("-V")
    );

    // `self update` is known by its other name too.
    soru(&["self", "upgrade", "--help"]).ok();

    for command in COMMANDS {
        let mut words: Vec<&str> = command.name.split(' ').collect();
        words.push("--help");
        let run = soru(&words);
        run.ok();
        let help = &run.stdout;
        let name = command.name;

        // Arguments keep their order; a new one can only come after them.
        let args = arguments(help);
        assert!(
            args.len() >= command.args.len() && args[..command.args.len()] == *command.args,
            "the arguments of `soru {name}` were {:?}, and are {args:?}",
            command.args
        );

        let have = flags(help);
        let short = shorts(help);
        for (long, letter) in command.flags.iter().chain(GLOBAL) {
            assert!(have.contains(*long), "`soru {name} {long}` is gone");
            assert_eq!(
                short.get(*long).map(String::as_str),
                *letter,
                "the short flag of `soru {name} {long}` changed"
            );
        }
        for (flag, values) in command.values {
            for value in *values {
                assert!(offers(help, value), "`soru {name} {flag} {value}` is gone");
            }
        }
    }

    // Two arguments whose values are frozen: the shells and the man page names.
    let completions = soru(&["completions", "--help"]).stdout;
    for shell in ["bash", "elvish", "fish", "powershell", "zsh"] {
        assert!(
            offers(&completions, shell),
            "`soru completions {shell}` is gone"
        );
    }
    let man = soru(&["man", "--help"]).stdout;
    for page in [
        "push",
        "pull",
        "status",
        "doctor",
        "mcp",
        "completions",
        "man",
        "self",
    ] {
        assert!(offers(&man, page), "`soru man {page}` is gone");
    }
}

// ── --json ─────────────────────────────────────────────────────────────────

/// A field and the JSON types it may have (`null` included where it may be missing a value).
type Fields = &'static [(&'static str, &'static [&'static str])];

const PUSH: Fields = &[
    ("ok", &["bool"]),
    ("command", &["string"]),
    ("status", &["string"]),
    ("remote", &["string"]),
    ("branch", &["string"]),
    ("path", &["string"]),
    ("base", &["string"]),
    ("changes", &["array"]),
    ("to_pull", &["array"]),
    ("replaces", &["string", "null"]),
    ("into", &["string", "null"]),
    ("branch_exists", &["bool"]),
    ("unseen_deletions", &["array"]),
];
const PULL: Fields = &[
    ("ok", &["bool"]),
    ("command", &["string"]),
    ("remote", &["string"]),
    ("branch", &["string"]),
    ("path", &["string"]),
    ("dir", &["string"]),
    ("tip", &["string"]),
    ("fresh", &["bool"]),
    ("changes", &["array"]),
    ("merged", &["array"]),
    ("conflicts", &["array"]),
    ("unmerged", &["array"]),
    ("kept", &["array"]),
    ("restored", &["array"]),
    ("skipped", &["array"]),
    ("to_push", &["number"]),
];
const STATUS: Fields = &[
    ("ok", &["bool"]),
    ("command", &["string"]),
    ("remote", &["string"]),
    ("branch", &["string"]),
    ("path", &["string"]),
    ("dir", &["string"]),
    ("tip", &["string"]),
    ("base", &["string", "null"]),
    ("to_push", &["array"]),
    ("to_pull", &["array"]),
    ("conflicts", &["array"]),
    ("unresolved", &["array"]),
];
const DOCTOR: Fields = &[
    ("ok", &["bool"]),
    ("command", &["string"]),
    ("version", &["string"]),
    ("engine", &["string"]),
    ("remote", &["string", "null"]),
    ("branch", &["string", "null"]),
    ("path", &["string", "null"]),
    ("dir", &["string", "null"]),
    ("checks", &["array"]),
];
const CHECK: Fields = &[
    ("name", &["string"]),
    ("status", &["string"]),
    ("found", &["string"]),
    ("details", &["array"]),
    ("hint", &["string", "null"]),
];
const CHANGE: Fields = &[("kind", &["string"]), ("path", &["string"])];
const FAILURE: Fields = &[
    ("ok", &["bool"]),
    ("command", &["string", "null"]),
    ("error", &["object"]),
];
const ERROR: Fields = &[
    ("code", &["string"]),
    ("exit", &["number"]),
    ("message", &["string"]),
    ("details", &["array"]),
    ("hint", &["string", "null"]),
];
const PULL_REQUEST: Fields = &[
    ("noun", &["string"]),
    ("from", &["string"]),
    ("into", &["string"]),
    ("state", &["string"]),
];

const PUSH_STATUSES: &[&str] = &["pushed", "up-to-date", "dry-run"];
const CHANGE_KINDS: &[&str] = &["added", "modified", "deleted"];
const PR_STATES: &[&str] = &[
    "opened",
    "already-open",
    "would-open",
    "not-needed",
    "failed",
];
const CHECK_STATUSES: &[&str] = &["ok", "warning", "failed", "note"];
const CHECK_NAMES: &[&str] = &[
    "soru",
    "git",
    "engine",
    "identity",
    "signing",
    "folder",
    "credentials",
    "remote",
    "branch",
    "filters",
    "path",
    "push-access",
    "protection",
    "pull-requests",
];

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[track_caller]
fn has(object: &Value, fields: Fields, what: &str) {
    for (name, types) in fields {
        let value = object
            .get(*name)
            .unwrap_or_else(|| panic!("{what} lost `{name}`: {object}"));
        assert!(
            types.contains(&kind(value)),
            "{what}'s `{name}` is a {}, and was {types:?}: {object}",
            kind(value)
        );
    }
}

#[track_caller]
fn one_of(value: &Value, allowed: &[&str], what: &str) {
    let text = value.as_str().unwrap_or_default();
    assert!(
        allowed.contains(&text),
        "{what} `{text}` isn't one of {allowed:?}"
    );
}

#[track_caller]
fn json(run: &Run) -> Value {
    let line = run.stdout.trim();
    assert_eq!(line.lines().count(), 1, "one line of JSON: {}", run.stdout);
    serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {}", run.stdout))
}

#[track_caller]
fn push_report(v: &Value, what: &str) {
    has(v, PUSH, what);
    one_of(&v["status"], PUSH_STATUSES, "a push status");
    for change in v["changes"].as_array().unwrap() {
        has(change, CHANGE, "a change");
        one_of(&change["kind"], CHANGE_KINDS, "a change kind");
    }
}

#[track_caller]
fn failure(v: &Value, what: &str) {
    has(v, FAILURE, what);
    assert_eq!(v["ok"], false);
    has(&v["error"], ERROR, what);
}

#[test]
fn the_json_fields_stay() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("site/old.txt", b"old\n")], true);
    let target = format!("{}@main:site", remote.url);
    let local = TempDir::new("contract-json");
    write(&local.join("new.txt"), "new\n");
    let dir = p(local.path());

    let dry = soru(&["--json", "push", "--dry-run", dir, &target]);
    dry.ok();
    push_report(&json(&dry), "a dry run");

    let pushed = soru(&["--json", "push", dir, &target]);
    pushed.ok();
    let v = json(&pushed);
    push_report(&v, "a push");
    has(&v, &[("commit", &["string"])], "a push");

    let again = soru(&["--json", "push", dir]);
    again.ok();
    push_report(&json(&again), "a push with nothing to do");

    let status = soru(&["--json", "status", dir]);
    status.ok();
    has(&json(&status), STATUS, "status");

    let into = TempDir::new("contract-pull");
    let pulled = into.join("site");
    let pull = soru(&["--json", "pull", &target, p(&pulled)]);
    pull.ok();
    has(&json(&pull), PULL, "pull");

    let doctor = soru(&["--json", "doctor", &target]);
    doctor.ok();
    let v = json(&doctor);
    has(&v, DOCTOR, "doctor");
    for check in v["checks"].as_array().unwrap() {
        has(check, CHECK, "a check");
        one_of(&check["status"], CHECK_STATUSES, "a check status");
        one_of(&check["name"], CHECK_NAMES, "a check name");
    }

    // A pull request, from a dry run on a host soru recognises.
    let pr = bin::soru_with(
        &["--json", "push", "--pr", "--dry-run", dir, &target],
        &[("SORU_FORGE", "github")],
        &[],
    );
    pr.ok();
    let v = json(&pr);
    push_report(&v, "a --pr dry run");
    has(&v["pull_request"], PULL_REQUEST, "a pull request");
    one_of(
        &v["pull_request"]["state"],
        PR_STATES,
        "a pull request state",
    );

    // Failures: soru's own, and clap's (bad arguments), in the same shape.
    let refused = soru(&["--json", "push", "--mode", "add", dir, &target]);
    refused.exits(3);
    let v = json(&refused);
    failure(&v, "a failure");
    assert_eq!(v["command"], "push");
    assert_eq!(v["error"]["code"], "path-exists");

    let usage = soru(&["--json", "push", "--no-such-flag"]);
    usage.exits(2);
    let v = json(&usage);
    failure(&v, "a usage error");
    assert_eq!(v["command"], "push");
    assert_eq!(v["error"]["code"], "usage");

    let bare = soru(&["--json", "--no-such-flag"]);
    bare.exits(2);
    let v = json(&bare);
    failure(&v, "a usage error without a command");
    assert_eq!(v["command"], Value::Null);
}

// ── error and exit codes ───────────────────────────────────────────────────

const CODES: &[(&str, u8)] = &[
    ("error", 1),
    ("network", 1),
    ("git-missing", 1),
    ("identity", 1),
    ("missing-branch", 1),
    ("missing-path", 1),
    ("path-not-folder", 1),
    ("gave-up", 1),
    ("cancelled", 1),
    ("delete-refused", 1),
    ("empty-folder", 1),
    ("state", 1),
    ("sign-failed", 1),
    ("pr-failed", 1),
    ("lfs", 1),
    ("symlink", 1),
    ("sha256-unsupported", 1),
    ("unsupported-server", 1),
    ("checks-failed", 1),
    ("update-failed", 1),
    ("usage", 2),
    ("invalid-target", 2),
    ("no-target", 2),
    ("not-a-folder", 2),
    ("not-empty", 2),
    ("tracks-elsewhere", 2),
    ("unknown-forge", 2),
    ("insecure-http", 2),
    ("conflict", 3),
    ("unresolved", 3),
    ("unmerged", 3),
    ("path-exists", 3),
    ("path-blocked", 3),
    ("refused", 4),
    ("auth", 4),
    ("protected-branch", 4),
];

#[test]
fn error_codes_keep_their_names_and_exit_codes() {
    let now: Vec<(&str, u8)> = soru::Code::ALL
        .iter()
        .map(|c| (c.as_str(), c.exit() as u8))
        .collect();
    for (name, exit) in CODES {
        let found = now.iter().find(|(n, _)| n == name);
        assert_eq!(
            found.map(|(_, e)| *e),
            Some(*exit),
            "the error code `{name}` (exit {exit}) is gone or moved"
        );
    }
    let exits: Vec<u8> = [
        soru::Exit::Ok,
        soru::Exit::Error,
        soru::Exit::Usage,
        soru::Exit::Conflict,
        soru::Exit::Rejected,
    ]
    .iter()
    .map(|e| *e as u8)
    .collect();
    assert_eq!(exits, [0, 1, 2, 3, 4]);
}

/// `soru self update`'s report, read through the library against a stand-in for crates.io
/// (the binary would ask the real one). The CLI adds `ok` and `command`, as to every object.
const SELF_UPDATE: Fields = &[
    ("status", &["string"]),
    ("current", &["string"]),
    ("latest", &["string"]),
    ("how", &["string"]),
    ("path", &["string"]),
];

#[test]
fn the_self_update_json_stays() {
    let server = files::FileServer::start();
    let current = env!("CARGO_PKG_VERSION");
    server.put(
        "/index",
        format!("{{\"name\":\"soru\",\"vers\":\"{current}\",\"yanked\":false}}\n"),
    );
    let home = TempDir::new("contract-self-update");
    let exe = home.join("soru");
    write(&exe, "#!/bin/sh\n");
    let options = soru::SelfUpdateOptions {
        check: true,
        index: Some(format!("{}/index", server.url)),
        exe: Some(exe),
        ..Default::default()
    };
    let report = soru::self_update(&options, &mut soru::Quiet).unwrap();
    let v = serde_json::to_value(&report).unwrap();
    has(&v, SELF_UPDATE, "self update");
    one_of(
        &v["status"],
        &["newest", "available", "updated"],
        "self update status",
    );
    one_of(
        &v["how"],
        &["cargo-binstall", "cargo-install", "release-archive"],
        "self update how",
    );
}

// ── the MCP tools ──────────────────────────────────────────────────────────

/// A tool, its arguments, and the ones it requires (adding a required one breaks clients).
const TOOLS: &[(&str, &[&str], &[&str])] = &[
    (
        "soru_push",
        &[
            "dir",
            "target",
            "message",
            "author",
            "mode",
            "dry_run",
            "yes",
            "branch",
            "pr",
            "sign",
            "signoff",
            "co_authors",
            "push_options",
            "engine",
        ],
        &["dir"],
    ),
    ("soru_pull", &["target", "dir", "merge", "engine"], &[]),
    ("soru_status", &["dir", "engine"], &["dir"]),
];

#[test]
fn the_mcp_tools_stay() {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_soru"));
    cmd.arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    common::env(&mut cmd, true);
    let mut mcp = cmd.spawn().unwrap();
    {
        let mut stdin = mcp.stdin.take().unwrap();
        for message in [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"contract","version":"1"}}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        ] {
            writeln!(stdin, "{message}").unwrap();
        }
    }
    let out = mcp.wait_with_output().unwrap();
    let list: Value = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["id"] == 2)
        .expect("an answer to tools/list");
    let tools = list["result"]["tools"].as_array().unwrap();
    for (name, args, required) in TOOLS {
        let tool = tools
            .iter()
            .find(|t| t["name"] == *name)
            .unwrap_or_else(|| panic!("the MCP tool `{name}` is gone"));
        let schema = &tool["inputSchema"];
        for arg in *args {
            assert!(
                schema["properties"].get(*arg).is_some(),
                "`{name}` lost its `{arg}` argument"
            );
        }
        for needed in schema["required"].as_array().into_iter().flatten() {
            let needed = needed.as_str().unwrap();
            assert!(
                required.contains(&needed),
                "`{name}` now requires `{needed}`, which breaks clients that leave it out"
            );
        }
    }
}

// ── the GitHub Action ──────────────────────────────────────────────────────

const ACTION_INPUTS: &[&str] = &[
    "folder",
    "target",
    "message",
    "mode",
    "yes",
    "branch",
    "pr",
    "dry-run",
    "engine",
    "token",
    "author",
    "version",
    "skip-install",
];
const ACTION_OUTPUTS: &[&str] = &[
    "ok",
    "status",
    "commit",
    "pull-request-url",
    "error-code",
    "result",
];

/// The keys directly under a top-level section of `action.yml` (two spaces in, quotes off).
fn section(yaml: &str, name: &str) -> BTreeSet<String> {
    yaml.lines()
        .skip_while(|line| *line != format!("{name}:"))
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with(' ') || line.starts_with('#'))
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .filter_map(|line| line.trim().strip_suffix(':'))
        .map(|key| key.trim_matches(['\'', '"']).to_string())
        .collect()
}

#[test]
fn the_action_keeps_its_inputs_and_outputs() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("action.yml");
    let Ok(yaml) = fs::read_to_string(&path) else {
        // The crate on crates.io ships without the Action.
        eprintln!("skipped: {} isn't here", path.display());
        return;
    };
    let inputs = section(&yaml, "inputs");
    for input in ACTION_INPUTS {
        assert!(
            inputs.contains(*input),
            "the Action's `{input}` input is gone: {inputs:?}"
        );
    }
    let outputs = section(&yaml, "outputs");
    for output in ACTION_OUTPUTS {
        assert!(
            outputs.contains(*output),
            "the Action's `{output}` output is gone"
        );
    }
}

// ── .soru/ from every 0.x release ──────────────────────────────────────────

/// A folder in sync with `site/` upstream, its `.soru/` written as the release that made it
/// would have. `branches` is what 0.3.0 added (review branches); 0.2.0 had no such table.
fn tracked(remote: &BareRemote, tag: &str, branches: bool) -> TempDir {
    let mirror = Mirror::new(&remote.url, true);
    let tip = mirror.tip("main");
    let oid = mirror.oid("main", "site/a.txt");
    let local = TempDir::new(tag);
    write(&local.join("a.txt"), mirror.show("main", "site/a.txt"));
    write(
        &local.join(".soru/config.toml"),
        format!(
            "remote = \"{}\"\nbranch = \"main\"\npath = \"site\"\n",
            remote.url
        ),
    );
    let mut state = format!(
        "# soru's record of this folder. Machine-written: edit config.toml, not this.\n\
         version = 1\nbase = \"{tip}\"\n\n[files.\"a.txt\"]\nmode = \"100644\"\noid = \"{oid}\"\n"
    );
    if branches {
        state.push_str(&format!(
            "\n[branches.\"soru/site\"]\nbase = \"{tip}\"\n\n\
             [branches.\"soru/site\".files.\"a.txt\"]\nmode = \"100644\"\noid = \"{oid}\"\n"
        ));
    }
    write(&local.join(".soru/state.toml"), state);
    write(&local.join(".soru/.gitignore"), "*\n");
    local
}

#[test]
fn every_0x_state_file_still_reads() {
    let remote = BareRemote::new();
    seed(&remote.url, "main", &[("site/a.txt", b"a\n")], true);

    for (release, branches) in [("0.2.0", false), ("0.3.0 to 0.8.0", true)] {
        let local = tracked(&remote, "contract-state", branches);
        let status = soru_in(local.path(), &["--json", "status"]);
        status.ok();
        let v = json(&status);
        assert_eq!(v["to_push"], serde_json::json!([]), "{release}: {v}");
        assert_eq!(v["to_pull"], serde_json::json!([]), "{release}: {v}");

        // A change goes up as a tracked change, and the record soru writes reads again.
        write(&local.join("a.txt"), format!("changed by {release}\n"));
        soru_in(local.path(), &["push"]).ok();
        soru_in(local.path(), &["status"]).ok();
        let saved = fs::read_to_string(local.join(".soru/state.toml")).unwrap();
        assert!(saved.contains("version = 1"), "{release}: {saved}");
        if branches {
            assert!(
                saved.contains("[branches."),
                "{release}: the review record was kept"
            );
        }
    }

    // A record from a newer soru is refused, with a code and the way out.
    let local = tracked(&remote, "contract-future", false);
    let path = local.join(".soru/state.toml");
    let newer = fs::read_to_string(&path)
        .unwrap()
        .replace("version = 1", "version = 2");
    fs::write(&path, newer).unwrap();
    let run = soru_in(local.path(), &["--json", "status"]);
    run.exits(1);
    let v = json(&run);
    assert_eq!(v["error"]["code"], "state");
    assert!(
        v["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("update soru"),
        "{v}"
    );
}
