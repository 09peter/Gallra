//! Moves the picks and their XMP sidecars into a subfolder, and back again.

use anyhow::{Context, bail};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// What a move did, so that it can be undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// Old and new path of every file moved, sidecars included.
    pub files: Vec<(PathBuf, PathBuf)>,
    /// The subfolder, when this move created it.
    pub created: Option<PathBuf>,
}

/// Moves `nefs`, which all lie directly in `folder`, and their existing sidecars into
/// `folder/subfolder`. Creates the subfolder when it is missing.
///
/// - `subfolder` is one plain folder name. An empty name, `.`, `..`, a trailing dot or space,
///   control characters and any of `\ / : * ? " < > |` are errors.
/// - Nothing is ever overwritten. If any target exists, it is an error and no file moves.
/// - If a file cannot be moved, the ones already moved go back, and the error is returned.
///   If one cannot go back, the error names where it is now.
/// - After any error, a subfolder this call created is gone again, unless it is not empty.
pub fn move_picks(folder: &Path, nefs: &[PathBuf], subfolder: &str) -> anyhow::Result<Moved> {
    check_name(subfolder)?;
    if nefs.is_empty() {
        bail!("no photos to move");
    }
    let dest = folder.join(subfolder);
    let mut listed = HashSet::new();
    let mut pairs = Vec::new();
    for nef in nefs {
        if nef.parent() != Some(folder) || nef.file_name().is_none() {
            bail!("{} is not directly in {}", nef.display(), folder.display());
        }
        if !listed.insert(nef) {
            bail!("{} is listed twice", nef.display());
        }
        ensure_file(nef)?;
        pairs.push((nef.clone(), dest.join(nef.file_name().unwrap_or_default())));
        let sidecar = nef.with_extension("xmp");
        if exists(&sidecar)? {
            ensure_file(&sidecar)?;
            pairs.push((
                sidecar.clone(),
                dest.join(sidecar.file_name().unwrap_or_default()),
            ));
        }
    }
    check(&pairs)?;

    let created = match fs::symlink_metadata(&dest) {
        Ok(m) if m.is_dir() => None,
        Ok(_) => bail!("{} exists and is not a folder", dest.display()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            fs::create_dir(&dest).with_context(|| format!("creating {}", dest.display()))?;
            Some(dest.clone())
        }
        Err(e) => return Err(e).with_context(|| format!("reading {}", dest.display())),
    };
    if let Err(e) = apply(&pairs) {
        if let Some(dir) = &created {
            // A failed removal must not hide the real error; the folder stays where it is.
            let _ = fs::remove_dir(dir);
        }
        return Err(e);
    }
    Ok(Moved {
        files: pairs,
        created,
    })
}

/// Puts everything back under the same rules, and removes a subfolder that `moved` created if
/// it is now empty.
pub fn undo_move(moved: &Moved) -> anyhow::Result<()> {
    let pairs: Vec<_> = moved
        .files
        .iter()
        .map(|(old, new)| (new.clone(), old.clone()))
        .collect();
    check(&pairs)?;
    apply(&pairs)?;
    if let Some(dir) = &moved.created {
        // Every file is back already; a folder that cannot be removed is left in place.
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

/// Refuses before any move: every source must exist, every target must be free, and no two
/// targets may differ only by case, because a case-insensitive disk would merge them.
fn check(pairs: &[(PathBuf, PathBuf)]) -> anyhow::Result<()> {
    let mut targets = HashSet::new();
    for (src, dst) in pairs {
        if !exists(src)? {
            bail!("{} is missing", src.display());
        }
        if exists(dst)? {
            bail!("{} already exists", dst.display());
        }
        if !targets.insert(dst.to_string_lossy().to_lowercase()) {
            bail!("two files would both be called {}", dst.display());
        }
    }
    Ok(())
}

/// Renames each pair in order, checking the target again right before each rename. On a
/// failure, the earlier ones go back, and the error names any that could not.
fn apply(pairs: &[(PathBuf, PathBuf)]) -> anyhow::Result<()> {
    for (i, (src, dst)) in pairs.iter().enumerate() {
        let Err(e) = step(src, dst) else { continue };
        let mut stuck = Vec::new();
        for (s, d) in pairs[..i].iter().rev() {
            if step(d, s).is_err() {
                stuck.push(d.display().to_string());
            }
        }
        if stuck.is_empty() {
            return Err(e);
        }
        bail!(
            "{e:#}; these could not be moved back and are now at: {}",
            stuck.join(", ")
        );
    }
    Ok(())
}

fn step(src: &Path, dst: &Path) -> anyhow::Result<()> {
    if exists(dst)? {
        bail!("{} already exists", dst.display());
    }
    fs::rename(src, dst).with_context(|| format!("moving {} to {}", src.display(), dst.display()))
}

/// Whether anything is at `path`, a dangling symbolic link included.
fn exists(path: &Path) -> anyhow::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn ensure_file(path: &Path) -> anyhow::Result<()> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("reading {}", path.display()))?;
    if meta.is_dir() {
        bail!("{} is a folder, not a file", path.display());
    }
    Ok(())
}

/// One plain folder name that Windows and other systems all accept.
pub fn check_name(name: &str) -> anyhow::Result<()> {
    let forbidden = name
        .chars()
        .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c));
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let b = stem.as_bytes();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (b.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && (b'1'..=b'9').contains(&b[3]));
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with('.')
        || name.ends_with(' ')
        || forbidden
        || device
    {
        bail!("{name:?} is not a usable folder name");
    }
    Ok(())
}
