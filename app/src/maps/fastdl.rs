// Missing maps from fastdl.me (2026-11-13). Local only.
//
// fastdl.me is one person's site that collects CS:S maps and allows scraping.
// To go easy on it: its map list is cached for a day (data/fastdl/), maps are
// downloaded one at a time and only when the user clicks Download, and requests
// carry a generic User-Agent and nothing about the user.
//
// A map is downloaded as <map>.bsp.bz2, unpacked while it arrives, checked
// against the SHA-1 and size in the list, and only then moved into
// css/cstrike/maps (never the real CS:S install). Nothing half-written stays.
//
// fastdl.me keeps one version per map name, so a run recorded on another
// version of the map can be slightly off.

use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Sent with every request (fastdl.me and SourceJump): generic, nothing about the user.
pub const USER_AGENT: &str = "Mozilla/5.0 (compatible; map-download/0.1)";
const SITE: &str = "https://main.fastdl.me";
/// The bhop/surf/kz/trikz/xc list (about 1.1 MB) first, the full list (5.5 MB)
/// only for a map that isn't in it.
const LISTS: [&str; 2] = ["69.html.csv", "maps_index.html.csv"];
const FRESH: Duration = Duration::from_secs(24 * 3600);
/// No real CS:S map comes near this; a bigger download is refused.
pub(super) const MAX_MAP: u64 = 1 << 30;

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(1800)))
        .build()
        .into()
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,  // as fastdl.me spells it
    pub sha1: String,  // of the unpacked .bsp, lowercase hex
    pub size: u64,     // unpacked
    pub size_bz2: u64, // download
}

struct List {
    loaded: SystemTime,
    by_name: HashMap<String, Entry>,
}

static LISTS_MEM: Mutex<[Option<List>; 2]> = Mutex::new([None, None]);

/// A map name as a file name: letters, digits, _ - . only, nothing that could
/// leave the maps folder.
pub fn valid_name(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 96
        && !m.starts_with('.')
        && m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn cache_dir(lab: &Path) -> PathBuf {
    lab.join("data").join("fastdl")
}

fn parse(text: &str) -> HashMap<String, Entry> {
    let mut m = HashMap::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.trim_end_matches('\r').splitn(5, ',').collect();
        if f.len() < 4 {
            continue;
        }
        let (name, sha1) = (f[0].trim(), f[1].trim().to_ascii_lowercase());
        if !valid_name(name) || sha1.len() != 40 || !sha1.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let (Ok(size), Ok(size_bz2)) = (f[2].trim().parse(), f[3].trim().parse()) else { continue };
        m.insert(name.to_ascii_lowercase(), Entry { name: name.to_string(), sha1, size, size_bz2 });
    }
    m
}

fn age(p: &Path) -> Option<Duration> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().map(|t| t.elapsed().unwrap_or_default())
}

/// The list's file, fetched again only when the cached copy is a day old. If
/// fastdl.me can't be reached, an older copy still serves.
fn list_text(lab: &Path, file: &str) -> Result<String, String> {
    let dir = cache_dir(lab);
    let path = dir.join(file);
    if age(&path).is_some_and(|a| a < FRESH) {
        if let Ok(t) = std::fs::read_to_string(&path) {
            return Ok(t);
        }
    }
    let fetched = (|| -> Result<String, String> {
        let mut r = agent().get(format!("{SITE}/{file}")).call().map_err(|e| e.to_string())?;
        let t = r.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| e.to_string())?;
        if !t.starts_with("mapname,") {
            return Err("the map list looks wrong".into());
        }
        let _ = std::fs::create_dir_all(&dir);
        let part = dir.join(format!("{file}.part"));
        if std::fs::write(&part, &t).is_ok() {
            let _ = std::fs::rename(&part, &path);
        }
        Ok(t)
    })();
    match fetched {
        Ok(t) => Ok(t),
        Err(e) => std::fs::read_to_string(&path).map_err(|_| e),
    }
}

