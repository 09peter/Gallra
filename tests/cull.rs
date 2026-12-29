//! The culling rules, from the sequences the specification names, plus the edge cases.

use std::path::PathBuf;

use gallra::cull::{Culler, Photo};

/// Photos named `0.nef`, `1.nef`, ... with the given stars.
fn photos(stars: &[u8]) -> Vec<Photo> {
    stars
        .iter()
        .enumerate()
        .map(|(i, &stars)| Photo {
            path: PathBuf::from(format!("{i}.nef")),
            stars,
        })
        .collect()
}

fn current_name(culler: &Culler) -> Option<String> {
    culler.current().map(|p| p.path.display().to_string())
}

#[test]
fn starts_on_first_photo_with_everything_showing() {
    let culler = Culler::new(photos(&[0, 3, 1]));
    assert_eq!(culler.showing().len(), 3);
    assert_eq!(culler.position(), Some(0));
    assert_eq!(current_name(&culler).as_deref(), Some("0.nef"));
    assert_eq!(culler.min_stars(), 0);
    assert!(!culler.pass_ended());
}

#[test]
fn rating_past_photos_keeps_their_stars() {
    let mut culler = Culler::new(photos(&[0, 0, 0, 0, 0]));
    culler.rate(1); // photo 1, then on to photo 2
    culler.advance();
    culler.rate(1); // photo 3, then on to photo 4
    assert_eq!(culler.showing()[0].stars, 1);
    assert_eq!(culler.showing()[2].stars, 1);
    assert_eq!(current_name(&culler).as_deref(), Some("3.nef"));
}

#[test]
fn zero_stars_on_a_showing_photo_stays_put() {
    let mut culler = Culler::new(photos(&[0, 0]));
    assert!(culler.rate(0).is_some());
    assert_eq!(culler.position(), Some(0));
}

#[test]
fn setting_zero_removes_a_photo_and_the_next_takes_its_place() {
    let mut culler = Culler::new(photos(&[1; 10]));
    culler.set_min_stars(1);
    culler.go_to(2);
    let change = culler.rate(0).expect("a photo was current");
    assert_eq!(change.stars, 0);
    assert_eq!(culler.showing().len(), 9);
    assert_eq!(culler.position(), Some(2));
    assert_eq!(current_name(&culler).as_deref(), Some("3.nef"));
}

#[test]
fn rating_the_last_photo_ends_the_pass_and_next_pass_shows_starred_ones() {
    let mut culler = Culler::new(photos(&[0, 0, 1]));
    culler.go_to(2);
    culler.rate(1);
    assert_eq!(current_name(&culler).as_deref(), Some("2.nef"));
    assert!(culler.pass_ended());

    assert!(culler.next_pass());
    assert_eq!(culler.min_stars(), 1);
    assert_eq!(culler.showing().len(), 1);
    assert_eq!(culler.position(), Some(0));
    assert_eq!(current_name(&culler).as_deref(), Some("2.nef"));
    assert!(!culler.pass_ended());
}

#[test]
fn rating_the_last_showing_photo_out_of_view_ends_on_the_one_before() {
    let mut culler = Culler::new(photos(&[1, 1, 1]));
    culler.set_min_stars(1);
    culler.go_to(2);
    culler.rate(0);
    assert!(culler.pass_ended());
    assert_eq!(culler.position(), Some(1));
    assert_eq!(current_name(&culler).as_deref(), Some("1.nef"));
}

#[test]
fn next_pass_refuses_unless_the_pass_ended_and_photos_qualify() {
    let mut culler = Culler::new(photos(&[0, 0]));
    assert!(!culler.next_pass());
    culler.go_to(1);
    culler.advance();
    assert!(culler.pass_ended());
    assert!(!culler.next_pass());
    assert_eq!(culler.min_stars(), 0);
}

#[test]
fn undo_after_a_filter_change_goes_back_to_the_filter_and_the_photo() {
    let mut culler = Culler::new(photos(&[0, 0, 0, 0]));
    culler.advance();
    culler.rate(2); // photo 1, now on photo 2
    culler.set_min_stars(2);
    assert_eq!(culler.showing().len(), 1);

    let change = culler.undo().expect("one rating to undo");
    assert_eq!(change.stars, 0);
    assert_eq!(culler.min_stars(), 0);
    assert_eq!(culler.showing().len(), 4);
    assert_eq!(culler.position(), Some(1));
    assert_eq!(current_name(&culler).as_deref(), Some("1.nef"));
    assert_eq!(culler.count(2), 0);
}

#[test]
fn undo_takes_back_the_end_of_the_pass_and_every_step_unwinds() {
    let mut culler = Culler::new(photos(&[0, 0]));
    culler.go_to(1);
    culler.rate(1);
    assert!(culler.pass_ended());

    let change = culler.undo().expect("rating to undo");
    assert_eq!(change.stars, 0);
    assert!(!culler.pass_ended());
    assert_eq!(current_name(&culler).as_deref(), Some("1.nef"));

    culler.rate(3);
    culler.rate(2);
    assert!(culler.undo().is_some());
    assert!(culler.undo().is_some());
    assert!(culler.undo().is_none());
}

#[test]
fn rating_above_five_changes_nothing() {
    let mut culler = Culler::new(photos(&[0]));
    assert!(culler.rate(6).is_none());
    assert_eq!(culler.count(0), 1);
    assert!(culler.undo().is_none());
}

