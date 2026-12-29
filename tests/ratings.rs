//! Star ratings in XMP sidecars: reading, writing, and keeping everything else byte for byte.

use std::fs;
use std::path::{Path, PathBuf};

use gallra::ratings::{read_rating, sidecar_path, write_rating};

fn nef_in(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

#[test]
fn sidecar_replaces_only_the_last_extension() {
    assert_eq!(
        sidecar_path(Path::new("/card/DSC.0001.NEF")),
        Path::new("/card/DSC.0001.xmp")
    );
}

#[test]
fn missing_sidecar_reads_zero_and_zero_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "DSC_0001.NEF");
    assert_eq!(read_rating(&nef).unwrap(), 0);
    write_rating(&nef, 0).unwrap();
    assert!(!sidecar_path(&nef).exists());
}

#[test]
fn reads_attribute_and_element_forms_and_clamps() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "a.NEF");
    let xmp = sidecar_path(&nef);

    fs::write(
        &xmp,
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:m='http://ns.adobe.com/xap/1.0/' m:Rating='4'/></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 4);

    fs::write(
        &xmp,
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description><xmp:Rating xmlns:xmp='http://ns.adobe.com/xap/1.0/'>2</xmp:Rating>\
         </rdf:Description></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 2);

    fs::write(
        &xmp,
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:xmp='http://ns.adobe.com/xap/1.0/' xmp:Rating='-1'/></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 0);
    fs::write(
        &xmp,
        fs::read_to_string(&xmp).unwrap().replace("'-1'", "'9'"),
    )
    .unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 5);
}

#[test]
fn ignores_ratings_that_are_not_top_level() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "b.NEF");
    // The first rating is inside a history entry under another namespace; the real one comes
    // after it. A comment and CDATA hold look-alikes too.
    fs::write(
        sidecar_path(&nef),
        "<x:xmpmeta xmlns:x='adobe:ns:meta/' xmlns:o='http://example.com/other/'>\
         <!-- xmp:Rating='5' --><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description o:Rating='5'><o:Thing xmp:Rating='5' xmlns:xmp='http://ns.adobe.com/xap/1.0/'/>\
         <![CDATA[<xmp:Rating>5</xmp:Rating>]]></rdf:Description>\
         <rdf:Description xmlns:xmp='http://ns.adobe.com/xap/1.0/' xmp:Rating='3'/></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 3);
}

#[test]
fn creates_a_minimal_sidecar_and_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "DSC.0001.NEF");
    write_rating(&nef, 3).unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 3);
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, vec!["DSC.0001.xmp".to_string()]);
}

#[test]
fn update_changes_only_the_rating_value() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "c.NEF");
    let original = "\u{feff}<?xml version=\"1.0\"?>\r\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" xmlns:u=\"http://example.com/u/\">\r\n\
        <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\r\n\
        <rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"  xmp:Rating = \"1\" u:keep='x'>\r\n\
        <xmpMM:History xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\"><rdf:Seq><rdf:li xmlns:stEvt=\"http://ns.adobe.com/xap/1.0/sType/ResourceEvent#\" stEvt:action=\"saved\"><stEvt:Rating>1</stEvt:Rating></rdf:li></rdf:Seq></xmpMM:History>\r\n\
        </rdf:Description>\r\n</rdf:RDF>\r\n</x:xmpmeta>\r\n";
    let xmp = sidecar_path(&nef);
    fs::write(&xmp, original).unwrap();

    write_rating(&nef, 4).unwrap();
    let expected = original.replace("xmp:Rating = \"1\"", "xmp:Rating = \"4\"");
    assert_eq!(fs::read(&xmp).unwrap(), expected.as_bytes());
    assert_eq!(read_rating(&nef).unwrap(), 4);
}

#[test]
fn adds_a_declaration_when_the_xmp_prefix_is_bound_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "d.NEF");
    let xmp = sidecar_path(&nef);
    let original = "<x:xmpmeta xmlns:x='adobe:ns:meta/' xmlns:xmp='http://example.com/mine/'>\
        <rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
        <rdf:Description xmp:mine='keep'/></rdf:RDF></x:xmpmeta>";
    fs::write(&xmp, original).unwrap();

    write_rating(&nef, 5).unwrap();
    let written = fs::read_to_string(&xmp).unwrap();
    assert!(written.contains("xmp:mine='keep'"));
    assert_eq!(read_rating(&nef).unwrap(), 5);
}

#[test]
fn refuses_over_five_and_unparseable_sidecars_stay_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "e.NEF");
    let xmp = sidecar_path(&nef);

    assert!(write_rating(&nef, 6).is_err());

    let broken = "<x:xmpmeta><rdf:RDF><rdf:Description></rdf:RDF>";
    fs::write(&xmp, broken).unwrap();
    assert!(read_rating(&nef).is_err());
    assert!(write_rating(&nef, 2).is_err());
    assert_eq!(fs::read_to_string(&xmp).unwrap(), broken);
}

