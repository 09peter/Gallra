//! Copies the picks and their XMP sidecars to a new folder and opens them in DaVinci Resolve.
//! The originals are only read.

use crate::decode;
use crate::ratings::sidecar_path;
use crate::resolve::{Resolve, State};
use anyhow::{Context, bail};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

/// `photos 2026-12-28`, or `photos 2026-12-20 to 2026-12-28`, after the days the photos were
/// taken. Only `photos` when no photo says.
pub fn name(nefs: &[PathBuf]) -> String {
    let days = nefs.iter().filter_map(|nef| decode::day_taken(nef));
    let (first, last) = days.fold((None, None), |(first, last), day| {
        (
            Some(first.map_or(day.clone(), |f: String| f.min(day.clone()))),
            Some(last.map_or(day.clone(), |l: String| l.max(day))),
        )
    });
    match (first, last) {
        (Some(first), Some(last)) if first == last => format!("photos {first}"),
        (Some(first), Some(last)) => format!("photos {first} to {last}"),
        _ => "photos".to_owned(),
    }
}

/// Copies `nefs` and their sidecars into a new folder called `name` in `parent`, or `name (2)`
/// and so on when that exists. Returns the copies of the NEFs. Calls `progress` with the number
/// of the photo it is at.
///
/// - Each copy is compared with its original.
/// - If anything fails, the copies made so far go again, and the originals are as they were.
pub fn copy(
    nefs: &[PathBuf],
    parent: &Path,
    name: &str,
    progress: impl Fn(usize),
) -> anyhow::Result<Vec<PathBuf>> {
    let dir = new_folder(parent, name)?;
    let mut made = Vec::new();
    let result = copy_all(nefs, &dir, &mut made, progress);
    if result.is_err() {
        // Only files this call made, in the folder this call made.
        for file in &made {
            let _ = fs::remove_file(file);
        }
        let _ = fs::remove_dir(&dir);
    }
    result
}

fn copy_all(
    nefs: &[PathBuf],
    dir: &Path,
    made: &mut Vec<PathBuf>,
    progress: impl Fn(usize),
) -> anyhow::Result<Vec<PathBuf>> {
    let mut copies = Vec::with_capacity(nefs.len());
    for (i, nef) in nefs.iter().enumerate() {
        progress(i + 1);
        let to = target(dir, nef)?;
        made.push(to.clone());
        fs::copy(nef, &to).with_context(|| format!("copying {}", nef.display()))?;
        if !same(nef, &to).with_context(|| format!("checking {}", to.display()))? {
            bail!("the copy of {} differs from the original", nef.display());
        }
        copies.push(to);
        // Read once, since a rating may replace the sidecar meanwhile.
        let sidecar = sidecar_path(nef);
        match fs::read(&sidecar) {
            Ok(xmp) => {
                let to = target(dir, &sidecar)?;
                made.push(to.clone());
                fs::write(&to, xmp).with_context(|| format!("writing {}", to.display()))?;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("reading {}", sidecar.display())),
        }
    }
    Ok(copies)
}

/// The place of `file` in `dir`, which must be free: two names may differ only by case.
fn target(dir: &Path, file: &Path) -> anyhow::Result<PathBuf> {
    let to = dir.join(file.file_name().context("a photo without a name")?);
    if to.exists() {
        bail!("{} already exists", to.display());
    }
    Ok(to)
}

fn new_folder(parent: &Path, name: &str) -> anyhow::Result<PathBuf> {
    for n in 1.. {
        let dir = match n {
            1 => parent.join(name),
            _ => parent.join(format!("{name} ({n})")),
        };
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| format!("creating {}", dir.display())),
        }
    }
    unreachable!()
}

fn same(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

/// The whole export, after `resolve` was found to be in `state`. Returns the line to show, and
/// calls `progress` with a line for each step. An error says where the copies are, if anywhere.
pub fn run(
    resolve: &Resolve,
    state: State,
    nefs: &[PathBuf],
    parent: &Path,
    progress: impl Fn(String),
) -> anyhow::Result<String> {
    // Resolve takes a while to start, so it does that while the photos are copied.
    if state == State::Closed {
        resolve.start()?;
    }
    let name = name(nefs);
    let total = nefs.len();
    let copies = copy(nefs, parent, &name, |n| {
        progress(format!("Copying {n} of {total}…"));
    })?;
    let count = if total == 1 {
        "1 photo".to_owned()
    } else {
        format!("{total} photos")
    };
    let dir = copies.first().and_then(|c| c.parent()).unwrap_or(parent);
    let folder = dir.file_name().unwrap_or_default().to_string_lossy();
    let exported = (|| {
        if state == State::Closed {
            progress("Waiting for Resolve to start…".to_owned());
            resolve.wait()?;
        }
        progress("Making the project in Resolve…".to_owned());
        resolve.export(&name, &copies)
    })()
    .with_context(|| format!("The {count} are copied to {folder}, but not in Resolve"))?;
    let mut text = format!("{count} exported to {} in Resolve.", exported.project);
    for note in exported.notes {
        text.push(' ');
        text += &note;
    }
    Ok(text)
}
