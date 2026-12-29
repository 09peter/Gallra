//! The culling rules: which photos show, which one is current, and what a key press does.
//! Pure state. It touches no files; the caller saves each returned [`Change`].

use crate::library;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    pub path: PathBuf,
    pub stars: u8,
}

/// A rating the caller must now write to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub stars: u8,
}

/// Where the user is in a folder. Photos are file names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub min_stars: u8,
    /// The photo that was current last, by filter level.
    pub photos: BTreeMap<u8, OsString>,
}

/// What a rating changed, so that undo can put it back.
struct Step {
    path: PathBuf,
    /// Stars the photo had before the rating.
    stars: u8,
    min_stars: u8,
    pos: usize,
}

/// The photos of one open folder. "Showing" means having at least `min_stars` stars.
pub struct Culler {
    photos: Vec<Photo>,
    /// How many photos have each star count, so `count` does not scan the folder.
    counts: [usize; 256],
    min_stars: u8,
    /// Indices into `photos` of the photos that show, in order.
    shown: Vec<usize>,
    /// Index into `shown` of the current photo. Zero when nothing shows.
    pos: usize,
    ended: bool,
    history: Vec<Step>,
    /// The photo that was current when each filter level was last left, by file name.
    last: BTreeMap<u8, OsString>,
}

fn file_name(path: &Path) -> &OsStr {
    path.file_name().unwrap_or(path.as_os_str())
}

impl Culler {
    /// Starts at the first photo with every photo showing.
    pub fn new(photos: Vec<Photo>) -> Self {
        let mut culler = Self {
            photos: Vec::new(),
            counts: [0; 256],
            min_stars: 0,
            shown: Vec::new(),
            pos: 0,
            ended: false,
            history: Vec::new(),
            last: BTreeMap::new(),
        };
        culler.replace(photos);
        culler
    }

    /// Every photo in the folder, whatever shows, in their original order.
    pub fn photos(&self) -> &[Photo] {
        &self.photos
    }

    /// Sets the stars of the photo at `path` without a history step, for undo. The shown
    /// photos are updated; the position is left for the caller to set.
    pub fn restore(&mut self, path: &Path, stars: u8) {
        if let Some(i) = self.index_of(path) {
            self.set_stars(i, stars);
            self.refilter();
        }
    }

    /// The photos that show, in their original order.
    pub fn showing(&self) -> Vec<&Photo> {
        self.shown.iter().map(|&i| &self.photos[i]).collect()
    }

    /// Index of the current photo in [`showing`](Self::showing), or `None` when that is empty.
    pub fn position(&self) -> Option<usize> {
        (!self.shown.is_empty()).then_some(self.pos)
    }

    pub fn current(&self) -> Option<&Photo> {
        self.shown.get(self.pos).map(|&i| &self.photos[i])
    }

    pub fn min_stars(&self) -> u8 {
        self.min_stars
    }

    /// How many photos in the folder have at least `stars` stars.
    pub fn count(&self, stars: u8) -> usize {
        self.counts[stars as usize..].iter().sum()
    }

    /// Whether the user has gone past the last photo. The last photo stays current.
    pub fn pass_ended(&self) -> bool {
        self.ended
    }

    /// The place: the filter level, and for each level the photo that was current there last.
    pub fn place(&self) -> Place {
        let mut photos = self.last.clone();
        if let Some(photo) = self.current() {
            photos.insert(self.min_stars, file_name(&photo.path).to_os_string());
        }
        Place {
            min_stars: self.min_stars,
            photos,
        }
    }

    /// Goes to `place`: its filter level, at the photo remembered there.
    pub fn set_place(&mut self, place: &Place) {
        self.last = place.photos.clone();
        self.min_stars = place.min_stars;
        self.refilter();
        self.pos = self.position_of(self.last.get(&self.min_stars).map(OsString::as_os_str));
        self.ended = false;
    }

    /// Goes to the next photo. On the last one, or when nothing shows, the pass ends.
    pub fn advance(&mut self) {
        if self.pos + 1 < self.shown.len() {
            self.pos += 1;
        } else {
            self.ended = true;
        }
    }

    /// Goes to the previous photo, if there is one. The pass is no longer ended.
    pub fn back(&mut self) {
        self.pos = self.pos.saturating_sub(1);
        self.ended = false;
    }

    /// Goes to a position in [`showing`](Self::showing); past the end means the last photo.
    /// The pass is no longer ended.
    pub fn go_to(&mut self, position: usize) {
        self.pos = position.min(self.shown.len().saturating_sub(1));
        self.ended = false;
    }

