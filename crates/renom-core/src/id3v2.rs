//! ID3 version 2 (2.2, 2.3 and 2.4): the tags at the start of an MP3. Only
//! the texts Renom has a use for are read; pictures and the rest are
//! skipped over, not loaded.

use crate::meta::Id3;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// A text longer than this is not one for a file name.
const TEXT_LIMIT: u64 = 1 << 20;

pub fn read(path: &Path) -> Option<Id3> {
    parse(BufReader::new(std::fs::File::open(path).ok()?))
}

fn parse<R: Read + Seek>(mut f: BufReader<R>) -> Option<Id3> {
    let head: [u8; 10] = take(&mut f)?;
    let (version, flags) = (head[3], head[5]);
    if &head[..3] != b"ID3" || !(2..=4).contains(&version) {
        return None;
    }
    let size = u64::from(synchsafe(&head[6..10])?);
    // (In 2.2 this flag is a compression that was never defined.)
    if version == 2 && flags & 0x40 != 0 {
        return None;
    }
    if version < 4 && flags & 0x80 != 0 {
        // Unsynchronised as a whole: the sizes count what is left without.
        let mut all = Vec::new();
        f.take(size).read_to_end(&mut all).ok()?;
        let all = resynchronise(&all);
        let size = all.len() as u64;
        return Some(frames(BufReader::new(Cursor::new(all)), size, version, flags));
    }
    Some(frames(f, size, version, flags))
}

fn frames<R: Read + Seek>(mut f: BufReader<R>, mut left: u64, version: u8, flags: u8) -> Id3 {
    let mut tag = Id3::default();
    let mut comment_is_plain = false;
    if version > 2 && flags & 0x40 != 0 {
        // The extended header: its size counts itself in 2.4 only.
        let Some(b) = take::<4, _>(&mut f) else { return tag };
        let size = match version {
            4 => synchsafe(&b).map(|n| n.saturating_sub(4)),
            _ => Some(u32::from_be_bytes(b)),
        };
        let Some(size) = size.map(u64::from).filter(|n| n + 4 <= left) else { return tag };
        if f.seek_relative(size as i64).is_err() {
            return tag;
        }
        left -= size + 4;
    }
    let head_len = if version == 2 { 6 } else { 10 };
    while left > head_len {
        let mut head = [0u8; 10];
        if f.read_exact(&mut head[..head_len as usize]).is_err() {
            break;
        }
        left -= head_len;
        let id_len = if version == 2 { 3 } else { 4 };
        if !is_id(&head[..id_len]) {
            break; // the padding
        }
        let size = match version {
            2 => u64::from(u32::from_be_bytes([0, head[3], head[4], head[5]])),
            3 => u64::from(u32::from_be_bytes([head[4], head[5], head[6], head[7]])),
            _ => size_24(&mut f, &head[4..8], left),
        };
        if size > left {
            break;
        }
        left -= size;
        let id = &head[..id_len];
        let wanted = matches!(
            id,
            b"TIT2" | b"TT2" | b"TPE1" | b"TP1" | b"TALB" | b"TAL" | b"TDRC" | b"TYER" | b"TYE" | b"TRCK" | b"TRK" | b"COMM" | b"COM"
        );
        if !wanted || size > TEXT_LIMIT {
            if f.seek_relative(size as i64).is_err() {
                break;
            }
            continue;
        }
        let mut data = vec![0u8; size as usize];
        if f.read_exact(&mut data).is_err() {
            break;
        }
        let Some(data) = unwrap(data, version, head[9], flags) else { continue };
        let Some((&encoding, data)) = data.split_first() else { continue };
        if matches!(id, b"COMM" | b"COM") {
            // A language, what the comment is for, and the comment.
            let Some(text) = data.get(3..).and_then(|d| decode(encoding, d)) else { continue };
            let (what, text) = text.split_once('\0').unwrap_or(("", &text));
            let text = clean(text.split('\0').next().unwrap_or(""));
            let plain = clean(what).is_empty();
            // iTunes keeps numbers of its own (iTunNORM…) in comments.
            let better = tag.comment.is_empty() || (plain && !comment_is_plain);
            if !text.is_empty() && better && !what.trim_start_matches('\u{feff}').starts_with("iTun") {
                tag.comment = text;
                comment_is_plain = plain;
            }
            continue;
        }
        let Some(text) = decode(encoding, data) else { continue };
        let mut values = text.split('\0').map(clean).filter(|v| !v.is_empty());
        // Several values are for 2.4; before it, the text ends at a NUL.
        let value = if version == 4 { values.collect::<Vec<_>>().join(", ") } else { values.next().unwrap_or_default() };
        let put = |field: &mut String, value: String| {
            if field.is_empty() {
                *field = value;
            }
        };
        match id {
            b"TIT2" | b"TT2" => put(&mut tag.title, value),
            b"TPE1" | b"TP1" => put(&mut tag.artist, value),
            b"TALB" | b"TAL" => put(&mut tag.album, value),
            // 3, 03 or 3/12.
            b"TRCK" | b"TRK" => tag.track = tag.track.or(value.split('/').next().and_then(|n| n.trim().parse().ok())),
            // The year of 2024-05-01T12:00, or of 20240501.
            _ => {
                let year = value.get(..4).filter(|y| y.bytes().all(|c| c.is_ascii_digit()));
                put(&mut tag.year, year.map(str::to_string).unwrap_or(value));
            }
        }
    }
    tag
}