/// The map in fastdl.me's lists: Ok(None) when it isn't there.
pub fn lookup(lab: &Path, map: &str) -> Result<Option<Entry>, String> {
    let key = map.to_ascii_lowercase();
    let mut mem = LISTS_MEM.lock().unwrap_or_else(|e| e.into_inner());
    for (k, file) in LISTS.iter().enumerate() {
        let stale = mem[k].as_ref().is_none_or(|l| l.loaded.elapsed().unwrap_or_default() >= FRESH);
        if stale {
            let text = list_text(lab, file)?;
            mem[k] = Some(List { loaded: SystemTime::now(), by_name: parse(&text) });
        }
        if let Some(e) = mem[k].as_ref().and_then(|l| l.by_name.get(&key)) {
            return Ok(Some(e.clone()));
        }
    }
    Ok(None)
}

/// Counts what comes off the network (the compressed bytes), for progress.
struct Counting<R, F: FnMut(u64)> {
    inner: R,
    n: u64,
    f: F,
}
impl<R: Read, F: FnMut(u64)> Read for Counting<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.n += k as u64;
        (self.f)(self.n);
        Ok(k)
    }
}

/// Downloads `map` into maps_dir/<map>.bsp. progress gets the compressed
/// bytes received so far. Returns the file; a failure leaves nothing behind.
pub fn download(maps_dir: &Path, map: &str, e: &Entry, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    if !valid_name(map) || !valid_name(&e.name) {
        return Err("not a valid map name".into());
    }
    if e.size > MAX_MAP {
        return Err("the listed file is too big to be a map".into());
    }
    let dst = maps_dir.join(format!("{map}.bsp"));
    if dst.exists() {
        return Ok(dst);
    }
    std::fs::create_dir_all(maps_dir).map_err(|e| e.to_string())?;
    let part = maps_dir.join(format!("{map}.bsp.part"));
    let res = (|| -> Result<(), String> {
        let resp = agent().get(format!("{SITE}/maps/{}.bsp.bz2", e.name)).call().map_err(|e| e.to_string())?;
        let body = resp.into_body().into_reader();
        let mut unbz = bzip2::read::MultiBzDecoder::new(Counting { inner: body, n: 0, f: progress });
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(&part).map_err(|e| format!("can't write {}: {e}", part.display()))?,
        );
        let mut hash = Sha1::new();
        let mut total: u64 = 0;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let k = unbz.read(&mut buf).map_err(|e| format!("download or unpacking failed: {e}"))?;
            if k == 0 {
                break;
            }
            total += k as u64;
            if total > e.size {
                return Err("the file is bigger than fastdl.me's list says".into());
            }
            hash.update(&buf[..k]);
            out.write_all(&buf[..k]).map_err(|e| e.to_string())?;
        }
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        if total != e.size {
            return Err(format!("the file is {total} bytes, the list says {}", e.size));
        }
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != e.sha1 {
            return Err("the file doesn't match fastdl.me's checksum".into());
        }
        std::fs::rename(&part, &dst).map_err(|e| e.to_string())
    })();
    if let Err(err) = res {
        let _ = std::fs::remove_file(&part);
        return Err(err);
    }
    Ok(dst)
}

pub fn fmt_size(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} KB", (b / 1e3).max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Talks to fastdl.me, so only on request: cargo test -- --ignored
    #[test]
    #[ignore]
    fn bad_checksum_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("maps-test-{}", std::process::id()));
        let e = Entry { name: "bhop_surge".into(), sha1: "0".repeat(40), size: 5657632, size_bz2: 145026 };
        let r = download(&dir, "bhop_surge", &e, |_| {});
        assert!(r.unwrap_err().contains("checksum"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir(&dir);
        assert!(download(&dir, "../x", &e, |_| {}).is_err());
    }

    /// A map outside the bhop/surf list comes from the full list (cached in data/fastdl/).
    #[test]
    #[ignore]
    fn full_list_fallback() {
        let lab = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let e = lookup(&lab, "de_dust2").unwrap().expect("de_dust2 in the full list");
        eprintln!("{e:?}");
        assert!(lookup(&lab, "no_such_map_xyz").unwrap().is_none());
    }
}
