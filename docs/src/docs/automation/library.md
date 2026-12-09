---
title: "Library"
description: "Use soru from Rust: push, pull, status and doctor with options and typed reports."
section: automation
order: 4
---

## The soru crate

The `soru` command is a thin layer over a library. Add it to a Rust project, pinned to an exact version:

```console
$ cargo add soru@={{ site.version }}
```

The library isn't part of the [stability promise](/docs/reference/stability/). The command, its `--json` output and its codes are frozen from 0.9 on, but the library can change in any minor release, which is why the version above is pinned.

```rust
use soru::{PushOptions, Quiet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = PushOptions::new("./site");
    options.target = Some("anistark/docs@main:soru".parse()?);
    options.message = Some("docs: publish".into());
    match soru::push(&options, &mut Quiet) {
        Ok(pushed) => println!("{:?}", pushed.report.status),
        Err(failure) => eprintln!("{} ({})", failure.message, failure.code),
    }
    Ok(())
}
```

## The API

- **`soru::push(&PushOptions, &mut dyn Ui) -> Result<Pushed>`.** `Pushed` holds the report and, with `pr`, the pull request. `Pushed::problem()` is a pull request that failed after the push worked.
- **`soru::pull(&PullOptions, &mut dyn Ui) -> Result<pull::Report>`.** `Report::problem()` is files left in conflict.
- **`soru::status(&StatusOptions, &mut dyn Ui) -> Result<status::Report>`.**
- **`soru::doctor(&DoctorOptions, &mut dyn Ui) -> Result<doctor::Report>`.** The [checks](/docs/guides/doctor/) as a list. `Report::problem()` is a failure when a check failed.
- **`Failure`** has a `code` (`soru::Code`, the [stable codes](/docs/reference/errors/)), an `exit`, a `message`, `details` and a `hint`. `failure.to_json()` gives the `--json` error object.
- **Reports implement `serde::Serialize`**: their JSON is exactly `--json`'s.

## The Ui

`Ui` is where progress goes and how questions are answered. `soru::Quiet` says nothing and never answers, so a replace that would delete more than 10 files needs `yes: true`. Implement `Ui` to show progress or ask the user:

```rust
struct Log;

impl soru::Ui for Log {
    fn info(&mut self, message: &str) { eprintln!("soru: {message}") }
    fn warn(&mut self, message: &str) { eprintln!("soru: warning: {message}") }
    fn confirm(&mut self, _question: &str) -> Option<bool> { None }
}
```

A `Ui` is also asked whether anyone can answer git's own questions, a login above all, which git puts on the terminal. `interactive()` says no by default, and then the git engine never asks: a login that isn't saved fails with `auth`. Return `true` only for a person at a terminal:

```rust
fn interactive(&self) -> bool { true }
```

## Engines

`options.engine = Some(soru::EngineKind::Native)` picks the engine, otherwise `SORU_ENGINE` decides, else git. Both read git's environment and config from the process, like the command does.