fn take<const N: usize, R: Read>(f: &mut R) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

/// Seven bits a byte; None if the eighth is used, so it is no such number.
fn synchsafe(b: &[u8]) -> Option<u32> {
    b.iter().try_fold(0, |n, &x| (x < 0x80).then_some(n << 7 | u32::from(x)))
}

fn is_id(b: &[u8]) -> bool {
    b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// A frame's size in 2.4: synchsafe, though older iTunes wrote plain ones.
/// The one that leads to another frame, or the end, is right.
fn size_24<R: Read + Seek>(f: &mut BufReader<R>, b: &[u8], left: u64) -> u64 {
    let plain = u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let Some(safe) = synchsafe(b).map(u64::from) else { return plain };
    if safe == plain {
        return safe;
    }
    let mut leads_on = |size: u64| {
        if size + 10 >= left {
            return size <= left;
        }
        let Ok(here) = f.stream_position() else { return false };
        let next = f.seek(SeekFrom::Start(here + size)).ok().and_then(|_| take::<4, _>(f));
        f.seek(SeekFrom::Start(here)).is_ok() && next.is_some_and(|n| n == [0; 4] || is_id(&n))
    };
    if !leads_on(safe) && leads_on(plain) {
        plain
    } else {
        safe
    }
}

/// A frame's contents without what its flags add; None when it is
/// compressed or encrypted (hardly ever, for a text).
fn unwrap(data: Vec<u8>, version: u8, frame: u8, tag: u8) -> Option<Vec<u8>> {
    let (locked, group, length, unsync) = match version {
        2 => return Some(data),
        3 => (frame & 0xc0 != 0, frame & 0x20 != 0, false, false),
        _ => (frame & 0x0c != 0, frame & 0x40 != 0, frame & 0x01 != 0, (frame & 0x02) | (tag & 0x80) != 0),
    };
    if locked {
        return None;
    }
    let data = data.get(usize::from(group) + if length { 4 } else { 0 }..)?;
    Some(if unsync { resynchronise(data) } else { data.to_vec() })
}

/// Takes out the zero put after each 0xFF, to keep players from taking the
/// tag for sound.
fn resynchronise(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut after_ff = false;
    for &x in b {
        if !(after_ff && x == 0) {
            out.push(x);
        }
        after_ff = x == 0xff;
    }
    out
}

/// The text of a frame, in the encoding its first byte names.
fn decode(encoding: u8, b: &[u8]) -> Option<String> {
    let utf16 = |b: &[u8], big: bool| {
        let units = b.chunks_exact(2).map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) });
        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
    };
    Some(match encoding {
        0 => b.iter().map(|&c| c as char).collect(),
        1 => utf16(b, b.starts_with(&[0xfe, 0xff])),
        2 => utf16(b, true),
        3 => String::from_utf8_lossy(b).into_owned(),
        _ => return None,
    })
}

