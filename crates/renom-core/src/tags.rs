//! Add (7)'s tags: values from the file put into the prefix, insert or
//! suffix.
//!
//! * `%ma` `%mo` `%a` `%e` `%f` `%xb` `%c`: the camera's make and model, the
//!   aperture, exposure, focal length, exposure bias and comments (EXIF);
//! * `%r` `%l` `%t` `%k`: an MP3's artist, album, title and track (ID3, version 1 or 2);
//! * `%z`: the size in bytes;
//! * `<removed>`: what Remove (5) took out; `<clip>`: the clipboard;
//! * `<(hash:md5)>` (crc32, md5, sha1, sha256), `<(exif:Model)>` (any EXIF
//!   tag), `<(id3:artist)>` (title, artist, album, year, comment, track),
//!   `<(size)>`; `$` before the name writes a date as Auto Date (8) does,
//!   `#` keeps only the number. Text beside the tag inside the `<…>` is
//!   left out when the tag is empty: `<(exif:Make) - >`.

use crate::files::FileInfo;
use crate::rules::{AutoDateRule, Env};

pub fn expand(text: &str, file: &FileInfo, removed: &str, env: &Env, date: &AutoDateRule) -> String {
    if !text.contains('%') && !text.contains('<') {
        return text.to_string();
    }
    // What a tag stands for is put in as it is: no tags are looked for in
    // it. `<removed>` and `<clip>` may stand inside a group, so they hold
    // their places until the end (a NUL can't be in a name).
    let text = text.replace('\0', "").replace("<removed>", "\0r").replace("<clip>", "\0c");
    let text = expand_groups(&text, file, date);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(i) = rest.find('\0') {
        out.push_str(&rest[..i]);
        out.push_str(if rest[i + 1..].starts_with('r') { removed } else { &env.clipboard });
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// `<…(tag)…>` groups.
fn expand_groups(text: &str, file: &FileInfo, date: &AutoDateRule) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>').map(|c| open + c) else {
            break;
        };
        let inner = &rest[open + 1..close];
        out.push_str(&expand_percent(&rest[..open], file));
        if inner.contains('(') && inner.contains(')') {
            out.push_str(&expand_group(inner, file, date));
        } else {
            out.push_str(&expand_percent(&rest[open..=close], file));
        }
        rest = &rest[close + 1..];
    }
    out.push_str(&expand_percent(rest, file));
    out
}

fn expand_group(inner: &str, file: &FileInfo, date: &AutoDateRule) -> String {
    let mut out = String::new();
    let mut rest = inner;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')').map(|c| open + c) else {
            break;
        };
        out.push_str(&expand_percent(&rest[..open], file));
        let value = tag_value(&rest[open + 1..close], file, date).replace('\0', "");
        if value.is_empty() {
            return String::new();
        }
        out.push_str(&value);
        rest = &rest[close + 1..];
    }
    out.push_str(&expand_percent(rest, file));
    out
}

/// One tag's value ("" when the file has none).
pub fn tag_value(tag: &str, file: &FileInfo, date: &AutoDateRule) -> String {
    let tag = tag.trim();
    let (fmt, name) = match tag.chars().next() {
        Some('$') => ('$', &tag[1..]),
        Some('#') => ('#', &tag[1..]),
        _ => (' ', tag),
    };
    let (group, key) = name.split_once(':').unwrap_or(("", name));
    let raw = match group.to_ascii_lowercase().as_str() {
        "hash" => file.hash(key),
        "exif" => file.meta().exif(key).unwrap_or("").to_string(),
        "id3" | "" => id3_value(file, key),
        _ => String::new(),
    };
    match fmt {
        '$' => chrono::NaiveDateTime::parse_from_str(raw.trim(), "%Y:%m:%d %H:%M:%S")
            .or_else(|_| chrono::NaiveDateTime::parse_from_str(raw.trim(), "%Y-%m-%d %H:%M:%S"))
            .map(|d| crate::rules::write_date(&d, date))
            .unwrap_or_default(),
        '#' => raw
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect(),
        _ => raw,
    }
}

fn id3_value(file: &FileInfo, key: &str) -> String {
    let key = key.to_ascii_lowercase();
    if key == "size" {
        return if file.is_dir { String::new() } else { file.size.to_string() };
    }
    let Some(t) = &file.meta().id3 else {
        return String::new();
    };
    match key.as_str() {
        "title" => t.title.clone(),
        "artist" => t.artist.clone(),
        "album" => t.album.clone(),
        "year" => t.year.clone(),
        "comment" => t.comment.clone(),
        "track" => t.track.map(|n| n.to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

fn expand_percent(text: &str, file: &FileInfo) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let exif = |k: &str| file.meta().exif(k).unwrap_or("").to_string();
    let id3 = |k: &str| id3_value(file, k);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let (value, used) = if after.starts_with("xb") {
            (exif("ExposureBiasValue"), 2)
        } else if after.starts_with("ma") {
            (exif("Make"), 2)
        } else if after.starts_with("mo") {
            (exif("Model"), 2)
        } else {
            match after.chars().next() {
                Some('a') => (exif("FNumber"), 1),
                Some('c') => {
                    let c = exif("UserComment");
                    (if c.is_empty() { exif("ImageDescription") } else { c }, 1)
                }
                Some('e') => (exif("ExposureTime"), 1),
                Some('f') => (exif("FocalLength"), 1),
                Some('r') => (id3("artist"), 1),
                Some('l') => (id3("album"), 1),
                Some('t') => (id3("title"), 1),
                Some('k') => (id3("track"), 1),
                Some('z') => (id3("size"), 1),
                _ => ("%".to_string(), 0),
            }
        };
        out.push_str(&value.replace('\0', ""));
        rest = &after[used..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_in_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("song.mp3");
        let mut data = vec![0u8; 10];
        let mut tag = [0u8; 128];
        tag[..3].copy_from_slice(b"TAG");
        tag[3..7].copy_from_slice(b"Song");
        tag[33..37].copy_from_slice(b"Band");
        tag[126] = 3;
        data.extend_from_slice(&tag);
        std::fs::write(&p, &data).unwrap();
        let f = FileInfo::read(&p, dir.path()).unwrap();
        let d = AutoDateRule::default();
        let env = Env::default();
        assert_eq!(expand("%r - %k - %t (%z) 100%", &f, "", &env, &d), "Band - 3 - Song (138) 100%");
        assert_eq!(expand("<(id3:album) - >x", &f, "", &env, &d), "x");
        assert_eq!(expand("<(id3:artist) - >x", &f, "", &env, &d), "Band - x");
        assert_eq!(expand("<(hash:crc32)>", &f, "", &env, &d).len(), 8);
        assert_eq!(expand("<b> <removed>", &f, "cut", &env, &d), "<b> cut");
        assert_eq!(expand("[%ma]", &f, "", &env, &d), "[]");
        // What a tag stands for isn't read for tags again.
        let clip = Env { clipboard: "%z <removed>".into() };
        assert_eq!(expand("<removed> %k <clip>", &f, "50%zoom", &clip, &d), "50%zoom 3 %z <removed>");
        assert_eq!(expand("<(id3:artist) <removed>>", &f, "cut", &env, &d), "Band cut");
        assert_eq!(expand("<b %k", &f, "", &env, &d), "<b 3");
    }
}
