//! Network folders (`smb://`, `sftp://`…), reached as KDE's Dolphin
//! reaches them: through kio-fuse, which shows KIO's network locations as
//! ordinary folders under `$XDG_RUNTIME_DIR/kio-fuse-XXXXXX/` and logs in
//! with the passwords KDE has kept. Renom then works on them as on any
//! other folder.
//!
//! kio-fuse lays a location out as `<root>/<scheme>/<authority>/<path>`
//! (`smb://nas/photos/2024` at `<root>/smb/nas/photos/2024`), so a path
//! under it gives back its address, and an address its path once kio-fuse
//! has been asked for it (D-Bus `org.kde.KIOFuse.VFS.mountUrl`, which also
//! starts kio-fuse when it isn't running).

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// True for `scheme://…` (a URL, not a path).
pub fn is_url(s: &str) -> bool {
    scheme(s).is_some()
}

/// The scheme of `scheme://…`, lower case.
pub fn scheme(s: &str) -> Option<String> {
    let (sch, _) = s.split_once("://")?;
    let mut chars = sch.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    ok.then(|| sch.to_ascii_lowercase())
}

/// A path or an address as a path: `file://` addresses decoded, network
/// ones opened through kio-fuse, `~/` expanded, anything else as it is.
pub fn resolve(s: &str) -> Result<PathBuf, String> {
    match scheme(s).as_deref() {
        None => Ok(crate::rename::expand_home(s)),
        Some("file") => {
            let rest = &s["file://".len()..];
            // file:///a/b, or file://localhost/a/b.
            let path = if rest.starts_with('/') { rest } else { rest.find('/').map_or("/", |i| &rest[i..]) };
            Ok(from_bytes(percent_decode(path.split(['?', '#']).next().unwrap_or(path))))
        }
        Some(_) => mount(s),
    }
}

/// Paths given on the command line (or by a file manager), with addresses
/// among them resolved as `resolve` does.
pub fn resolve_all(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    paths
        .iter()
        .map(|p| match p.to_str() {
            Some(s) if is_url(s) => resolve(s),
            _ => Ok(p.clone()),
        })
        .collect()
}

/// Asks kio-fuse for the folder that shows `url`.
pub fn mount(url: &str) -> Result<PathBuf, String> {
    let scheme = scheme(url).unwrap_or_default();
    let reply = (|| -> zbus::Result<String> {
        let bus = zbus::blocking::connection::Builder::session()?
            // Logging in to a server that is slow to answer, as KIO allows.
            .method_timeout(Duration::from_secs(30))
            .build()?;
        let msg = bus.call_method(
            Some("org.kde.KIOFuse"),
            "/org/kde/KIOFuse",
            Some("org.kde.KIOFuse.VFS"),
            "mountUrl",
            &(url,),
        )?;
        msg.body().deserialize::<String>()
    })();
    match reply {
        Ok(path) => {
            forget_roots();
            Ok(PathBuf::from(path))
        }
        Err(zbus::Error::MethodError(name, desc, _)) => {
            let name = name.as_str();
            let desc = desc.unwrap_or_default();
            log::info!("kio-fuse could not open {url}: {name}: {desc}");
            Err(if name.ends_with(".ServiceUnknown") || name.ends_with(".NameHasNoOwner") {
                "network folders need kio-fuse (the kio-fuse package), which isn't installed".into()
            } else if name.ends_with(".SchemeNotSupported") {
                format!("{scheme}:// addresses can't be opened (kio-fuse doesn't support them)")
            } else if name.ends_with(".NoReply") || name.ends_with(".Timeout") || name.ends_with(".TimedOut") {
                format!("{url} did not answer in time")
            } else if desc.is_empty() {
                format!("{url} can't be opened ({name})")
            } else {
                format!("{url} can't be opened: {desc}")
            })
        }
        Err(e) => {
            log::info!("kio-fuse could not open {url}: {e}");
            Err(format!("{url} can't be opened (no session bus to reach kio-fuse: {e})"))
        }
    }
}

// ------------------------------------------------------- kio-fuse paths

static ROOTS: Mutex<Option<(Instant, Vec<PathBuf>)>> = Mutex::new(None);

/// Where kio-fuse is mounted (normally one place). Read from the mount
/// table, at most every few seconds.
pub fn roots() -> Vec<PathBuf> {
    let mut cache = ROOTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((when, roots)) = &*cache {
        if when.elapsed() < Duration::from_secs(3) {
            return roots.clone();
        }
    }
    let roots = std::fs::read_to_string("/proc/self/mountinfo").map(|t| parse_mountinfo(&t)).unwrap_or_default();
    *cache = Some((Instant::now(), roots.clone()));
    roots
}