#[test]
fn updates_element_forms_and_every_top_level_copy() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "f.NEF");
    let xmp = sidecar_path(&nef);
    fs::write(
        &xmp,
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:p='http://ns.adobe.com/xap/1.0/'><p:Rating>2</p:Rating>\
         <p:Thing><p:Rating>7</p:Rating></p:Thing></rdf:Description>\
         <rdf:Description xmlns:p='http://ns.adobe.com/xap/1.0/' p:Rating='0'/></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 2);

    write_rating(&nef, 5).unwrap();
    let written = fs::read_to_string(&xmp).unwrap();
    assert_eq!(
        written,
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:p='http://ns.adobe.com/xap/1.0/'><p:Rating>5</p:Rating>\
         <p:Thing><p:Rating>7</p:Rating></p:Thing></rdf:Description>\
         <rdf:Description xmlns:p='http://ns.adobe.com/xap/1.0/' p:Rating='5'/></rdf:RDF></x:xmpmeta>"
    );
    assert_eq!(read_rating(&nef).unwrap(), 5);

    fs::write(
        &xmp,
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:xmp='http://ns.adobe.com/xap/1.0/'><xmp:Rating/></rdf:Description></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    write_rating(&nef, 1).unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 1);
    assert!(
        fs::read_to_string(&xmp)
            .unwrap()
            .contains("<xmp:Rating>1</xmp:Rating>")
    );
}

#[test]
fn bom_sidecar_survives_every_edit_kind() {
    const NS: &str = "http://ns.adobe.com/xap/1.0/";
    // (before, stars, after): attribute, element, empty element, and a rating added.
    let cases = [
        (
            format!("<rdf:Description xmlns:xmp='{NS}' xmp:Rating='1'/>"),
            4,
            format!("<rdf:Description xmlns:xmp='{NS}' xmp:Rating='4'/>"),
        ),
        (
            format!(
                "<rdf:Description xmlns:xmp='{NS}'><xmp:Rating>2</xmp:Rating></rdf:Description>"
            ),
            5,
            format!(
                "<rdf:Description xmlns:xmp='{NS}'><xmp:Rating>5</xmp:Rating></rdf:Description>"
            ),
        ),
        (
            format!("<rdf:Description xmlns:xmp='{NS}'><xmp:Rating/></rdf:Description>"),
            1,
            format!(
                "<rdf:Description xmlns:xmp='{NS}'><xmp:Rating>1</xmp:Rating></rdf:Description>"
            ),
        ),
        (
            "<rdf:Description rdf:about=''/>".to_string(),
            3,
            format!("<rdf:Description xmlns:xmp=\"{NS}\" xmp:Rating=\"3\" rdf:about=''/>"),
        ),
    ];
    for (i, (before, stars, after)) in cases.into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let nef = nef_in(dir.path(), "bom.NEF");
        let xmp = sidecar_path(&nef);
        let head = "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>";
        let tail = "</rdf:RDF></x:xmpmeta>";
        fs::write(&xmp, format!("\u{feff}{head}{before}{tail}")).unwrap();

        write_rating(&nef, stars).unwrap_or_else(|e| panic!("case {i}: {e}"));
        assert_eq!(
            fs::read(&xmp).unwrap(),
            format!("\u{feff}{head}{after}{tail}").as_bytes(),
            "case {i}"
        );
        assert_eq!(read_rating(&nef).unwrap(), stars, "case {i}");
    }
}

/// A TIFF with one IFD0 entry `(tag, type, count, value)`, then `data` at offset 26.
/// The IFD sits at `ifd`, so a test can point it anywhere.
fn build(be: bool, ifd: u32, entry: (u16, u16, u32, u32), data: &[u8]) -> Vec<u8> {
    let u16b = |v: u16| if be { v.to_be_bytes() } else { v.to_le_bytes() };
    let u32b = |v: u32| if be { v.to_be_bytes() } else { v.to_le_bytes() };
    let mut out = if be { b"MM".to_vec() } else { b"II".to_vec() };
    out.extend(u16b(42));
    out.extend(u32b(ifd));
    out.extend(u16b(1));
    let (tag, typ, count, value) = entry;
    out.extend(u16b(tag));
    out.extend(u16b(typ));
    out.extend(u32b(count));
    out.extend(u32b(value));
    out.extend(u32b(0));
    out.extend_from_slice(data);
    out
}

