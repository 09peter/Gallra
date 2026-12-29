//! Opens a Nikon ZR NEF and returns its sensor data.
//!
//! High Efficiency and High Efficiency★ files go to `ticoraw`, everything else to `rawler`.
//! `ticoraw::inspect_nef` tells them apart. The embedded JPEG is never read.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, anyhow, bail};
use rawler::imgop::xyz::Illuminant;
use rawler::rawimage::{RawImageData, RawPhotometricInterpretation};
use rawler::rawsource::RawSource;
use ticoraw::RawCodec;
use ticoraw::tiff::{Tiff, first_uint};

/// Adobe's baseline exposure for the ZR (and other lossless bodies) in EV.
const LOSSLESS_BASELINE_EV: f32 = 0.25;

/// What the camera noted about the shot. `None` for what the file does not say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shot {
    pub focal_mm: Option<f32>,
    pub aperture: Option<f32>,
    pub iso: Option<u32>,
    /// Camera time, `2025-09-03 14:31`.
    pub date: Option<String>,
}

/// The line the title bar shows: `85 mm   f/1.4   ISO 64000   2025-09-03 14:31`, with the
/// missing values left out with their spaces. Empty when none is there.
impl std::fmt::Display for Shot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts = Vec::new();
        if let Some(mm) = self.focal_mm {
            parts.push(format!("{} mm", trim(mm)));
        }
        if let Some(n) = self.aperture {
            parts.push(format!("f/{}", trim(n)));
        }
        if let Some(iso) = self.iso {
            parts.push(format!("ISO {iso}"));
        }
        if let Some(date) = &self.date {
            parts.push(date.clone());
        }
        f.write_str(&parts.join("   "))
    }
}