fn forget_roots() {
    *ROOTS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// kio-fuse's mount points in /proc/self/mountinfo: a FUSE file system
/// named kio-fuse, or mounted on a `kio-fuse-XXXXXX` folder.
fn parse_mountinfo(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| {
            let (left, right) = line.split_once(" - ")?;
            let point = left.split(' ').nth(4)?;
            let mut r = right.split(' ');
            let fstype = r.next()?;
            let source = r.next().unwrap_or("");
            let point = from_bytes(unescape_mountinfo(point));
            let named = point.file_name().is_some_and(|n| n.to_string_lossy().starts_with("kio-fuse-"));
            let is_kio = fstype.contains("kio-fuse") || source.contains("kio-fuse") || named;
            (fstype.starts_with("fuse") && is_kio).then_some(point)
        })
        .collect()
}

/// The mount table writes space, tab, newline and backslash as `\ooo`.
fn unescape_mountinfo(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// The kio-fuse root `path` is under, and the rest:
/// (`<root>`, [scheme, authority, path…]).
fn split(path: &Path) -> Option<(PathBuf, Vec<String>)> {
    roots().into_iter().find_map(|root| {
        let rest = path.strip_prefix(&root).ok()?;
        let parts: Vec<String> = rest
            .components()
            .map(|c| match c {
                Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Option<_>>()?;
        Some((root, parts))
    })
}

/// The kio-fuse root `path` is under, if it is.
pub fn root_of(path: &Path) -> Option<PathBuf> {
    split(path).map(|(r, _)| r)
}

/// The address a kio-fuse path shows, written to be read
/// (`smb://nas/photos/2024`); None for other paths and for kio-fuse's own
/// folders above the locations (its root, `<root>/smb`).
pub fn url_of(path: &Path) -> Option<String> {
    let (_, parts) = split(path)?;
    if parts.len() < 2 {
        return None;
    }
    Some(format!("{}://{}/{}", parts[0], parts[1], parts[2..].join("/")))
}

/// The address of a kio-fuse path, encoded to be handed to kio-fuse.
fn encoded_url_of(parts: &[String]) -> String {
    let rest: Vec<String> = parts[2..].iter().map(|p| percent_encode(p)).collect();
    format!("{}://{}/{}", parts[0], parts[1], rest.join("/"))
}

/// True for kio-fuse's own folders above the locations: its root,
/// `<root>/smb` and `<root>/smb/server`. Going up stops below them.
pub fn is_above_share(path: &Path) -> bool {
    split(path).is_some_and(|(_, parts)| parts.len() < 3)
}

/// The paths of a kio-fuse root that is gone (kio-fuse started again since,
/// in a later session, under another root), moved under the root it has
/// now. Each folder is asked for again, as kio-fuse only shows what it was
/// asked for. Returns the new root, or None when nothing needs moving.
pub fn rebase_root(old: &Path, paths: &[&Path]) -> Option<Result<PathBuf, String>> {
    if roots().iter().any(|r| r == old) {
        return None;
    }
    let mut asked = std::collections::HashSet::new();
    let mut new_root = None;
    for p in paths {
        let Ok(rest) = p.strip_prefix(old) else { continue };
        let parts: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        if parts.len() < 3 {
            continue;
        }
        // The folder the entry is in (the share itself at least).
        let dir = &parts[..(parts.len() - 1).max(3)];
        if !asked.insert(dir.to_vec()) {
            continue;
        }
        match mount(&encoded_url_of(dir)) {
            Ok(local) => {
                if let Some(root) = dir.iter().try_fold(local.as_path(), |at, _| at.parent()) {
                    new_root = Some(root.to_path_buf());
                }
            }
            Err(e) => return Some(Err(e)),
        }
    }
    new_root.map(Ok)
}

// ----------------------------------------------------- Dolphin's Places

/// A network place in Dolphin's Places panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub url: String,
}

/// Schemes kio-fuse can show as folders that are network locations (not
/// local folders, the trash, searches…).
const NETWORK: [&str; 10] = ["smb", "sftp", "fish", "ftp", "ftps", "webdav", "webdavs", "dav", "davs", "nfs"];

/// The network places in Dolphin's Places panel
/// (`~/.local/share/user-places.xbel`), those not hidden, in its order.
pub fn places() -> Vec<Place> {
    let file = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("user-places.xbel"));
    file.and_then(|f| std::fs::read_to_string(f).ok()).map(|t| parse_places(&t)).unwrap_or_default()
}

fn parse_places(xml: &str) -> Vec<Place> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<bookmark ") {
        let body = &rest[start..];
        let end = body.find("</bookmark>").map_or(body.len(), |e| e + "</bookmark>".len());
        let block = &body[..end];
        rest = &body[end..];
        let Some(href) = attribute(block, "href") else { continue };
        let url = xml_unescape(&href);
        if !scheme(&url).is_some_and(|s| NETWORK.contains(&s.as_str())) {
            continue;
        }
        if element(block, "IsHidden").is_some_and(|h| h.trim() == "true") {
            continue;
        }
        let name = element(block, "title").map(|t| xml_unescape(t.trim())).filter(|t| !t.is_empty());
        let name = name.unwrap_or_else(|| url.split("://").nth(1).unwrap_or(&url).trim_end_matches('/').to_string());
        if !out.iter().any(|p: &Place| p.url == url) {
            out.push(Place { name, url });
        }
    }
    out
}

