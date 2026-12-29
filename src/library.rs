//! Finds folders and NEF files. Nothing here writes to disk.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs::{self, DirEntry};
use std::path::{Path, PathBuf};

/// Where the folder tree starts: every drive on Windows; the home folder and everything in
/// `/Volumes` on a Mac; the home folder and `/` elsewhere.
pub fn roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        return ('A'..='Z')
            .map(|letter| PathBuf::from(format!("{letter}:\\")))
            .filter(|drive| drive.is_dir())
            .collect();
    }
    let mut roots: Vec<PathBuf> = std::env::home_dir().into_iter().collect();
    if cfg!(target_os = "macos") {
        let mut volumes: Vec<PathBuf> = fs::read_dir("/Volumes")
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        sort_natural(&mut volumes);
        roots.extend(volumes);
    } else {
        roots.push(PathBuf::from("/"));
    }
    roots
}

/// The folders directly inside `folder`, in [natural order](list_nefs). Leaves out hidden
/// folders, meaning a leading dot, or the hidden or system attribute on Windows.
/// An entry that cannot be read is left out. An unreadable `folder` is an error.
pub fn list_folders(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut folders: Vec<PathBuf> = fs::read_dir(folder)?
        .filter_map(Result::ok)
        .filter(|entry| !is_hidden(entry))
        .filter(|entry| kind(entry).is_some_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    sort_natural(&mut folders);
    Ok(folders)
}

/// The NEF files directly inside `folder`, whatever the case of the extension. Leaves out
/// names that start with a dot, such as the `._` files a Mac writes to memory cards.
///
/// Sorted in natural order: case is ignored and runs of digits compare as numbers of any
/// length, so `DSC_9` comes before `DSC_10`. Names that still tie compare byte by byte.
/// Must stay fast with 10,000 files, so it does not open them.
pub fn list_nefs(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut nefs: Vec<PathBuf> = fs::read_dir(folder)?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            !name.as_encoded_bytes().starts_with(b".")
                && Path::new(&name)
                    .extension()
                    .is_some_and(|ext| ext.as_encoded_bytes().eq_ignore_ascii_case(b"nef"))
        })
        .filter(|entry| kind(entry).is_some_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .collect();
    sort_natural(&mut nefs);
    Ok(nefs)
}

/// The file type, following a symbolic link. `None` if the entry cannot be read.
fn kind(entry: &DirEntry) -> Option<fs::FileType> {
    let file_type = entry.file_type().ok()?;
    if file_type.is_symlink() {
        fs::metadata(entry.path()).ok().map(|meta| meta.file_type())
    } else {
        Some(file_type)
    }
}

fn is_hidden(entry: &DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().starts_with(b".") || windows_hidden(entry)
}

#[cfg(windows)]
fn windows_hidden(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & HIDDEN_OR_SYSTEM != 0)
}

#[cfg(not(windows))]
fn windows_hidden(_: &DirEntry) -> bool {
    false
}

/// One piece of a name: a run of ASCII digits as a number, or a run of other characters.
/// Numbers compare by length, then digits, so leading zeros are dropped first.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Chunk {
    Number { len: usize, digits: String },
    Text(String),
}

/// Case-folded chunks. Invalid UTF-8 becomes U+FFFD here, which is fine: ties are broken by
/// the raw bytes, so the order is still total.
fn natural_key(name: &OsStr) -> Vec<Chunk> {
    let text = name.to_string_lossy();
    let mut chars = text.chars().peekable();
    let mut chunks = Vec::new();
    while let Some(&first) = chars.peek() {
        if first.is_ascii_digit() {
            let mut digits = String::new();
            while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                digits.push(digit);
            }
            let digits = digits.trim_start_matches('0').to_string();
            chunks.push(Chunk::Number {
                len: digits.len(),
                digits,
            });
        } else {
            let mut run = String::new();
            while let Some(c) = chars.next_if(|c| !c.is_ascii_digit()) {
                run.extend(c.to_lowercase());
            }
            chunks.push(Chunk::Text(run));
        }
    }
    chunks
}

/// The order that [`list_nefs`] sorts in, for two file names.
pub fn natural_cmp(a: &OsStr, b: &OsStr) -> Ordering {
    (natural_key(a), a.as_encoded_bytes()).cmp(&(natural_key(b), b.as_encoded_bytes()))
}

fn sort_natural(paths: &mut [PathBuf]) {
    paths.sort_by_cached_key(|path| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        (natural_key(name), name.as_encoded_bytes().to_vec())
    });
}
