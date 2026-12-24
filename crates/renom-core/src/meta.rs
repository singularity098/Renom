//! What a file says about itself: a photo's EXIF tags, an MP3's ID3 tags
//! (version 2, see `id3v2.rs`, and version 1), and the file's hashes.

use chrono::NaiveDateTime;
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct Meta {
    /// EXIF DateTimeOriginal: when the photo was taken.
    pub taken_original: Option<NaiveDateTime>,
    /// EXIF DateTimeDigitized.
    pub taken_digitized: Option<NaiveDateTime>,
    /// EXIF DateTime: usually when the photo was last edited.
    pub taken_modified: Option<NaiveDateTime>,
    /// Every EXIF tag, by name (`Make`, `FNumber`, `ImageWidth`…), as text.
    pub exif: BTreeMap<String, String>,
    pub id3: Option<Id3>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Id3 {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: String,
    pub comment: String,
    pub track: Option<u32>,
}

impl Id3 {
    /// These, with what they lack from `other`.
    fn or(self, other: Id3) -> Id3 {
        let text = |a: String, b: String| if a.is_empty() { b } else { a };
        Id3 {
            title: text(self.title, other.title),
            artist: text(self.artist, other.artist),
            album: text(self.album, other.album),
            year: text(self.year, other.year),
            comment: text(self.comment, other.comment),
            track: self.track.or(other.track),
        }
    }
}

impl Meta {
    /// The most recent of the three EXIF dates (by its place in the file:
    /// DateTime, else Digitized, else Original).
    pub fn taken_recent(&self) -> Option<NaiveDateTime> {
        [self.taken_original, self.taken_digitized, self.taken_modified]
            .into_iter()
            .flatten()
            .max()
    }

    pub fn exif(&self, name: &str) -> Option<&str> {
        self.exif
            .get(name)
            .or_else(|| {
                self.exif
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v)
            })
            .map(String::as_str)
    }
}

pub fn read(path: &Path) -> Meta {
    let mut meta = Meta::default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "mp3" {
        // Version 1 cuts texts at 30 characters: only for what 2 lacks.
        meta.id3 = match (crate::id3v2::read(path), read_id3v1(path)) {
            (Some(a), Some(b)) => Some(a.or(b)),
            (a, b) => a.or(b),
        };
    }
    if matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "jpe" | "tif" | "tiff" | "nef" | "cr2" | "crw" | "dng" | "arw" | "orf"
            | "rw2" | "pef" | "srw" | "heic" | "heif" | "avif" | "png" | "webp"
    ) {
        read_exif(path, &mut meta);
    }
    meta
}

fn parse_exif_date(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim().trim_matches('"');
    NaiveDateTime::parse_from_str(s, "%Y:%m:%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S"))
        .ok()
}

fn read_exif(path: &Path, meta: &mut Meta) {
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    let mut reader = std::io::BufReader::new(file);
    let Ok(data) = exif::Reader::new().read_from_container(&mut reader) else {
        return;
    };
    for field in data.fields() {
        if field.ifd_num != exif::In::PRIMARY {
            continue;
        }
        let name = field.tag.to_string();
        let value = match &field.value {
            exif::Value::Ascii(parts) => parts
                .iter()
                .map(|p| String::from_utf8_lossy(p).trim_end_matches('\0').trim().to_string())
                .collect::<Vec<_>>()
                .join(" "),
            exif::Value::Rational(v) if v.len() == 1 => trim_float(v[0].to_f64()),
            exif::Value::SRational(v) if v.len() == 1 => trim_float(v[0].to_f64()),
            _ => field.display_value().to_string(),
        };
        match field.tag {
            exif::Tag::DateTimeOriginal => meta.taken_original = parse_exif_date(&value),
            exif::Tag::DateTimeDigitized => meta.taken_digitized = parse_exif_date(&value),
            exif::Tag::DateTime => meta.taken_modified = parse_exif_date(&value),
            _ => {}
        }
        meta.exif.entry(name).or_insert(value);
    }
    let w = meta.exif("PixelXDimension").or(meta.exif("ImageWidth")).map(str::to_string);
    let h = meta.exif("PixelYDimension").or(meta.exif("ImageLength")).map(str::to_string);
    if let (Some(w), Some(h)) = (w, h) {
        meta.exif.insert("ImageResolution".into(), format!("{w}x{h}"));
        meta.exif.entry("ImageWidth".into()).or_insert(w);
        meta.exif.entry("ImageHeight".into()).or_insert(h);
    }
}

