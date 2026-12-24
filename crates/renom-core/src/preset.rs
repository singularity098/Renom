//! Presets (saved sets of rules): the rules saved to a JSON
//! file, with the folder they were used in.

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::rules::Rules;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Preset {
    /// What wrote it.
    pub renom: String,
    /// The folder shown when it was saved ("" for none).
    pub folder: String,
    pub rules: Rules,
}

pub fn load(path: &Path) -> anyhow::Result<Preset> {
    let data = std::fs::read(path)?;
    let v: serde_json::Value = serde_json::from_slice(&data)?;
    // Some other JSON file would pass for rules that do nothing, and put
    // those in the place of the ones set.
    let known = serde_json::to_value(Rules::default())?;
    let rules = v.get("rules").unwrap_or(&v);
    let ours = |o: &serde_json::Map<String, serde_json::Value>| {
        o.is_empty() || o.keys().any(|k| k == "pairs" || known.get(k).is_some())
    };
    if !rules.as_object().is_some_and(ours) {
        anyhow::bail!("this file holds no Renom rules");
    }
    // A file holding the rules alone is read as well.
    if v.get("rules").is_some() {
        Ok(serde_json::from_value(v)?)
    } else {
        Ok(Preset {
            rules: serde_json::from_value(v)?,
            ..Default::default()
        })
    }
}

pub fn save(path: &Path, rules: &Rules, folder: &str) -> anyhow::Result<()> {
    let p = Preset {
        renom: env!("CARGO_PKG_VERSION").into(),
        folder: folder.into(),
        rules: rules.clone(),
    };
    std::fs::write(path, serde_json::to_string_pretty(&p)? + "\n")?;
    Ok(())
}

/// Rename pairs from a text file: `old|new` or `old,new` per line.
pub fn read_pairs(path: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let data = std::fs::read(path)?;
    let text = decode_text(&data);
    Ok(parse_pairs(&text))
}

pub fn parse_pairs(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim_end_matches('\r');
            let (a, b) = l.split_once('|').or_else(|| l.split_once(','))?;
            let (a, b) = (a.trim(), b.trim());
            (!a.is_empty() && !b.is_empty()).then(|| (a.to_string(), b.to_string()))
        })
        .collect()
}

/// UTF-8, or UTF-16 with a byte-order mark, or Latin-1.
fn decode_text(data: &[u8]) -> String {
    if let Some(rest) = data.strip_prefix(&[0xFF, 0xFE]) {
        let u: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    if let Some(rest) = data.strip_prefix(&[0xFE, 0xFF]) {
        let u: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(s) => s.to_string(),
        Err(_) => data.iter().map(|&b| b as char).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs() {
        assert_eq!(
            parse_pairs("Track001.mp3|Headlong.mp3\r\nTrack002.mp3,Rushes.mp3\nbad\n"),
            [
                ("Track001.mp3".to_string(), "Headlong.mp3".to_string()),
                ("Track002.mp3".into(), "Rushes.mp3".into())
            ]
        );
        assert_eq!(decode_text(&[0xFF, 0xFE, b'a', 0, b'|', 0, b'b', 0]), "a|b");
    }

    #[test]
    fn save_and_load() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.json");
        let mut r = Rules::default();
        r.add.prefix = "x".into();
        save(&p, &r, "/tmp").unwrap();
        let back = load(&p).unwrap();
        assert_eq!(back.rules, r);
        assert_eq!(back.folder, "/tmp");
        std::fs::write(&p, r#"{"case":{"mode":"upper"}}"#).unwrap();
        assert_eq!(load(&p).unwrap().rules.case.mode, crate::rules::CaseMode::Upper);
        for other in [r#"{"name-of-app":"x","version":"1"}"#, r#"{"rules":{"semi":2}}"#, "[]", "3"] {
            std::fs::write(&p, other).unwrap();
            assert!(load(&p).is_err(), "{other}");
        }
    }
}
