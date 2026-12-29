use gallra::decode::{RawPhoto, open_nef};
use rawler::imgop::xyz::Illuminant;
use std::path::PathBuf;
use std::time::Instant;

fn samples() -> PathBuf {
    PathBuf::from(std::env::var_os("RAW_SAMPLES").expect("RAW_SAMPLES must name the sample folder"))
}

/// The crop as the DNG converter writes it, with the origin on an even row and column.
fn even_crop(x: usize, y: usize, w: usize, h: usize) -> (usize, usize, usize, usize) {
    let (x2, y2) = (x + x % 2, y + y % 2);
    (x2, y2, w - (x2 - x), h - (y2 - y))
}

#[test]
fn damaged_input_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty.NEF");
    std::fs::write(&empty, b"").unwrap();
    assert!(open_nef(&empty).is_err());

    // Pseudo-random bytes from a fixed LCG, so the test is repeatable.
    let mut seed: u32 = 12345;
    let noise: Vec<u8> = (0..65536)
        .map(|_| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) as u8
        })
        .collect();
    let garbage = dir.path().join("garbage.NEF");
    std::fs::write(&garbage, &noise).unwrap();
    assert!(open_nef(&garbage).is_err());
}

#[test]
#[ignore = "needs RAW_SAMPLES"]
fn truncated_and_flipped_nef_never_panic() {
    let src = std::fs::read(samples().join("z6iii_hestar.NEF")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cut.NEF");
    for cut in [src.len() / 2, src.len() - 1000, 4096] {
        std::fs::write(&path, &src[..cut]).unwrap();
        assert!(open_nef(&path).is_err(), "cut at {cut}");
    }
    // Flipped bytes may decode to garbage, but must come back as Ok or Err.
    let mut seed: u32 = 7;
    for _ in 0..20 {
        let mut bytes = src.clone();
        for _ in 0..64 {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            let at = (seed as usize >> 4) % bytes.len();
            bytes[at] ^= (seed >> 8) as u8 | 1;
        }
        std::fs::write(&path, &bytes).unwrap();
        let _ = open_nef(&path);
    }
}

#[test]
#[ignore = "needs RAW_SAMPLES"]
fn z6iii_high_efficiency_matches_adobe_dng() {
    let dir = samples();
    let ours: RawPhoto = open_nef(&dir.join("z6iii_hestar.NEF")).unwrap();
    let dng_path = dir.join("z6iii_hestar.dng");
    let dng = ticoraw::dng::decode_dng_cfa(&std::fs::read(&dng_path).unwrap()).unwrap();
    let meta = rawler::decode_file(&dng_path).unwrap();

    // The crop is the DNG's DefaultCrop, taken from the same file by rawler.
    let (cx, cy, cw, ch) = match &meta.crop_area {
        Some(a) => even_crop(a.p.x, a.p.y, a.d.w, a.d.h),
        None => (0, 0, dng.image.width, dng.image.height),
    };
    assert_eq!((ours.width as usize, ours.height as usize), (cw, ch));
    let mut expected = Vec::with_capacity(cw * ch);
    for row in cy..cy + ch {
        let from = row * dng.image.width + cx;
        expected.extend_from_slice(&dng.image.pixels[from..from + cw]);
    }
    assert!(ours.cfa == expected, "samples differ from the DNG");

    assert_eq!(ours.black, dng.black_level.map(f32::from));
    assert_eq!(ours.white, f32::from(dng.white_level));
    let [r, g, b, _] = meta.wb_coeffs;
    assert!(
        (ours.wb[0] - r / g).abs() < 1e-4,
        "R multiplier {} vs {}",
        ours.wb[0],
        r / g
    );
    assert!(
        (ours.wb[2] - b / g).abs() < 1e-4,
        "B multiplier {} vs {}",
        ours.wb[2],
        b / g
    );
    let adobe = &meta.color_matrix[&Illuminant::D65];
    for (i, v) in ours.xyz_to_cam.iter().flatten().enumerate() {
        assert!(
            (v - adobe[i]).abs() < 1e-4,
            "matrix entry {i}: {v} vs {}",
            adobe[i]
        );
    }
}

#[test]
#[ignore = "needs RAW_SAMPLES"]
fn lossless_zr_files_open_with_zr_conventions() {
    let dir = samples();
    for name in [
        "zr_lossless_fx.NEF",
        "zr_lossless_dx.NEF",
        "zr_lossless_16x9.NEF",
        "zr_lossless_1x1.NEF",
    ] {
        let start = Instant::now();
        let p = open_nef(&dir.join(name)).unwrap();
        eprintln!("{name}: {}x{} in {:?}", p.width, p.height, start.elapsed());
        assert_eq!(p.cfa.len(), p.width as usize * p.height as usize);
        // Same meaning as the High Efficiency path: Adobe's ZR white level and baseline.
        assert_eq!(p.white, 15892.0, "{name}");
        assert_eq!(p.baseline_ev, 0.25, "{name}");
        assert!(p.wb.iter().all(|v| v.is_finite() && *v > 0.0), "{name}");
        assert!(p.black.iter().all(|v| *v >= 0.0 && *v < 1024.0), "{name}");
    }
}

#[test]
#[ignore = "needs RAW_SAMPLES"]
fn zr_high_efficiency_files_open_with_zr_conventions() {
    let dir = samples();
    for name in [
        "zr_hestar_1.NEF",
        "zr_hestar_2.NEF",
        "zr_hestar_hlg_portrait.NEF",
    ] {
        let start = Instant::now();
        let p = open_nef(&dir.join(name)).unwrap();
        eprintln!("{name}: {}x{} in {:?}", p.width, p.height, start.elapsed());
        assert_eq!(p.cfa.len(), p.width as usize * p.height as usize);
        assert_eq!(p.white, 15892.0, "{name}");
        assert!(
            p.baseline_ev == 0.25 || p.baseline_ev == 1.25,
            "{name}: {}",
            p.baseline_ev
        );
        assert!(p.wb.iter().all(|v| v.is_finite() && *v > 0.0), "{name}");
    }
}

#[test]
#[ignore = "needs RAW_SAMPLES"]
fn shot_line_matches_exiftool_on_every_sample() {
    // exiftool: FocalLength, FNumber, ISO and DateTimeOriginal, to the minute.
    let dir = samples();
    for (name, line) in [
        (
            "z6iii_hestar.NEF",
            "36 mm   f/4   ISO 200   2026-07-18 13:36",
        ),
        ("z8_he.NEF", "24 mm   f/8   ISO 64   2023-06-02 18:53"),
        (
            "zr_hestar_1.NEF",
            "85 mm   f/1.4   ISO 64000   2025-09-03 14:31",
        ),
        (
            "zr_hestar_2.NEF",
            "70 mm   f/5.6   ISO 100   2025-09-03 14:56",
        ),
        (
            "zr_hestar_hlg_portrait.NEF",
            "70 mm   f/2.8   ISO 800   2026-02-14 15:33",
        ),
        (
            "zr_lossless_16x9.NEF",
            "28 mm   f/7.1   ISO 400   2026-06-12 19:36",
        ),
        (
            "zr_lossless_1x1.NEF",
            "28 mm   f/7.1   ISO 400   2026-06-12 19:33",
        ),
        (
            "zr_lossless_dx.NEF",
            "28 mm   f/7.1   ISO 400   2026-05-31 14:21",
        ),
        (
            "zr_lossless_fx.NEF",
            "28 mm   f/7.1   ISO 400   2026-05-31 14:21",
        ),
    ] {
        let p = open_nef(&dir.join(name)).unwrap();
        assert_eq!(p.shot.to_string(), line, "{name}");
    }
}

/// Position of the 12-byte entry `tag` in the IFD at `ifd`. The samples are little-endian.
fn entry(bytes: &[u8], ifd: usize, tag: u16) -> usize {
    let n = usize::from(u16::from_le_bytes([bytes[ifd], bytes[ifd + 1]]));
    (0..n)
        .map(|i| ifd + 2 + 12 * i)
        .find(|&p| u16::from_le_bytes([bytes[p], bytes[p + 1]]) == tag)
        .expect("tag in the sample")
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

#[test]
#[ignore = "needs RAW_SAMPLES"]
fn missing_or_zero_shot_values_leave_the_rest_and_the_photo_readable() {
    let dir = tempfile::tempdir().unwrap();
    let original = std::fs::read(samples().join("zr_lossless_fx.NEF")).unwrap();
    let exif = u32_at(
        &original,
        entry(&original, u32_at(&original, 4), 0x8769) + 8,
    );

    // A zero denominator in FocalLength and a zero numerator in FNumber.
    let mut zero = original.clone();
    let focal = u32_at(&zero, entry(&zero, exif, 0x920A) + 8);
    zero[focal + 4..focal + 8].fill(0);
    let fnumber = u32_at(&zero, entry(&zero, exif, 0x829D) + 8);
    zero[fnumber..fnumber + 4].fill(0);
    let path = dir.path().join("zero.NEF");
    std::fs::write(&path, &zero).unwrap();
    let p = open_nef(&path).unwrap();
    assert_eq!(p.shot.focal_mm, None);
    assert_eq!(p.shot.aperture, None);
    assert_eq!(p.shot.iso, Some(400));
    assert_eq!(p.shot.to_string(), "ISO 400   2026-05-31 14:21");

    // A date that is not a date: the rest of the line stays.
    let mut junk = original.clone();
    let date = u32_at(&junk, entry(&junk, exif, 0x9003) + 8);
    junk[date..date + 19].copy_from_slice(b"camera said hello!!");
    let path = dir.path().join("junk.NEF");
    std::fs::write(&path, &junk).unwrap();
    let p = open_nef(&path).unwrap();
    assert_eq!(p.shot.date, None);
    assert_eq!(p.shot.to_string(), "28 mm   f/7.1   ISO 400");
}
