use std::fs;
use std::path::PathBuf;

use gallra::library::{list_folders, list_nefs, roots};

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn nefs_are_found_by_extension_case_and_skip_dots_dirs_and_other_files() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    for name in [
        "a.NEF",
        "b.nef",
        "c.Nef",
        "._d.NEF",
        "e.jpg",
        "NEF",
        "f.NEF.txt",
    ] {
        fs::write(p.join(name), b"").unwrap();
    }
    fs::create_dir(p.join("folder.NEF")).unwrap();
    assert_eq!(names(&list_nefs(p).unwrap()), ["a.NEF", "b.nef", "c.Nef"]);
}

#[test]
fn natural_order_compares_digit_runs_as_numbers_of_any_length() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let huge = format!("DSC_{}.NEF", "9".repeat(40));
    let bigger = format!("DSC_1{}.NEF", "0".repeat(40));
    let files = [
        "DSC_10.NEF",
        "DSC_9.NEF",
        "dsc_2.NEF",
        "DSC_007.NEF",
        "DSC_7.NEF",
        &bigger,
        &huge,
    ];
    for name in files {
        fs::write(p.join(name), b"").unwrap();
    }
    assert_eq!(
        names(&list_nefs(p).unwrap()),
        [
            "dsc_2.NEF",
            "DSC_007.NEF",
            "DSC_7.NEF",
            "DSC_9.NEF",
            "DSC_10.NEF",
            &huge,
            &bigger
        ]
    );
}

#[test]
fn folders_skip_hidden_and_files_and_are_sorted() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("B2")).unwrap();
    fs::create_dir(p.join("b10")).unwrap();
    fs::create_dir(p.join(".hidden")).unwrap();
    fs::write(p.join("file.txt"), b"").unwrap();
    assert_eq!(names(&list_folders(p).unwrap()), ["B2", "b10"]);
}

#[test]
fn unreadable_folder_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    assert!(list_folders(&missing).is_err());
    assert!(list_nefs(&missing).is_err());
}

#[cfg(unix)]
#[test]
fn symlinks_to_files_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let target = p.join("real.NEF");
    fs::write(&target, b"").unwrap();
    std::os::unix::fs::symlink(&target, p.join("link.NEF")).unwrap();
    let got = list_nefs(p).unwrap();
    assert_eq!(got.len(), 2);
}

// macOS file systems refuse names that are not valid UTF-8, so only Linux can create one.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn non_utf8_names_are_kept() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let odd = p.join(OsStr::from_bytes(b"bad\xff.NEF"));
    fs::write(&odd, b"").unwrap();
    let got = list_nefs(p).unwrap();
    assert_eq!(got.len(), 1);
    assert!(got.contains(&odd));
}

#[test]
fn roots_are_not_empty_on_this_machine() {
    assert!(!roots().is_empty());
}