/// A NEF whose IFD0 tag 700 holds `packet`, stored after the IFD at offset 26.
fn camera(be: bool, packet: &[u8]) -> Vec<u8> {
    build(be, 8, (700, 1, packet.len() as u32, 26), packet)
}

fn packet(stars: &str) -> Vec<u8> {
    format!(
        "<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d'?><x:xmpmeta xmlns:x='adobe:ns:meta/'>\
         <rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:xmp='http://ns.adobe.com/xap/1.0/' xmp:Rating='{stars}'/>\
         </rdf:RDF></x:xmpmeta><?xpacket end='w'?>"
    )
    .into_bytes()
}

fn sidecar_with(stars: &str) -> String {
    format!(
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description xmlns:xmp='http://ns.adobe.com/xap/1.0/' xmp:Rating='{stars}'/></rdf:RDF></x:xmpmeta>"
    )
}

#[test]
fn camera_stars_are_read_in_both_byte_orders() {
    for be in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let nef = nef_in(dir.path(), "cam.NEF");
        fs::write(&nef, camera(be, &packet("4"))).unwrap();
        assert_eq!(read_rating(&nef).unwrap(), 4, "be {be}");
    }
}

#[test]
fn sidecar_rating_wins_over_camera_including_zero_and_minus_one() {
    for (side, want) in [("2", 2), ("0", 0), ("-1", 0)] {
        let dir = tempfile::tempdir().unwrap();
        let nef = nef_in(dir.path(), "win.NEF");
        fs::write(&nef, camera(false, &packet("5"))).unwrap();
        fs::write(sidecar_path(&nef), sidecar_with(side)).unwrap();
        assert_eq!(read_rating(&nef).unwrap(), want, "sidecar {side}");
    }
}

#[test]
fn sidecar_without_rating_falls_back_to_camera() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "fall.NEF");
    fs::write(&nef, camera(true, &packet("3"))).unwrap();
    fs::write(
        sidecar_path(&nef),
        "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
         <rdf:Description rdf:about=''/></rdf:RDF></x:xmpmeta>",
    )
    .unwrap();
    assert_eq!(read_rating(&nef).unwrap(), 3);
}

#[test]
fn writing_zero_over_camera_stars_reads_back_zero_and_leaves_nef_alone() {
    for be in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let nef = nef_in(dir.path(), "zero.NEF");
        let bytes = camera(be, &packet("5"));
        fs::write(&nef, &bytes).unwrap();
        assert_eq!(read_rating(&nef).unwrap(), 5);

        write_rating(&nef, 0).unwrap();
        assert!(sidecar_path(&nef).exists());
        assert_eq!(read_rating(&nef).unwrap(), 0, "be {be}");
        assert_eq!(fs::read(&nef).unwrap(), bytes, "be {be}");

        write_rating(&nef, 2).unwrap();
        assert_eq!(read_rating(&nef).unwrap(), 2);
    }
}

#[test]
fn no_tag_or_not_a_tiff_reads_zero() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "none.NEF");
    for bytes in [
        build(false, 8, (701, 1, 4, 26), b"abcd"),
        b"not a tiff at all".to_vec(),
        Vec::new(),
    ] {
        fs::write(&nef, bytes).unwrap();
        assert_eq!(read_rating(&nef).unwrap(), 0);
    }
}

#[test]
fn truncated_nef_reads_zero_at_every_length() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "cut.NEF");
    for be in [false, true] {
        let full = camera(be, &packet("5"));
        for len in 0..full.len() {
            fs::write(&nef, &full[..len]).unwrap();
            assert_eq!(read_rating(&nef).unwrap(), 0, "be {be} len {len}");
        }
    }
}

#[test]
fn hostile_offsets_and_counts_read_zero_without_panic() {
    let dir = tempfile::tempdir().unwrap();
    let nef = nef_in(dir.path(), "evil.NEF");
    let p = packet("5");
    for be in [false, true] {
        let cases = [
            build(be, u32::MAX, (700, 1, p.len() as u32, 26), &p),
            build(be, 8, (700, 1, 100, u32::MAX), &p),
            build(be, 8, (700, 1, u32::MAX, 26), &p),
            build(be, 8, (700, 1, u32::MAX - 26, 26), &p),
            build(be, 8, (700, 1, 1 << 20, 26), &p),
            // An IFD0 claiming the largest entry count, with no entries after it.
            {
                let mut c = build(be, 8, (700, 1, 1, 26), &p);
                c.truncate(10);
                c[8..10].copy_from_slice(&[0xff, 0xff]);
                c
            },
        ];
        for bytes in cases {
            fs::write(&nef, bytes).unwrap();
            assert_eq!(read_rating(&nef).unwrap(), 0, "be {be}");
        }
    }
}
