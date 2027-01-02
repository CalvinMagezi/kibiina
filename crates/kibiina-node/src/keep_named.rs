//! Folders with names (ADR-0074). One circle keeps one tree of paths. A name is
//! the first part of it: `keep` under `photos` saves `a.jpg` as `photos/a.jpg`,
//! and `fetch` under `photos` writes it back as `a.jpg`. Nothing new is written
//! to the log, so a build without names sees ordinary folders.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kibiina_core::error::Error;

use crate::keep::{FetchReport, KeepReport, Needed, Roads, check_path};
use crate::profile::Profile;

/// What every path under `name` starts with.
fn prefix(name: &str) -> Result<String, Error> {
    check_path(name).map_err(|why| {
        Error::Storage(format!("{name} cannot be the name of a kept folder: {why}"))
    })?;
    Ok(format!("{name}/"))
}

/// Call each file found in a folder by its path under `under`. One that is then
/// too long to keep is left out, and said.
pub(crate) fn put_under(
    under: &str,
    files: &mut Vec<(String, PathBuf)>,
    skipped: &mut Vec<(String, String)>,
) {
    if under.is_empty() {
        return;
    }
    files.retain_mut(|(path, _)| {
        let whole = format!("{under}{path}");
        match check_path(&whole) {
            Ok(()) => {
                *path = whole;
                true
            }
            Err(why) => {
                skipped.push((path.clone(), why.into()));
                false
            }
        }
    });
}

impl Profile {
    /// [`Profile::keep_folder`] under a name. With `prune`, only files under
    /// that name can be recorded as removed.
    pub fn keep_folder_named(
        &mut self,
        root: &Path,
        name: &str,
        prune: bool,
    ) -> Result<KeepReport, Error> {
        self.keep_folder_in(root, &prefix(name)?, prune)
    }

    /// [`Profile::keep_fetch_asking`] for one name: only its files are read and
    /// written, straight into `root`.
    pub fn keep_fetch_named(
        &self,
        root: &Path,
        name: &str,
        roads: &Roads<'_>,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<Option<FetchReport>, Error> {
        let under = prefix(name)?;
        let view = self.keep_view()?;
        if !view.latest.keys().any(|p| p.starts_with(&under)) {
            let names: BTreeSet<&str> = view
                .latest
                .iter()
                .filter(|(_, k)| k.is_there())
                .filter_map(|(p, _)| p.split_once('/').map(|(first, _)| first))
                .collect();
            let have = if names.is_empty() {
                "no folder has a name yet".to_string()
            } else {
                let names: Vec<&str> = names.into_iter().collect();
                format!("there are: {}", names.join(", "))
            };
            return Err(Error::Storage(format!(
                "nothing is kept under {name}: {have}. If another device kept it, run `kibiina sync` first"
            )));
        }
        self.keep_fetch_in(root, &under, roads, ask)
    }
}
