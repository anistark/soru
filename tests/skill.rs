//! `skills/soru/SKILL.md`, the instructions agents load, against the binary: a valid header,
//! and no command, flag or error code that soru doesn't have.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[path = "common/bin.rs"]
mod bin;

use bin::{flags, shorts, soru};

/// Every `--flag` and `-f` in a command line.
fn options(line: &str) -> Vec<&str> {
    line.split_whitespace()
        .filter(|w| w.len() > 1 && w.starts_with('-'))
        .collect()
}

/// The code in the skill: lines of `sh` blocks, and `inline code`.
fn code(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (i, part) in text.split("```").enumerate() {
        if i % 2 == 1 {
            found.extend(part.lines().skip(1).map(String::from));
        } else {
            found.extend(part.split('`').skip(1).step_by(2).map(String::from));
        }
    }
    found
}

#[test]
fn the_skill_matches_the_binary() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/soru/SKILL.md");
    let Ok(text) = fs::read_to_string(&path) else {
        // The crate on crates.io ships without skills/.
        eprintln!("skipped: {} isn't here", path.display());
        return;
    };
    let (header, body) = text
        .strip_prefix("---\n")
        .and_then(|t| t.split_once("\n---\n"))
        .expect("a YAML header");
    let field = |name: &str| {
        header
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(": "))
            .unwrap_or_else(|| panic!("{name} is missing"))
    };
    // The limits of the Agent Skills format, and what plain YAML takes without quotes.
    assert_eq!(field("name"), "soru", "the name is the folder's");
    for (name, most) in [("description", 1024), ("compatibility", 500)] {
        let value = field(name);
        assert!(value.len() <= most, "{name} is longer than {most}");
        assert!(!value.contains(": ") && !value.contains(" #"), "{name}");
    }

    let mut known = BTreeSet::new();
    for command in ["push", "pull", "status", "doctor"] {
        let run = soru(&[command, "--help"]);
        run.ok();
        known.extend(flags(&run.stdout));
        known.extend(shorts(&run.stdout).into_keys());
        known.extend(shorts(&run.stdout).into_values());
    }
    known.insert("--version".into());
    let mut commands = 0;
    for line in code(body) {
        let ours = line.starts_with("soru ");
        if !ours && !line.starts_with('-') {
            continue;
        }
        // Quoted text (a commit message) isn't options, nor is a comment.
        let bare: String = line.split('"').step_by(2).collect();
        let bare = bare.split(" #").next().unwrap();
        for option in options(bare) {
            assert!(known.contains(option), "`{line}`: soru has no {option}");
        }
        if ours {
            commands += 1;
            let name = bare.split_whitespace().nth(1).unwrap();
            assert!(
                ["push", "pull", "doctor", "--version"].contains(&name),
                "`{line}`"
            );
        }
    }
    assert!(commands > 5, "found only {commands} soru commands");

    let codes: Vec<&str> = soru::Code::ALL.iter().map(|c| c.as_str()).collect();
    let mut rows = 0;
    for row in body
        .lines()
        .skip_while(|l| !l.starts_with("| `error.code`"))
        .skip(2)
        .take_while(|l| l.starts_with('|'))
    {
        let cell = row.split('|').nth(1).unwrap();
        for code in cell.split('`').skip(1).step_by(2) {
            assert!(codes.contains(&code), "soru has no error code `{code}`");
        }
        rows += 1;
    }
    assert!(rows > 5, "found only {rows} error codes");
}
