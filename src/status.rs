//! `soru status`: what a push would send, what a pull would bring, and what conflicts, from
//! tree listings only (no file contents are downloaded).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::engine::{Change, Engine, Files, Kind, Oid};
use crate::exit::Result;
use crate::push::{Ui, unresolved};
use crate::state::State;
use crate::sync;
use crate::target::Target;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub remote: String,
    pub branch: String,
    pub path: String,
    pub dir: PathBuf,
    pub tip: Oid,
    /// The commit the folder last synced with; `None` for an untracked folder.
    pub base: Option<Oid>,
    pub to_push: Vec<Change>,
    pub to_pull: Vec<Change>,
    /// Changed on both sides, with how.
    pub conflicts: Vec<(String, &'static str)>,
    /// Left in conflict by `soru pull --merge` and not resolved yet.
    pub unresolved: Vec<String>,
}

pub fn run<E: Engine>(
    engine: &mut E,
    dir: &Path,
    target: &Target,
    state: Option<&State>,
    ui: &mut dyn Ui,
) -> Result<Report> {
    let branch = match &target.branch {
        Some(branch) => branch.clone(),
        None => engine.default_branch()?,
    };
    let tip = engine.fetch_tip(&branch)?.tip;
    let upstream_tree = engine
        .entry(&tip, &target.path)?
        .filter(|e| e.kind == Kind::Tree)
        .map(|e| e.oid);
    let tree = engine.write_dir(dir, None)?;
    for skipped in &tree.skipped {
        ui.warn(&format!(
            "left out {skipped}: it's a separate git repository"
        ));
    }
    let mut report = Report {
        remote: target.remote.clone(),
        branch,
        path: target.path.clone(),
        dir: dir.to_path_buf(),
        tip,
        base: None,
        to_push: Vec::new(),
        to_pull: Vec::new(),
        conflicts: Vec::new(),
        unresolved: Vec::new(),
    };
    let Some(state) = state else {
        // Untracked: what a v0.1 push in replace mode would change.
        report.to_push = engine.changes(upstream_tree.as_ref(), &tree.oid, None)?;
        return Ok(report);
    };

    let local = engine.tree_files(&tree.oid)?;
    let upstream = match &upstream_tree {
        Some(t) => engine.tree_files(t)?,
        None => Files::new(),
    };
    let base = state.files();
    let all: Vec<String> = local
        .keys()
        .chain(base.keys())
        .chain(upstream.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let ignored: BTreeSet<String> = engine.ignored(dir, &all)?.into_iter().collect();
    let decision = sync::decide(&local, &base, &upstream, false, &|p| ignored.contains(p));
    report.base = Some(Oid::new(&state.base));
    report.to_push = decision.send_changes(&upstream);
    report.to_pull = decision.take_changes(&local);
    report.conflicts = decision
        .conflicts
        .iter()
        .map(|c| (c.path.clone(), c.describe()))
        .collect();
    report.unresolved = unresolved(dir, state);
    Ok(report)
}