/// One decimal at most, without zeros after the point: `24`, `10.5`.
fn trim(v: f32) -> String {
    format!("{v:.1}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

/// One photo's sensor data, cropped to the recommended image area.
#[derive(Debug, Clone, PartialEq)]
pub struct RawPhoto {
    pub width: u32,
    pub height: u32,
    /// `width * height` samples, row by row. The top-left 2x2 block is always R G / G B:
    /// a crop that starts on an odd row or column moves inwards by one to keep it so.
    pub cfa: Vec<u16>,
    /// Black level for the R, G, G, B positions of the 2x2 block.
    pub black: [f32; 4],
    /// Value at which the sensor is saturated.
    pub white: f32,
    /// As-shot white balance multipliers for R, G, B, scaled so that G is 1.
    pub wb: [f32; 3],
    /// XYZ (D65) to camera RGB, one row per camera channel.
    pub xyz_to_cam: [[f32; 3]; 3],
    /// Exposure correction in stops. `ticoraw` reports it for High Efficiency files. A
    /// lossless file uses 0.25, the value Adobe uses for this body.
    pub baseline_ev: f32,
    /// TIFF orientation, 1 to 8. The samples are not rotated.
    pub orientation: u8,
    pub shot: Shot,
}

/// Reads `path`. Returns an error, never a panic, for damaged, truncated or non-NEF files
/// and for files without white balance or a color matrix.
pub fn open_nef(path: &Path) -> anyhow::Result<RawPhoto> {
    let bytes = Arc::new(std::fs::read(path)?);
    let nef = std::panic::catch_unwind(|| ticoraw::container::parse_nef(&bytes))
        .map_err(|_| anyhow!("parser panicked on this file"))??;
    if nef.cfa_pattern != [0, 1, 1, 2] {
        bail!("CFA pattern other than R G / G B");
    }
    let orientation = nef.orientation as u8;
    // Metadata is a bonus: whatever goes wrong in it leaves the photo readable.
    let shot = std::panic::catch_unwind(|| read_shot(&bytes)).unwrap_or_default();
    if nef.codec == RawCodec::TicoRaw {
        // ticoraw should not panic on hostile input, but a panic must come back as an error.
        let raw = std::panic::catch_unwind(|| ticoraw::decode_nef(&bytes))
            .map_err(|_| anyhow!("decoder panicked on this file"))??;
        let c = raw.color;
        return Sensor {
            width: raw.image.width,
            height: raw.image.height,
            pixels: raw.image.pixels,
            black: c.black_level.map(f32::from),
            white: f32::from(c.white_level),
            wb: wb_from_neutral(c.as_shot_neutral.context("no as-shot white balance")?),
            xyz_to_cam: rows(
                c.color_matrix
                    .context("no colour matrix")?
                    .map(|(n, d)| n as f32 / d as f32),
            ),
            baseline_ev: raw
                .baseline_exposure
                .map_or(0.0, |(n, d)| n as f32 / d as f32),
            crop: raw.crop.map(|c| [c.x, c.y, c.width, c.height]),
        }
        .finish(orientation, shot);
    }
    // Lossless files: rawler decodes the samples only. Its own levels, matrix and crop are used.
    let img = rawler::decode(
        &RawSource::new_from_shared_vec(bytes.clone()),
        &Default::default(),
    )?;
    let RawPhotometricInterpretation::Cfa(cfg) = &img.photometric else {
        bail!("not a CFA image");
    };
    if cfg.cfa.name != "RGGB" || img.cpp != 1 {
        bail!("CFA pattern other than R G / G B");
    }
    let RawImageData::Integer(pixels) = img.data else {
        bail!("samples are not integers");
    };
    let [r, g, b, _] = img.wb_coeffs;
    let m = img
        .color_matrix
        .get(&Illuminant::D65)
        .context("no D65 colour matrix")?;
    Sensor {
        width: img.width,
        height: img.height,
        pixels,
        black: img
            .blacklevel
            .levels
            .iter()
            .take(4)
            .map(|l| l.n as f32 / l.d.max(1) as f32)
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| anyhow!("black levels for four positions"))?,
        white: *img.whitelevel.0.first().context("no white level")? as f32,
        wb: [r / g, 1.0, b / g],
        xyz_to_cam: rows(
            m.as_slice()
                .try_into()
                .context("colour matrix is not 3x3")?,
        ),
        baseline_ev: LOSSLESS_BASELINE_EV,
        crop: img.crop_area.map(|a| [a.p.x, a.p.y, a.d.w, a.d.h]),
    }
    .finish(orientation, shot)
}

/// Decoded samples and levels, from either library, in the meaning `RawPhoto` documents.
struct Sensor {
    width: usize,
    height: usize,
    pixels: Vec<u16>,
    black: [f32; 4],
    white: f32,
    wb: [f32; 3],
    xyz_to_cam: [[f32; 3]; 3],
    baseline_ev: f32,
    /// x, y, width, height in photosites; `None` means the whole frame.
    crop: Option<[usize; 4]>,
}

impl Sensor {
    fn finish(self, orientation: u8, shot: Shot) -> anyhow::Result<RawPhoto> {
        let (full_w, full_h) = (self.width, self.height);
        if self.pixels.len() != full_w * full_h {
            bail!("sample count does not match the frame size");
        }
        if !self.wb.iter().all(|v| v.is_finite() && *v > 0.0) {
            bail!("no usable white balance");
        }
        if !self.xyz_to_cam.iter().flatten().all(|v| v.is_finite()) {
            bail!("colour matrix is not finite");
        }
        // The origin moves inwards to an even row and column, so the top-left block stays R G / G B.
        // A crop that no longer fits falls back to the whole frame.
        let [x0, y0, w0, h0] = self.crop.unwrap_or([0, 0, full_w, full_h]);
        let (x, y) = (x0 + x0 % 2, y0 + y0 % 2);
        let (w, h) = (w0.saturating_sub(x - x0), h0.saturating_sub(y - y0));
        let fits = w > 0 && h > 0 && x.saturating_add(w) <= full_w && y.saturating_add(h) <= full_h;
        let (x, y, w, h) = if fits {
            (x, y, w, h)
        } else {
            (0, 0, full_w, full_h)
        };
        let mut cfa = self.pixels;
        if (x, y, w, h) != (0, 0, full_w, full_h) {
            // Rows move towards the front in order, so no row is overwritten before it is read.
            for row in 0..h {
                let from = (y + row) * full_w + x;
                cfa.copy_within(from..from + w, row * w);
            }
            cfa.truncate(w * h);
        }
        Ok(RawPhoto {
            width: u32::try_from(w)?,
            height: u32::try_from(h)?,
            cfa,
            black: self.black,
            white: self.white,
            wb: self.wb,
            xyz_to_cam: self.xyz_to_cam,
            baseline_ev: self.baseline_ev,
            orientation,
            shot,
        })
    }
}

/// The shot's EXIF values, read from the bytes of the file. Anything missing or damaged is `None`.
fn read_shot(bytes: &[u8]) -> Shot {
    let Some((t, exif)) = (|| {
        let t = Tiff::parse(bytes, 0).ok()?;
        let at = ticoraw::container::parse_metadata(bytes).ok()?.exif_ifd?;
        let exif = t.ifd(at).ok()?;
        Some((t, exif))
    })() else {
        return Shot::default();
    };
    // A rational with a zero denominator, infinity or a negative value is not a value.
    let rational = |tag| {
        let &(n, d) = t.rationals(exif.get(tag)?).ok()?.first()?;
        let v = n as f32 / d as f32;
        (d != 0 && v.is_finite() && v > 0.0).then_some(v)
    };
    let uint = |tag| first_uint(&t, &exif, tag).ok().flatten();
    // ISO is 16 bits in 0x8827; 65535 means "too high for it", and the 32-bit tags say the rest.
    let iso = [0x8827, 0x8832, 0x8831]
        .into_iter()
        .find_map(|tag| uint(tag).filter(|&v| v > 0 && v != 65535));
    let date = exif
        .get(0x9003)
        .map(|e| t.ascii(e))
        .and_then(|s| camera_time(&s));
    Shot {
        focal_mm: rational(0x920A),
        aperture: rational(0x829D),
        iso: iso.and_then(|v| u32::try_from(v).ok()),
        date,
    }
}

/// The day the photo was taken, `2025-09-03`, or `None` when the file does not say.
pub fn day_taken(path: &Path) -> Option<String> {
    use std::io::Read;
    // The date is near the start of a NEF, so most of the file need not be read.
    let read = |limit| {
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path).ok()?;
        file.take(limit).read_to_end(&mut bytes).ok()?;
        std::panic::catch_unwind(|| read_shot(&bytes).date)
            .ok()
            .flatten()
    };
    let date = read(1 << 20).or_else(|| read(u64::MAX))?;
    date.get(..10).map(str::to_owned)
}

/// `2025:09:03 14:31:42` as `2025-09-03 14:31`. `None` for any other shape, or an unset `0000`.
fn camera_time(s: &str) -> Option<String> {
    let b = s.get(..16)?.as_bytes();
    let digits = b.iter().enumerate().all(|(i, c)| match i {
        4 | 7 => *c == b':',
        10 => *c == b' ',
        13 => *c == b':',
        _ => c.is_ascii_digit(),
    });
    (digits && !s.starts_with("0000"))
        .then(|| format!("{}-{}-{} {}", &s[..4], &s[5..7], &s[8..10], &s[11..16]))
}

/// Multipliers from the camera's neutral values, which are their reciprocals.
fn wb_from_neutral(neutral: [(u32, u32); 3]) -> [f32; 3] {
    let m = neutral.map(|(num, den)| den as f32 / num as f32);
    [m[0] / m[1], 1.0, m[2] / m[1]]
}

fn rows(m: [f32; 9]) -> [[f32; 3]; 3] {
    [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]]
}
