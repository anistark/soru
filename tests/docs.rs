//! The docs site's web terminal against the binary: `docs/src/_data/cli.json` lists every
//! command, argument and option with the line `--help` prints for it. This keeps it true.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

#[path = "common/bin.rs"]
mod bin;

use bin::{arguments, flags, flat, soru};

fn text(value: &Value) -> &str {
    value.as_str().expect("a string")
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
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
            // `self update` is two words on the command line.
            let mut words: Vec<&str> = name.split(' ').collect();
            words.push("--help");
            soru(&words)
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
        .map(|c| text(&c["name"]).split(' ').next().unwrap())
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
