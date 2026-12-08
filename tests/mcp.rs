//! `soru mcp` driven over stdio like an agent's MCP client would: both protocol eras, real
//! pushes, pulls and status, and failures with codes. Runs on whichever engine `SORU_ENGINE`
//! names.

mod common;

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

use common::{BareRemote, Mirror, TempDir, seed, write};
use serde_json::{Value, json};

/// Send `messages` (one per line), close stdin, and return the answers by id.
fn session(messages: &[Value]) -> BTreeMap<i64, Value> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_soru"));
    cmd.arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    common::env(&mut cmd, true);
    let mut child = cmd.spawn().unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for m in messages {
            writeln!(stdin, "{m}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
            (v["id"].as_i64().unwrap(), v)
        })
        .collect()
}

fn call(id: i64, tool: &str, args: Value, modern: bool) -> Value {
    let mut params = json!({ "name": tool, "arguments": args });
    if modern {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        });
    }
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params })
}

fn structured(answer: &Value) -> &Value {
    &answer["result"]["structuredContent"]
}

#[test]
fn an_agent_pushes_pulls_and_checks_a_folder() {
    for modern in [true, false] {
        let remote = BareRemote::new();
        seed(&remote.url, "main", &[("README.md", b"hi\n")], true);
        let local = TempDir::new("mcp");
        write(&local.join("report.md"), "# Report\n");
        let into = TempDir::new("mcp-pull");
        let target = format!("{}@main:reports", remote.url);
        let dir = local.path().to_str().unwrap();
        let pulled = into.join("reports");

        let mut messages = Vec::new();
        if !modern {
            messages.push(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": { "protocolVersion": "2025-11-25", "capabilities": {},
                            "clientInfo": { "name": "test", "version": "1" } } }));
            messages.push(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        }
        messages.push(call(
            1,
            "soru_push",
            json!({ "dir": dir, "target": target, "dry_run": true }),
            modern,
        ));
        messages.push(call(
            2,
            "soru_push",
            json!({ "dir": dir, "target": target, "message": "agent: report" }),
            modern,
        ));
        messages.push(call(3, "soru_status", json!({ "dir": dir }), modern));
        messages.push(call(
            4,
            "soru_pull",
            json!({ "target": target, "dir": pulled.to_str().unwrap() }),
            modern,
        ));
        messages.push(call(
            5,
            "soru_push",
            json!({ "dir": dir, "target": target, "mode": "add" }),
            modern,
        ));
        messages.push(call(
            6,
            "soru_push",
            json!({ "dir": dir, "dry_runn": true }),
            modern,
        ));
        let answers = session(&messages);

        let dry = structured(&answers[&1]);
        assert_eq!(dry["ok"], true, "{dry}");
        assert_eq!(dry["status"], "dry-run");
        let pushed = structured(&answers[&2]);
        assert_eq!(pushed["status"], "pushed", "{pushed}");
        assert_eq!(answers[&2]["result"]["isError"], false);
        assert_eq!(answers[&2]["result"]["resultType"], "complete");
        let text = answers[&2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(text.contains("pushed"), "{text}");
        let mirror = Mirror::new(&remote.url, true);
        assert_eq!(mirror.message("main"), "agent: report");
        assert_eq!(pushed["commit"], mirror.tip("main"));

        assert_eq!(structured(&answers[&3])["to_push"], json!([]));
        assert_eq!(structured(&answers[&4])["fresh"], true);
        assert_eq!(
            std::fs::read_to_string(pulled.join("report.md")).unwrap(),
            "# Report\n"
        );

        let refused = &answers[&5]["result"];
        assert_eq!(refused["isError"], true);
        assert_eq!(refused["structuredContent"]["error"]["code"], "path-exists");
        assert_eq!(refused["structuredContent"]["error"]["exit"], 3);
        let typo = &answers[&6]["result"];
        assert_eq!(typo["isError"], true);
        assert!(
            typo["structuredContent"]["error"]["message"]
                .as_str()
                .unwrap()
                .contains("dry_runn")
        );
    }
}
