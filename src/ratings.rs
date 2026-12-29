//! Star ratings in XMP sidecar files, as `xmp:Rating` in the namespace
//! `http://ns.adobe.com/xap/1.0/`. The sidecar of `DSC_0001.NEF` is `DSC_0001.xmp`.
//! Stars set on the camera live in the NEF's XMP packet (IFD0 tag 700) and are read from there
//! when the sidecar has no rating. The NEF itself is never changed.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use quick_xml::NsReader;
use quick_xml::events::Event;
use quick_xml::name::{Namespace, QName, ResolveResult};

const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const MINIMAL: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
<rdf:Description rdf:about=\"\"/>\n\
</rdf:RDF>\n\
</x:xmpmeta>\n";

pub fn sidecar_path(nef: &Path) -> PathBuf {
    nef.with_extension("xmp")
}

/// The stars of `nef`, 0 to 5. A sidecar with a rating decides, 0 and Adobe's -1 included. Without
/// one, the stars the camera wrote into the NEF count. A value above 5 reads as 5. A sidecar that
/// is not well-formed XML is an error; a NEF that is missing, damaged or has no rating is 0.
///
/// Programs write the rating as an attribute of `rdf:Description` or as a child element, and
/// may bind any prefix to the namespace. All of these are read, in the sidecar and the NEF.
pub fn read_rating(nef: &Path) -> anyhow::Result<u8> {
    let bytes = match fs::read(sidecar_path(nef)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(camera_rating(nef)),
        Err(e) => return Err(e.into()),
    };
    Ok(match scan(&bytes)?.hits.first() {
        Some(hit) => hit.stars(&bytes),
        None => camera_rating(nef),
    })
}

/// The stars the camera wrote into `nef`'s XMP packet, 0 when there are none or it cannot be read.
fn camera_rating(nef: &Path) -> u8 {
    let Some(packet) = nef_packet(nef) else {
        return 0;
    };
    scan(&packet)
        .ok()
        .and_then(|s| s.hits.first().map(|hit| hit.stars(&packet)))
        .unwrap_or(0)
}

/// The XMP packet in IFD0 tag 700 of a TIFF-based NEF, read by offset: the header, IFD0 and the
/// packet only, never the whole file. `None` for anything that is not a well-formed read.
fn nef_packet(nef: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(nef).ok()?;
    let mut head = [0u8; 8];
    file.read_exact(&mut head).ok()?;
    let be = match &head[..2] {
        b"II" => false,
        b"MM" => true,
        _ => return None,
    };
    let u16_of = |b: [u8; 2]| {
        if be {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        }
    };
    let u32_of = |b: [u8; 4]| {
        if be {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        }
    };
    if u16_of([head[2], head[3]]) != 42 {
        return None;
    }
    file.seek(SeekFrom::Start(u64::from(u32_of([
        head[4], head[5], head[6], head[7],
    ]))))
    .ok()?;
    let mut count = [0u8; 2];
    file.read_exact(&mut count).ok()?;
    // At most 65,535 entries of 12 bytes: under 1 MB.
    let mut ifd = vec![0u8; usize::from(u16_of(count)) * 12];
    file.read_exact(&mut ifd).ok()?;
    let entry = ifd
        .as_chunks::<12>()
        .0
        .iter()
        .find(|e| u16_of([e[0], e[1]]) == 700)?;
    // BYTE type (1), and the packet is always stored at an offset, never inline.
    if u16_of([entry[2], entry[3]]) != 1 {
        return None;
    }
    let len = u32_of([entry[4], entry[5], entry[6], entry[7]]);
    if len <= 4 || len > 1 << 20 {
        return None;
    }
    file.seek(SeekFrom::Start(u64::from(u32_of([
        entry[8], entry[9], entry[10], entry[11],
    ]))))
    .ok()?;
    let mut packet = vec![0u8; len as usize];
    file.read_exact(&mut packet).ok()?;
    Some(packet)
}