/// One value: without byte order marks, line breaks and spaces around it.
fn clean(s: &str) -> String {
    s.replace('\u{feff}', "").replace(|c: char| c.is_control(), " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn safe(n: usize) -> [u8; 4] {
        [21, 14, 7, 0].map(|by| (n >> by) as u8 & 0x7f)
    }

    fn frame(version: u8, id: &str, flags: u8, data: &[u8]) -> Vec<u8> {
        let n = data.len();
        let mut f = id.as_bytes().to_vec();
        match version {
            2 => f.extend(&(n as u32).to_be_bytes()[1..]),
            3 => f.extend((n as u32).to_be_bytes()),
            _ => f.extend(safe(n)),
        }
        if version > 2 {
            f.extend([0, flags]);
        }
        f.extend(data);
        f
    }

    /// A tag of these frames, padding and some sound after it.
    fn tag(version: u8, flags: u8, frames: &[Vec<u8>]) -> Vec<u8> {
        let mut body = frames.concat();
        body.extend([0; 40]);
        let mut t = vec![b'I', b'D', b'3', version, 0, flags];
        t.extend(safe(body.len()));
        t.extend(body);
        t.extend([0xff, 0xfb, 0x90, 0x64].repeat(20));
        t
    }

    fn parse(data: &[u8]) -> Option<Id3> {
        super::parse(BufReader::new(Cursor::new(data)))
    }

    fn utf16(s: &str) -> Vec<u8> {
        [vec![1, 0xff, 0xfe], s.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat()
    }

    #[test]
    fn the_three_versions() {
        let want = Id3 {
            title: "A title that is much longer than thirty characters".into(),
            artist: "Sigur Rós".into(),
            album: "日本".into(),
            year: "2024".into(),
            comment: "Good".into(),
            track: Some(103),
        };
        let title = [b"\0", want.title.as_bytes()].concat();
        let picture = vec![0xff; 70_000];
        let v2 = tag(2, 0, &[
            frame(2, "PIC", 0, &picture),
            frame(2, "TT2", 0, &title),
            frame(2, "TP1", 0, b"\0Sigur R\xf3s\0"),
            frame(2, "TAL", 0, &utf16("日本")),
            frame(2, "TYE", 0, b"\x002024"),
            frame(2, "COM", 0, b"\0eng\0Good"),
            frame(2, "TRK", 0, b"\x00103/200"),
        ]);
        assert_eq!(parse(&v2).unwrap(), want);
        let v3 = tag(3, 0, &[
            frame(3, "COMM", 0, b"\0engiTunNORM\0 00000A 00000B"),
            frame(3, "COMM", 0, b"\0engRating\0five"),
            frame(3, "COMM", 0, b"\0eng\0Good\0"),
            frame(3, "APIC", 0, &picture),
            frame(3, "TIT2", 0, &title),
            frame(3, "TPE1", 0, &utf16("Sigur Rós\0ignored")),
            frame(3, "TALB", 0, &utf16("日本\0")),
            frame(3, "TYER", 0, b"\x002024"),
            frame(3, "TRCK", 0, b"\x00103"),
        ]);
        assert_eq!(parse(&v3).unwrap(), want);
        let v4 = tag(4, 0, &[
            frame(4, "TIT2", 0, &title),
            // Unsynchronised, with its length before it.
            frame(4, "TPE1", 0x03, b"\0\0\0\x09\x03Sigur R\xc3\xb3s"),
            frame(4, "APIC", 0, &picture),
            frame(4, "TALB", 0, "\u{3}日本".as_bytes()),
            frame(4, "TDRC", 0, b"\x002024-05-01T12:00"),
            frame(4, "COMM", 0, b"\x03eng\0Good"),
            frame(4, "TRCK", 0, b"\x03103/200"),
        ]);
        assert_eq!(parse(&v4).unwrap(), want);
    }

    #[test]
    fn odd_tags() {
        // Unsynchronised as a whole: every 0xFF has a zero after it.
        let whole = frame(3, "TALB", 0, &utf16("Alb")).iter().flat_map(|&b| if b == 0xff { vec![b, 0] } else { vec![b] }).collect();
        assert_eq!(parse(&tag(3, 0x80, &[whole, frame(3, "TPE1", 0, b"\0B")])).unwrap().artist, "B");
        // An extended header, with its size counted either way.
        let t = |v, ext: &[u8]| parse(&tag(v, 0x40, &[ext.to_vec(), frame(v, "TIT2", 0, b"\0T")])).unwrap().title;
        assert_eq!(t(3, &[0, 0, 0, 6, 0, 0, 0, 0, 0, 0]), "T");
        assert_eq!(t(4, &[0, 0, 0, 6, 1, 0]), "T");
        // iTunes' plain sizes in 2.4: the frames after it are still found.
        let mut plain = b"APIC\0\0\x01\x2c\0\0".to_vec();
        plain.extend([7; 300]);
        let t = parse(&tag(4, 0, &[plain, frame(4, "TIT2", 0, b"\0T"), frame(4, "TPE1", 0, b"\x03A\0B")])).unwrap();
        assert_eq!((&*t.title, &*t.artist), ("T", "A, B"));
        // Dates, tracks and line breaks as some write them.
        let t = parse(&tag(4, 0, &[
            frame(4, "TDRC", 0, b"\x0320240501"),
            frame(4, "TRCK", 0, b"\x0303/12"),
            frame(4, "COMM", 0, b"\x03eng\0one\ntwo"),
        ]))
        .unwrap();
        assert_eq!((&*t.year, t.track, &*t.comment), ("2024", Some(3), "one two"));
        assert!(parse(b"").is_none());
        assert!(parse(&[0xff, 0xfb, 0x90, 0x64].repeat(20)).is_none());
    }

    /// Damaged tags: cut short anywhere, or with any byte changed.
    #[test]
    fn damage_does_no_harm() {
        for v in 2..=4 {
            let ids = if v == 2 { ["TT2", "TP1", "COM"] } else { ["TIT2", "TPE1", "COMM"] };
            let whole = tag(v, 0, &[
                frame(v, ids[0], 0, &utf16("Title")),
                frame(v, ids[1], 0, &[3; 200]),
                frame(v, ids[2], 0, b"\0eng\0Good"),
            ]);
            for i in 0..whole.len() {
                parse(&whole[..i]);
                for b in [0, 1, 0x40, 0x7f, 0x80, 0xc0, 0xff] {
                    let mut t = whole.clone();
                    t[i] = b;
                    parse(&t);
                }
            }
        }
    }
}
