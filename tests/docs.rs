//! The docs site's web terminal against the binary: `docs/src/_data/cli.json` lists every
//! command, argument and option with the line `--help` prints for it. This keeps it true.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

#[path = "common/bin.rs"]
mod bin;

use bin::soru;

fn text(value: &Value) -> &str {
    value.as_str().expect("a string")
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Whitespace collapsed, so clap's line wrapping doesn't matter.
fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The long flags `--help` lists (`--dry-run` from `      --dry-run` or `  -y, --yes`).
fn flags(help: &str) -> BTreeSet<String> {
    help.lines()
        .filter(|line| line.len() - line.trim_start().len() <= 6)
        .filter_map(|line| {
            let line = line.trim_start();
            let long = match line.split_once(", ") {
                Some((short, rest)) if short.len() == 2 && short.starts_with('-') => rest,
                _ => line,
            };
            long.starts_with("--")
                .then(|| long.split(' ').next().unwrap_or_default().to_string())
        })
        .collect()
}

/// The arguments `--help` lists (`DIR` from `  [DIR]`, `SHELL` from `  <SHELL>`).
fn arguments(help: &str) -> Vec<String> {
    help.lines()
        .filter_map(|line| {
            let optional = line.strip_prefix("  [").and_then(|l| l.strip_suffix(']'));
            let required = line.strip_prefix("  <").and_then(|l| l.strip_suffix('>'));
            optional.or(required)
        })
        .map(str::to_string)
        .collect()
}

#[test]
fn the_web_terminal_matches_help() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/src/_data/cli.json");
    let Ok(json) = fs::read_to_string(&path) else {
        // The crate on crates.io ships without docs/.
        eprintln!("skipped: {} isn't here", path.display());
        return;
    };
    let cli: Value = serde_json::from_str(&json).expect("cli.json parses");
    let global = list(&cli["global"]);
    let commands = list(&cli["commands"]);
    assert!(!commands.is_empty());

    for command in commands {
        let name = text(&command["name"]);
        let root = command["root"] == true;
        let run = if root {
            soru(&["--help"])
        } else {
            soru(&[name, "--help"])
        };
        run.ok();
        let help = &run.stdout;
        let flat_help = flat(help);

        let args = list(&command["args"]);
        let params: Vec<&Value> = args
            .iter()
            .chain(list(&command["options"]))
            .chain(global)
            .chain([&cli["help"]])
            .collect();

        let expected: BTreeSet<String> = params
            .iter()
            .filter_map(|p| p["long"].as_str().map(str::to_string))
            .collect();
        assert_eq!(flags(help), expected, "the options of `soru {name}`");

        let expected: Vec<&str> = args.iter().map(|a| text(&a["name"])).collect();
        assert_eq!(arguments(help), expected, "the arguments of `soru {name}`");

        let mut lines = vec![(name.to_string(), text(&command["about"]))];
        for p in &params {
            let id = p["long"].as_str().unwrap_or_else(|| text(&p["name"]));
            lines.push((id.to_string(), text(&p["about"])));
            // Values clap describes are checked word for word. The ones it only lists
            // (`[possible values: bash, zsh]`) are checked as that list.
            let choices = list(&p["choices"]);
            if choices.iter().all(|c| text(&c["about"]).is_empty()) && !choices.is_empty() {
                let values: Vec<&str> = choices.iter().map(|c| text(&c["value"])).collect();
                let listed = format!("[possible values: {}]", values.join(", "));
                assert!(
                    flat_help.contains(&listed),
                    "`soru {name} --help` doesn't list these values of {id}: {listed}"
                );
                continue;
            }
            for choice in choices {
                lines.push((
                    format!("{id} {}", text(&choice["value"])),
                    text(&choice["about"]),
                ));
            }
        }
        for (what, about) in lines {
            assert!(
                flat_help.contains(&flat(about)),
                "`soru {name} --help` doesn't say this about {what}: {about}"
            );
        }
    }

    // And the other way round: every command the binary has is on the page.
    let listed: Vec<&str> = commands
        .iter()
        .filter(|c| c["root"] != true)
        .map(|c| text(&c["name"]))
        .collect();
    let help = soru(&["--help"]).stdout;
    let real: Vec<&str> = help
        .lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| *name != "help")
        .collect();
    assert_eq!(listed, real, "the commands");
}
