//! Every error says what to do next. This reads the source: each `Failure` built in `src/`
//! must get a hint in the same expression (or come from `Failure::io`, `scratch` or `bug`,
//! which bring their own). The few that get theirs a line later are listed here.

use std::fs;
use std::path::{Path, PathBuf};

/// Built without a hint on purpose: the hint is added right after, depending on the case.
const HINT_FOLLOWS: &[&str] = &[
    // doctor: a copy of a failure, given the doctor's own hint
    "Failure::coded(failure.code, failure.message.clone())",
    // lfs: the hint depends on the HTTP status
    "the LFS store said {status} for {url}",
    // lib: the hint is the forge's, plus a compare link
    "but couldn't open the {noun}",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The index just past the `)` that closes the `(` before `from`.
fn close(text: &str, from: usize) -> usize {
    let mut depth = 1;
    for (i, c) in text[from..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return from + i + 1;
        }
    }
    text.len()
}

#[test]
fn every_failure_says_what_to_do_next() {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 10, "found the source");
    let mut missing = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        // Unit tests build failures to test with: only the code before them counts.
        let code = text
            .find("#[cfg(test)]\nmod ")
            .map_or(text.as_str(), |at| &text[..at]);
        for start in [
            "Failure::new(",
            "Failure::error(",
            "Failure::usage(",
            "Failure::coded(",
        ] {
            for (at, _) in code.match_indices(start) {
                let mut end = close(code, at + start.len());
                let built = &code[at..end];
                // The methods chained onto it: `.with_details(…)`, `.with_hint(…)`, …
                let mut hinted = false;
                loop {
                    let rest = code[end..].trim_start();
                    let Some(call) = rest.strip_prefix(".with_") else {
                        break;
                    };
                    hinted |= call.starts_with("hint(");
                    let open = code.len() - rest.len() + rest.find('(').unwrap() + 1;
                    end = close(code, open);
                }
                if !hinted && !HINT_FOLLOWS.iter().any(|known| built.contains(known)) {
                    let line = code[..at].matches('\n').count() + 1;
                    let flat: String = built.split_whitespace().collect::<Vec<_>>().join(" ");
                    missing.push(format!("{}:{line}: {flat}", file.display()));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "these failures have no hint (add `.with_hint(…)` saying what to do next):\n{}",
        missing.join("\n")
    );
}