/// An attribute of the first tag in `block`.
fn attribute(block: &str, name: &str) -> Option<String> {
    let tag = &block[..block.find('>')?];
    let at = tag.find(&format!(" {name}="))? + name.len() + 2;
    let quote = tag[at..].chars().next()?;
    let value = &tag[at + 1..];
    Some(value[..value.find(quote)?].to_string())
}

/// The text of the first `<name>…</name>` in `block`.
fn element<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&format!("</{name}>"))?;
    Some(&block[start..start + end])
}

fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';') else { break };
        let entity = &rest[1..semi];
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------ encoding

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |i: usize| b.get(i).and_then(|&c| (c as char).to_digit(16)).map(|d| d as u8);
        if b[i] == b'%' {
            if let (Some(h), Some(l)) = (hex(i + 1), hex(i + 2)) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn from_bytes(bytes: Vec<u8>) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_vec(bytes))
    }
    #[cfg(not(unix))]
    PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_paths() {
        assert!(is_url("smb://nas/photos"));
        assert!(is_url("SFTP://me@host/x"));
        assert!(!is_url("/home/me/a://b"));
        assert!(!is_url("~/x"));
        assert!(!is_url("1a://x"));
        assert_eq!(resolve("file:///home/me/a%20b%23").unwrap(), PathBuf::from("/home/me/a b#"));
        assert_eq!(resolve("file://localhost/tmp/x").unwrap(), PathBuf::from("/tmp/x"));
        assert_eq!(resolve("/tmp/x").unwrap(), PathBuf::from("/tmp/x"));
    }

    #[test]
    fn finds_kio_fuse_in_the_mount_table() {
        let t = "\
22 1 0:21 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
95 30 0:50 / /run/user/1000/kio-fuse-AbC123 rw,nosuid,nodev,relatime shared:50 - fuse.kio-fuse kio-fuse rw,user_id=1000
96 30 0:51 / /run/user/1000/doc rw - fuse.portal portal rw
97 30 0:52 / /home/me/my\\040files rw - fuse.sshfs me@host: rw
";
        assert_eq!(parse_mountinfo(t), vec![PathBuf::from("/run/user/1000/kio-fuse-AbC123")]);
        assert_eq!(unescape_mountinfo("a\\040b\\134c"), b"a b\\c".to_vec());
    }

    #[test]
    fn reads_dolphins_places() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks">
 <bookmark href="file:///home/me">
  <title>Home</title>
 </bookmark>
 <bookmark href="smb://nas.local/photos">
  <title>Photos &amp; videos</title>
  <info><metadata owner="http://www.kde.org"><ID>1/0</ID></metadata></info>
 </bookmark>
 <bookmark href="remote:/">
  <title>Network</title>
 </bookmark>
 <bookmark href="sftp://me@server/srv/media">
  <title></title>
 </bookmark>
 <bookmark href="smb://old/share">
  <title>Old</title>
  <info><metadata owner="http://www.kde.org"><IsHidden>true</IsHidden></metadata></info>
 </bookmark>
 <bookmark href="trash:/"><title>Trash</title></bookmark>
</xbel>"#;
        assert_eq!(
            parse_places(xml),
            vec![
                Place { name: "Photos & videos".into(), url: "smb://nas.local/photos".into() },
                Place { name: "me@server/srv/media".into(), url: "sftp://me@server/srv/media".into() },
            ]
        );
    }

    #[test]
    fn encodes_for_kio_fuse() {
        let parts: Vec<String> = ["smb", "nas", "photos", "a b#1", "ü"].iter().map(|s| s.to_string()).collect();
        assert_eq!(encoded_url_of(&parts), "smb://nas/photos/a%20b%231/%C3%BC");
    }
}