    /// Rates the current photo, 0 to 5, and returns what to save. `None` when nothing shows or
    /// `stars` is above 5.
    ///
    /// - The photo still shows and `stars` is not 0: go to the next photo, as `advance` does.
    /// - The photo still shows and `stars` is 0: stay on it.
    /// - The photo no longer shows: the one after it takes its position. If it was the last,
    ///   the pass ends and the photo before it becomes current.
    ///
    /// Giving a photo the stars it already has counts as rating it.
    pub fn rate(&mut self, stars: u8) -> Option<Change> {
        if stars > 5 {
            return None;
        }
        let index = *self.shown.get(self.pos)?;
        let path = self.photos[index].path.clone();
        self.history.push(Step {
            path: path.clone(),
            stars: self.photos[index].stars,
            min_stars: self.min_stars,
            pos: self.pos,
        });
        self.set_stars(index, stars);
        if stars >= self.min_stars {
            if stars > 0 {
                self.advance();
            }
        } else {
            self.shown.remove(self.pos);
            if self.pos >= self.shown.len() {
                self.ended = true;
                self.pos = self.shown.len().saturating_sub(1);
            }
        }
        Some(Change { path, stars })
    }

    /// Shows photos with at least `stars` stars. Goes to the photo that was current at that
    /// level last, or else the first one. The pass is not ended.
    pub fn set_min_stars(&mut self, stars: u8) {
        if let Some(photo) = self.current() {
            let name = file_name(&photo.path).to_os_string();
            self.last.insert(self.min_stars, name);
        }
        self.min_stars = stars;
        self.refilter();
        self.pos = self.position_of(self.last.get(&stars).map(OsString::as_os_str));
        self.ended = false;
    }

    /// Starts the next pass: one more star, from the first photo. Does nothing and returns
    /// false unless the pass has ended and some photo has that many stars.
    pub fn next_pass(&mut self) -> bool {
        let Some(stars) = self.min_stars.checked_add(1) else {
            return false;
        };
        if !self.ended || self.count(stars) == 0 {
            return false;
        }
        self.set_min_stars(stars);
        self.pos = 0;
        true
    }

    /// Takes back the latest rating and returns what to save. Also restores the position and
    /// `min_stars` from just before it, and the pass is not ended. `None` when nothing is left.
    pub fn undo(&mut self) -> Option<Change> {
        let step = self.history.pop()?;
        if let Some(index) = self.index_of(&step.path) {
            self.set_stars(index, step.stars);
        }
        self.min_stars = step.min_stars;
        self.refilter();
        self.pos = step.pos.min(self.shown.len().saturating_sub(1));
        self.ended = false;
        Some(Change {
            path: step.path,
            stars: step.stars,
        })
    }

    /// Replaces the photos of the folder with `photos`, which are in file name order with the
    /// stars they have. The current photo stays. If it is gone, the next one that shows takes
    /// its place, or the last one if there is none after it.
    pub fn refresh(&mut self, photos: Vec<Photo>) {
        let current = self.current().map(|p| file_name(&p.path).to_os_string());
        self.replace(photos);
        self.pos = self.position_of(current.as_deref());
    }

    fn replace(&mut self, photos: Vec<Photo>) {
        self.counts = [0; 256];
        for photo in &photos {
            self.counts[photo.stars as usize] += 1;
        }
        self.photos = photos;
        self.refilter();
    }

    fn index_of(&self, path: &Path) -> Option<usize> {
        self.photos.iter().position(|p| p.path == path)
    }

    /// Position in `shown` of the first photo that shows at or after `name` in file name order,
    /// or the last one. Zero when there is no name, or nothing shows.
    fn position_of(&self, name: Option<&OsStr>) -> usize {
        let Some(name) = name else {
            return 0;
        };
        let at = self.shown.partition_point(|&i| {
            library::natural_cmp(file_name(&self.photos[i].path), name) == Ordering::Less
        });
        at.min(self.shown.len().saturating_sub(1))
    }

    fn set_stars(&mut self, index: usize, stars: u8) {
        let photo = &mut self.photos[index];
        self.counts[photo.stars as usize] -= 1;
        self.counts[stars as usize] += 1;
        photo.stars = stars;
    }

    fn refilter(&mut self) {
        self.shown = (0..self.photos.len())
            .filter(|&i| self.photos[i].stars >= self.min_stars)
            .collect();
    }
}