#[test]
fn counts_are_at_least_the_given_stars() {
    let culler = Culler::new(photos(&[0, 1, 2, 5]));
    assert_eq!(culler.count(0), 4);
    assert_eq!(culler.count(2), 2);
    assert_eq!(culler.count(5), 1);
    assert_eq!(culler.count(6), 0);
}

#[test]
fn empty_folder_never_panics() {
    let mut culler = Culler::new(Vec::new());
    assert!(culler.showing().is_empty());
    assert_eq!(culler.position(), None);
    assert!(culler.current().is_none());
    assert_eq!(culler.count(0), 0);
    culler.advance();
    culler.back();
    culler.go_to(5);
    assert!(culler.rate(3).is_none());
    assert!(culler.undo().is_none());
    assert!(!culler.next_pass());
    culler.set_min_stars(1);
    assert!(!culler.pass_ended());
}

#[test]
fn filter_showing_nothing_never_panics() {
    let mut culler = Culler::new(photos(&[1, 2]));
    culler.set_min_stars(5);
    assert!(culler.showing().is_empty());
    assert_eq!(culler.position(), None);
    assert!(culler.current().is_none());
    assert!(culler.rate(1).is_none());
    culler.advance();
    assert!(culler.pass_ended());
}

#[test]
fn back_and_go_to_clear_the_end_of_the_pass() {
    let mut culler = Culler::new(photos(&[0, 0, 0]));
    culler.go_to(2);
    culler.advance();
    assert!(culler.pass_ended());
    culler.back();
    assert!(!culler.pass_ended());
    assert_eq!(culler.position(), Some(1));

    culler.go_to(99);
    assert_eq!(culler.position(), Some(2));
    assert!(!culler.pass_ended());
}

#[test]
fn choosing_a_level_goes_back_to_the_photo_that_was_current_there() {
    let mut culler = Culler::new(photos(&[1, 1, 0, 1, 1]));
    culler.set_min_stars(1);
    culler.advance();
    culler.advance();
    assert_eq!(current_name(&culler).as_deref(), Some("3.nef"));
    culler.set_min_stars(0);
    assert_eq!(
        current_name(&culler).as_deref(),
        Some("0.nef"),
        "level 0 was left at 0"
    );
    culler.set_min_stars(1);
    assert_eq!(current_name(&culler).as_deref(), Some("3.nef"));
}

#[test]
fn a_level_never_visited_starts_at_the_first_photo() {
    let mut culler = Culler::new(photos(&[0, 2, 2, 2]));
    culler.set_min_stars(2);
    assert_eq!(current_name(&culler).as_deref(), Some("1.nef"));
}

#[test]
fn next_pass_starts_at_the_first_photo_even_when_another_was_remembered() {
    let mut culler = Culler::new(photos(&[1, 2, 2]));
    culler.set_min_stars(2);
    culler.go_to(1);
    culler.set_min_stars(1);
    culler.go_to(2);
    culler.advance();
    assert!(culler.pass_ended());
    assert!(culler.next_pass());
    assert_eq!(
        current_name(&culler).as_deref(),
        Some("1.nef"),
        "the first photo of level 2"
    );
}

#[test]
fn a_remembered_photo_that_no_longer_shows_gives_the_next_one_in_name_order() {
    let mut culler = Culler::new(photos(&[2, 2, 1, 2]));
    culler.set_min_stars(2);
    culler.go_to(1);
    culler.set_min_stars(0);
    culler.restore(&PathBuf::from("1.nef"), 1);
    culler.set_min_stars(2);
    assert_eq!(current_name(&culler).as_deref(), Some("3.nef"));

    culler.set_min_stars(0);
    culler.restore(&PathBuf::from("3.nef"), 1);
    culler.set_min_stars(2);
    assert_eq!(
        current_name(&culler).as_deref(),
        Some("0.nef"),
        "the last one, when none is after"
    );
}

#[test]
fn refresh_keeps_the_current_photo_and_puts_new_ones_in_order() {
    let mut culler = Culler::new(photos(&[0, 0, 0]));
    culler.go_to(1);
    let with = |names: &[&str]| -> Vec<Photo> {
        names
            .iter()
            .map(|n| Photo {
                path: PathBuf::from(n),
                stars: 0,
            })
            .collect()
    };
    culler.refresh(with(&["0.nef", "1.nef", "1b.nef", "2.nef"]));
    assert_eq!(current_name(&culler).as_deref(), Some("1.nef"));
    culler.refresh(with(&["0.nef", "2.nef"]));
    assert_eq!(
        current_name(&culler).as_deref(),
        Some("2.nef"),
        "the next one takes its place"
    );
    culler.refresh(with(&["0.nef"]));
    assert_eq!(
        current_name(&culler).as_deref(),
        Some("0.nef"),
        "the last one, when none is after"
    );
}

#[test]
fn a_place_taken_from_one_culler_puts_another_back_on_the_same_photo() {
    let mut culler = Culler::new(photos(&[1, 1, 0, 1]));
    culler.set_min_stars(1);
    culler.advance();
    let place = culler.place();
    let mut again = Culler::new(photos(&[1, 1, 0, 1]));
    again.set_place(&place);
    assert_eq!(again.min_stars(), 1);
    assert_eq!(current_name(&again).as_deref(), Some("1.nef"));
}
