use gallra::picks::{move_picks, undo_move};
use std::fs;
use std::path::{Path, PathBuf};

fn touch(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, name).unwrap();
    p
}

#[test]
fn moves_nef_and_sidecar_then_undoes_it() {
    let dir = tempfile::tempdir().unwrap();
    let nef = touch(dir.path(), "DSC_1.NEF");
    let xmp = touch(dir.path(), "DSC_1.xmp");
    touch(dir.path(), "DSC_2.NEF");

    let moved = move_picks(dir.path(), std::slice::from_ref(&nef), "Picks").unwrap();
    let picks = dir.path().join("Picks");
    assert_eq!(moved.created.as_deref(), Some(picks.as_path()));
    assert_eq!(
        moved.files,
        vec![
            (nef.clone(), picks.join("DSC_1.NEF")),
            (xmp.clone(), picks.join("DSC_1.xmp")),
        ]
    );
    assert!(!nef.exists() && !xmp.exists());
    assert!(picks.join("DSC_1.NEF").exists() && picks.join("DSC_1.xmp").exists());

    undo_move(&moved).unwrap();
    assert!(nef.exists() && xmp.exists());
    assert!(!picks.exists());
}

#[test]
fn reuses_an_existing_subfolder_and_keeps_it_on_undo() {
    let dir = tempfile::tempdir().unwrap();
    let nef = touch(dir.path(), "a.nef");
    fs::create_dir(dir.path().join("Picks")).unwrap();
    let moved = move_picks(dir.path(), std::slice::from_ref(&nef), "Picks").unwrap();
    assert_eq!(moved.created, None);
    undo_move(&moved).unwrap();
    assert!(dir.path().join("Picks").is_dir());
}

#[test]
fn undo_keeps_a_subfolder_the_user_has_added_to() {
    let dir = tempfile::tempdir().unwrap();
    let nef = touch(dir.path(), "a.NEF");
    let moved = move_picks(dir.path(), std::slice::from_ref(&nef), "Picks").unwrap();
    touch(&dir.path().join("Picks"), "extra.jpg");
    undo_move(&moved).unwrap();
    assert!(nef.exists());
    assert!(dir.path().join("Picks/extra.jpg").exists());
}

#[test]
fn undo_refuses_and_changes_nothing_when_a_moved_file_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    let b = touch(dir.path(), "b.NEF");
    let moved = move_picks(dir.path(), &[a.clone(), b.clone()], "Picks").unwrap();
    fs::remove_file(dir.path().join("Picks/b.NEF")).unwrap();
    assert!(undo_move(&moved).is_err());
    assert!(dir.path().join("Picks/a.NEF").exists());
    assert!(!a.exists());
}

#[test]
fn undo_refuses_when_the_original_place_is_taken_again() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    let moved = move_picks(dir.path(), std::slice::from_ref(&a), "Picks").unwrap();
    touch(dir.path(), "a.NEF");
    assert!(undo_move(&moved).is_err());
    assert!(dir.path().join("Picks/a.NEF").exists());
}

#[test]
fn never_overwrites_an_existing_target() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    fs::create_dir(dir.path().join("Picks")).unwrap();
    touch(&dir.path().join("Picks"), "a.NEF");
    assert!(move_picks(dir.path(), std::slice::from_ref(&a), "Picks").is_err());
    assert!(a.exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("Picks/a.NEF")).unwrap(),
        "a.NEF"
    );
}

#[cfg(unix)]
#[test]
fn a_dangling_link_at_the_target_counts_as_taken() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    fs::create_dir(dir.path().join("Picks")).unwrap();
    std::os::unix::fs::symlink("/nonexistent/x", dir.path().join("Picks/a.NEF")).unwrap();
    assert!(move_picks(dir.path(), std::slice::from_ref(&a), "Picks").is_err());
    assert!(a.exists());
}

#[test]
fn rejects_duplicates_outsiders_and_empty_lists_without_moving() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    let outside = touch(other.path(), "o.NEF");
    assert!(move_picks(dir.path(), &[a.clone(), a.clone()], "Picks").is_err());
    assert!(move_picks(dir.path(), std::slice::from_ref(&outside), "Picks").is_err());
    assert!(move_picks(dir.path(), &[], "Picks").is_err());
    assert!(a.exists());
    assert!(!dir.path().join("Picks").exists());
}

#[test]
fn rejects_bad_folder_names() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    for name in [
        "", ".", "..", "a.", "a ", "a/b", "a\\b", "a:b", "a*", "a?", "a\"", "a<", "a>", "a|",
        "x\u{7}y", "CON", "nul.txt", "com1", "LPT9.log",
    ] {
        assert!(
            move_picks(dir.path(), std::slice::from_ref(&a), name).is_err(),
            "{name:?}"
        );
    }
    assert!(a.exists());
}

#[test]
fn rejects_a_subfolder_name_that_is_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    touch(dir.path(), "Picks");
    assert!(move_picks(dir.path(), std::slice::from_ref(&a), "Picks").is_err());
    assert!(a.exists());
}

#[test]
fn a_sidecar_that_is_a_folder_blocks_the_move() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.NEF");
    fs::create_dir(dir.path().join("a.xmp")).unwrap();
    assert!(move_picks(dir.path(), std::slice::from_ref(&a), "Picks").is_err());
    assert!(a.exists());
    assert!(!dir.path().join("Picks").exists());
}
