//! Export to DaVinci Resolve: the copy, and on Linux the whole export with a fake Resolve.

use gallra::export::{copy, name};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

/// The least of a NEF that says when it was taken.
fn dated(date: &str) -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    let mut ifd = |tag: u16, kind: u16, count: u32, value: u32| {
        b.extend(1u16.to_le_bytes());
        b.extend(tag.to_le_bytes());
        b.extend(kind.to_le_bytes());
        b.extend(count.to_le_bytes());
        b.extend(value.to_le_bytes());
        b.extend(0u32.to_le_bytes());
    };
    ifd(0x8769, 4, 1, 26);
    ifd(0x9003, 2, 20, 44);
    b.extend(date.as_bytes());
    b.push(0);
    b
}

fn nefs(dir: &Path, dates: &[&str]) -> Vec<PathBuf> {
    let write = |(i, date): (usize, &&str)| {
        let path = dir.join(format!("DSC_{:04}.NEF", i + 1));
        fs::write(&path, dated(date)).unwrap();
        path
    };
    dates.iter().enumerate().map(write).collect()
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

const DAY: &str = "2026:12:28 14:31:42";

#[test]
fn the_name_has_the_first_and_the_last_day() {
    let dir = tempfile::tempdir().unwrap();
    let days = [
        DAY,
        "2026:12:20 09:00:00",
        "0000:00:00 00:00:00",
        "2026:12:23 09:00:00",
    ];
    let all = nefs(dir.path(), &days);
    assert_eq!(name(&all), "photos 2026-12-20 to 2026-12-28");
    assert_eq!(name(&all[..1]), "photos 2026-12-28");
    assert_eq!(name(&all[2..3]), "photos");
    assert_eq!(name(&[dir.path().join("gone.NEF")]), "photos");
}

#[test]
fn a_copy_takes_the_sidecars_and_leaves_the_originals() {
    let (card, drive) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let photos = nefs(card.path(), &[DAY, DAY]);
    fs::write(card.path().join("DSC_0002.xmp"), "stars").unwrap();
    let seen = RefCell::new(Vec::new());
    let copies = copy(&photos, drive.path(), "photos", |n| {
        seen.borrow_mut().push(n)
    })
    .unwrap();

    let dir = drive.path().join("photos");
    assert_eq!(copies, [dir.join("DSC_0001.NEF"), dir.join("DSC_0002.NEF")]);
    assert_eq!(
        listing(&dir),
        ["DSC_0001.NEF", "DSC_0002.NEF", "DSC_0002.xmp"]
    );
    assert_eq!(fs::read(&copies[0]).unwrap(), dated(DAY));
    assert_eq!(fs::read(dir.join("DSC_0002.xmp")).unwrap(), b"stars");
    assert_eq!(listing(card.path()), listing(&dir));
    assert_eq!(*seen.borrow(), [1, 2]);

    // A second export never touches the first.
    fs::write(&copies[0], "edited").unwrap();
    let again = copy(&photos, drive.path(), "photos", |_| {}).unwrap();
    assert!(again[0].starts_with(drive.path().join("photos (2)")));
    assert_eq!(fs::read(&copies[0]).unwrap(), b"edited");
}

#[test]
fn a_copy_that_fails_leaves_nothing_behind() {
    let (card, drive) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut photos = nefs(card.path(), &[DAY, DAY]);
    photos.push(card.path().join("gone.NEF"));
    let error = copy(&photos, drive.path(), "photos", |_| {}).unwrap_err();
    assert!(format!("{error:#}").contains("gone.NEF"), "{error:#}");
    assert!(listing(drive.path()).is_empty());
    assert_eq!(listing(card.path()).len(), 2, "the originals stay");
}

#[cfg(target_os = "linux")]
#[path = "common/resolve.rs"]
mod fake;

#[cfg(target_os = "linux")]
mod resolve {
    use super::*;
    use fake::{calls, fake};
    use gallra::export::run;
    use gallra::resolve::State;

    /// Exports two photos with `scenario`. Returns the result and what Resolve was asked.
    fn export(scenario: &str) -> (Result<String, String>, String) {
        export_with(scenario, |_| {})
    }

    fn export_with(scenario: &str, prepare: impl Fn(&Path)) -> (Result<String, String>, String) {
        let (home, card) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // A quote and a letter beyond ASCII, as in a user's name.
        let drive = tempfile::Builder::new()
            .prefix("Zoë's drive ")
            .tempdir()
            .unwrap();
        prepare(home.path());
        let photos = nefs(card.path(), &[DAY, DAY]);
        let resolve = fake(home.path(), scenario);
        let result = resolve
            .check()
            .and_then(|state| run(&resolve, state, &photos, drive.path(), |_| {}))
            .map_err(|e| format!("{e:#}"));
        let calls = calls(home.path()).replace(drive.path().to_str().unwrap(), "DRIVE");
        (result, calls)
    }

    #[test]
    fn an_export_makes_the_project_the_album_and_the_grade() {
        let (result, calls) = export("");
        let project = "photos 2026-12-28";
        assert_eq!(
            result.unwrap(),
            format!("2 photos exported to {project} in Resolve.")
        );
        assert_eq!(
            calls.lines().collect::<Vec<_>>(),
            [
                "project photos 2026-12-28",
                "import DRIVE/photos 2026-12-28/DSC_0001.NEF",
                "import DRIVE/photos 2026-12-28/DSC_0002.NEF",
                "album photos 2026-12-28 2",
                "page color",
                "grade DSC_0001.NEF the first grade 0",
                "grade DSC_0002.NEF the first grade 0",
                "save",
            ]
        );
    }

    #[test]
    fn a_closed_resolve_is_started_first() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(fake(home.path(), "closed").check().unwrap(), State::Closed);
        assert!(export("closed").0.is_ok());
    }

    #[test]
    fn work_in_the_open_project_stops_it_before_anything_is_copied() {
        let (result, calls) = export("open work");
        assert!(
            result
                .unwrap_err()
                .starts_with("Wedding is open in Resolve.")
        );
        assert_eq!(calls, "");
    }

    #[test]
    fn a_resolve_that_does_not_answer_says_which_setting() {
        assert!(export("closed silent").0.unwrap_err().contains("Local"));
    }

    #[test]
    fn a_missing_resolve_says_so() {
        let home = tempfile::tempdir().unwrap();
        let mut resolve = fake(home.path(), "");
        resolve.runner = home.path().join("none");
        let error = resolve.check().unwrap_err().to_string();
        assert!(error.contains("not installed"), "{error}");
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let home = tempfile::tempdir().unwrap();
        let photo = nefs(home.path(), &[DAY]);
        // The fake has a project called Photos.
        let done = fake(home.path(), "").export("photos", &photo).unwrap();
        assert_eq!(done.project, "photos (2)");
    }

    #[test]
    fn the_grade_file_is_only_for_when_resolve_gives_none() {
        let own = |home: &Path| fs::write(home.join("grade.drx"), "own").unwrap();
        for scenario in ["no album", "no export"] {
            let (result, calls) = export_with(scenario, own);
            assert!(result.unwrap().ends_with("in Resolve."), "{scenario}");
            assert!(calls.contains("grade DSC_0002.NEF own 0"), "{scenario}");
        }
        assert!(export_with("", own).1.contains("the first grade"));

        // Without the file: no album means no grade is wanted, so nothing is said.
        let (result, calls) = export("no album");
        assert!(result.unwrap().ends_with("in Resolve."));
        assert!(!calls.contains("grade"));
        assert!(export("no export").0.unwrap().contains("Show the Gallery"));
    }

    #[test]
    fn a_step_that_fails_is_told_and_keeps_the_others() {
        for (scenario, note) in [
            ("refuses one", "Resolve imported 1 of 2 photos."),
            ("old version", "needs version 21.1.2"),
            ("no grading", "The grade went on 0 of 2 photos only."),
        ] {
            let (result, calls) = export(scenario);
            let text = result.unwrap();
            assert!(text.contains(note), "{scenario}: {text}");
            assert!(calls.ends_with("save\n"), "{scenario}");
        }
        let error = export("refuses all").0.unwrap_err();
        assert!(error.contains("are copied to photos 2026-12-28"), "{error}");
        assert!(error.contains("imported none"), "{error}");
    }
}