/// Sets the stars of `nef`. More than 5 is an error.
///
/// - An existing sidecar keeps everything except the rating's value, byte for byte.
/// - A sidecar without a rating gains one on its first `rdf:Description`.
/// - Without a sidecar, a minimal valid one is created, except that 0 stars creates nothing
///   unless the camera gave stars: then the 0 is written, so `read_rating` returns 0 again.
/// - A sidecar that cannot be parsed is an error and stays untouched.
/// - The file is written under a temporary name in the same folder and renamed into place,
///   so a crash or a pulled card never leaves half a sidecar.
/// - The NEF is only read, never written.
pub fn write_rating(nef: &Path, stars: u8) -> anyhow::Result<()> {
    anyhow::ensure!(stars <= 5, "{stars} stars is more than 5");
    let path = sidecar_path(nef);
    let old = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if stars == 0 && camera_rating(nef) == 0 {
                return Ok(());
            }
            MINIMAL.to_vec()
        }
        Err(e) => return Err(e.into()),
    };
    let new = apply(&old, edits(&old, stars)?)?;
    // A wrong offset must never reach the user's file: the result has to read back as `stars`.
    let check = scan(&new)?;
    anyhow::ensure!(
        !check.hits.is_empty() && check.hits.iter().all(|h| h.stars(&new) == stars),
        "rating would not read back as {stars}; sidecar left untouched"
    );
    write_atomic(&path, &new)
}

/// Where the rating lives in a sidecar, as byte offsets.
enum Hit {
    /// The value of an `xmp:Rating` attribute on a top-level `rdf:Description`.
    Attr(Range<usize>),
    /// The content of an `xmp:Rating` element with a start and an end tag.
    Elem(Range<usize>),
    /// An empty `xmp:Rating` element: its whole span and its raw qualified name.
    Empty(Range<usize>, String),
}

impl Hit {
    fn stars(&self, bytes: &[u8]) -> u8 {
        match self {
            Hit::Attr(r) | Hit::Elem(r) => stars_of(&bytes[r.clone()]),
            Hit::Empty(..) => 0,
        }
    }
}

/// Where a new `xmp:Rating` attribute goes: after the first top-level `rdf:Description`'s name.
struct Insert {
    at: usize,
    prefix: String,
    /// True when `prefix` is not bound yet, so the attribute must declare it.
    declare: bool,
}

struct Scan {
    hits: Vec<Hit>,
    insert: Option<Insert>,
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Rdf,
    TopDesc,
    Other,
}

fn is_ns(result: &ResolveResult, uri: &str) -> bool {
    matches!(result, ResolveResult::Bound(Namespace(ns)) if *ns == uri)
}

fn stars_of(raw: &[u8]) -> u8 {
    let s = raw.trim_ascii();
    let s = s
        .strip_prefix(b"<![CDATA[")
        .and_then(|s| s.strip_suffix(b"]]>"))
        .unwrap_or(s);
    std::str::from_utf8(s.trim_ascii())
        .ok()
        .and_then(|t| t.parse::<i64>().ok())
        .map_or(0, |n| n.clamp(0, 5) as u8)
}

/// Finds every top-level rating and the insertion point, and rejects sidecars that are not
/// well-formed. Offsets come from the reader, so nothing is re-serialised.
fn scan(bytes: &[u8]) -> anyhow::Result<Scan> {
    // quick-xml skips a byte order mark without counting it, so offsets start after it.
    let skip = if bytes.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    let mut reader = NsReader::from_reader(&bytes[skip..]);
    let mut buf = Vec::new();
    let mut open: Vec<Kind> = Vec::new();
    let mut hits = Vec::new();
    let mut insert = None;
    let mut saw_root = false;
    loop {
        let start = skip + reader.buffer_position() as usize;
        let (e, is_start) = match reader.read_event_into(&mut buf)? {
            Event::Start(e) => (e, true),
            Event::Empty(e) => (e, false),
            Event::End(_) => {
                open.pop();
                buf.clear();
                continue;
            }
            Event::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };
        let end = skip + reader.buffer_position() as usize;
        saw_root |= open.is_empty();
        let parent = open.last().copied();
        let local = e.name().local_name();
        let ns = reader.resolver_mut().resolve_element(e.name()).0;
        let top_desc = is_ns(&ns, RDF_NS)
            && local.as_ref() == "Description"
            && parent == Some(Kind::Rdf)
            && open.len() <= 2;
        let is_rating =
            is_ns(&ns, XMP_NS) && local.as_ref() == "Rating" && parent == Some(Kind::TopDesc);
        let is_rdf = is_ns(&ns, RDF_NS) && local.as_ref() == "RDF";
        let name_len = e.name().0.len();
        let tag_base = e.as_ref().as_ptr() as usize;
        let qname = e.name().0.to_string();

        let mut attr_hits = Vec::new();
        let mut insert_here = None;
        if top_desc {
            for attr in e.attributes() {
                let attr = attr?;
                let (ans, alocal) = reader.resolver_mut().resolve_attribute(attr.key);
                if is_ns(&ans, XMP_NS) && alocal.as_ref() == "Rating" {
                    let value: &str = &attr.value;
                    let at = start + 1 + (value.as_ptr() as usize - tag_base);
                    attr_hits.push(Hit::Attr(at..at + value.len()));
                }
            }
            if insert.is_none() {
                insert_here = Some(start + 1 + name_len);
            }
        }

        if is_rating {
            if is_start {
                // Consumes the element and its end tag, so the open-element stack stays right.
                let span = reader.read_to_end_into(QName(&qname), &mut buf)?;
                hits.push(Hit::Elem(
                    skip + span.start as usize..skip + span.end as usize,
                ));
            } else {
                hits.push(Hit::Empty(start..end, qname));
            }
        } else {
            hits.extend(attr_hits);
            if let Some(at) = insert_here {
                let (prefix, declare) = xmp_prefix(&mut reader);
                insert = Some(Insert {
                    at,
                    prefix,
                    declare,
                });
            }
            if is_start {
                open.push(if is_rdf {
                    Kind::Rdf
                } else if top_desc {
                    Kind::TopDesc
                } else {
                    Kind::Other
                });
            }
        }
        buf.clear();
    }
    anyhow::ensure!(open.is_empty(), "sidecar ends inside an open element");
    anyhow::ensure!(saw_root, "sidecar has no root element");
    Ok(Scan { hits, insert })
}