fn trim_float(v: f64) -> String {
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// ID3 version 1 (and 1.1, with the track number): the last 128 bytes.
pub fn read_id3v1(path: &Path) -> Option<Id3> {
    let mut f = std::fs::File::open(path).ok()?;
    if f.metadata().ok()?.len() < 128 {
        return None;
    }
    f.seek(SeekFrom::End(-128)).ok()?;
    let mut tag = [0u8; 128];
    f.read_exact(&mut tag).ok()?;
    parse_id3v1(&tag)
}

pub fn parse_id3v1(tag: &[u8; 128]) -> Option<Id3> {
    if &tag[..3] != b"TAG" {
        return None;
    }
    // Latin-1, padded with zeros or spaces.
    let text = |b: &[u8]| -> String {
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        b[..end].iter().map(|&c| c as char).collect::<String>().trim().to_string()
    };
    let track = (tag[125] == 0 && tag[126] != 0).then_some(u32::from(tag[126]));
    Some(Id3 {
        title: text(&tag[3..33]),
        artist: text(&tag[33..63]),
        album: text(&tag[63..93]),
        year: text(&tag[93..97]),
        comment: text(&tag[97..if track.is_some() { 125 } else { 127 }]),
        track,
    })
}

/// A file's hash as lower-case hex: `crc32`, `md5`, `sha1` or `sha256`.
pub fn hash_file(path: &Path, kind: &str) -> std::io::Result<String> {
    use sha1::Digest as _;
    let mut f = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut buf = vec![0u8; 64 * 1024];
    enum H {
        Crc(crc32fast::Hasher),
        Md5(md5::Md5),
        Sha1(sha1::Sha1),
        Sha256(sha2::Sha256),
    }
    let mut h = match kind {
        "crc32" | "crc" => H::Crc(crc32fast::Hasher::new()),
        "md5" => H::Md5(md5::Md5::new()),
        "sha1" => H::Sha1(sha1::Sha1::new()),
        "sha256" | "sha2" => H::Sha256(sha2::Sha256::new()),
        _ => return Ok(String::new()),
    };
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        match &mut h {
            H::Crc(x) => x.update(&buf[..n]),
            H::Md5(x) => x.update(&buf[..n]),
            H::Sha1(x) => x.update(&buf[..n]),
            H::Sha256(x) => x.update(&buf[..n]),
        }
    }
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    Ok(match h {
        H::Crc(x) => format!("{:08x}", x.finalize()),
        H::Md5(x) => hex(&x.finalize()),
        H::Sha1(x) => hex(&x.finalize()),
        H::Sha256(x) => hex(&x.finalize()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id3v1_with_track() {
        let mut tag = [0u8; 128];
        tag[..3].copy_from_slice(b"TAG");
        tag[3..8].copy_from_slice(b"Title");
        tag[33..39].copy_from_slice(b"Artist");
        tag[63..68].copy_from_slice(b"Album");
        tag[93..97].copy_from_slice(b"1999");
        tag[126] = 7;
        let t = parse_id3v1(&tag).unwrap();
        assert_eq!(t.title, "Title");
        assert_eq!(t.artist, "Artist");
        assert_eq!(t.album, "Album");
        assert_eq!(t.year, "1999");
        assert_eq!(t.track, Some(7));
        tag[0] = b'X';
        assert!(parse_id3v1(&tag).is_none());
    }

    #[test]
    fn id3v2_first_then_v1() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.MP3");
        let mut v1 = [0u8; 128];
        v1[..3].copy_from_slice(b"TAG");
        v1[3..33].copy_from_slice(b"A title that is cut at thirty ");
        v1[63..68].copy_from_slice(b"Album");
        v1[126] = 7;
        let title = b"\0A title that is cut at thirty characters";
        let mut v2 = b"ID3\x03\0\0\0\0\0".to_vec();
        v2.push(10 + title.len() as u8);
        v2.extend(b"TIT2\0\0\0");
        v2.extend([title.len() as u8, 0, 0]);
        v2.extend(title);
        std::fs::write(&p, [&v2[..], &[0; 500], &v1].concat()).unwrap();
        let t = read(&p).id3.unwrap();
        assert_eq!(t.title, "A title that is cut at thirty characters");
        assert_eq!((&*t.album, t.track), ("Album", Some(7)));
        std::fs::write(&p, &v2).unwrap();
        assert_eq!(read(&p).id3.unwrap().album, "");
        std::fs::write(&p, v1).unwrap();
        assert_eq!(read(&p).id3.unwrap().album, "Album");
    }

    #[test]
    fn hashes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(hash_file(&p, "crc32").unwrap(), "352441c2");
        assert_eq!(hash_file(&p, "md5").unwrap(), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hash_file(&p, "sha1").unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            hash_file(&p, "sha256").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn exif_dates() {
        let d = parse_exif_date("2008:10:22 16:46:53").unwrap();
        assert_eq!(d.to_string(), "2008-10-22 16:46:53");
    }
}