/// The namespace URI a prefix is bound to in the current scope, if any.
fn bound_uri(reader: &mut NsReader<&[u8]>, prefix: &str) -> Option<String> {
    let name = format!("{prefix}:x");
    match reader.resolver_mut().resolve_attribute(QName(&name)).0 {
        ResolveResult::Bound(Namespace(ns)) => Some(ns.to_string()),
        _ => None,
    }
}

/// The prefix for a new `xmp:Rating` in the current scope, and whether it must be declared.
/// Never shadows a prefix that is bound to something else, since that would change the
/// meaning of the existing content inside the element.
fn xmp_prefix(reader: &mut NsReader<&[u8]>) -> (String, bool) {
    match bound_uri(reader, "xmp") {
        Some(uri) if uri == XMP_NS => ("xmp".to_string(), false),
        None => ("xmp".to_string(), true),
        Some(_) => {
            let mut n = 1;
            loop {
                let prefix = format!("xmp{n}");
                if bound_uri(reader, &prefix).is_none() {
                    return (prefix, true);
                }
                n += 1;
            }
        }
    }
}

/// The byte edits that set every top-level rating to `stars`, or add one when there is none.
fn edits(bytes: &[u8], stars: u8) -> anyhow::Result<Vec<(Range<usize>, Vec<u8>)>> {
    let scan = scan(bytes)?;
    let digits = stars.to_string();
    let mut edits: Vec<_> = scan
        .hits
        .iter()
        .map(|hit| match hit {
            Hit::Attr(r) | Hit::Elem(r) => (r.clone(), digits.clone().into_bytes()),
            Hit::Empty(r, name) => (r.clone(), format!("<{name}>{digits}</{name}>").into_bytes()),
        })
        .collect();
    if edits.is_empty() {
        let ins = scan
            .insert
            .context("sidecar has no rdf:Description to hold the rating")?;
        let decl = if ins.declare {
            format!(" xmlns:{}=\"{XMP_NS}\"", ins.prefix)
        } else {
            String::new()
        };
        let text = format!("{decl} {}:Rating=\"{digits}\"", ins.prefix);
        edits.push((ins.at..ins.at, text.into_bytes()));
    }
    Ok(edits)
}

fn apply(bytes: &[u8], mut edits: Vec<(Range<usize>, Vec<u8>)>) -> anyhow::Result<Vec<u8>> {
    edits.sort_by_key(|(r, _)| r.start);
    let mut out = Vec::with_capacity(bytes.len() + 64);
    let mut pos = 0;
    for (r, new) in edits {
        out.extend_from_slice(bytes.get(pos..r.start).context("bad edit offset")?);
        out.extend_from_slice(&new);
        pos = r.end;
    }
    out.extend_from_slice(bytes.get(pos..).context("bad edit offset")?);
    Ok(out)
}

/// Writes `bytes` to a unique temporary name beside `path`, then renames it over `path`.
/// On any failure the temporary file is removed and `path` is left as it was.
fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().context("sidecar path has no file name")?;
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let tmp = dir.join(format!(
        ".{}.{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}
