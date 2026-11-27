// A plain file download (a TF2 archive or Momentum .bsp, a Momentum replay): checked as it arrives, moved into place only when whole.

use super::fastdl::{agent, MAX_MAP};
use sha1::{Digest, Sha1};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// What the file must be.
pub struct Expect<'a> {
    /// Its size, when the site gives one.
    pub size: Option<u64>,
    /// Its SHA-1 (lowercase hex), when the site gives one.
    pub sha1: Option<&'a str>,
    /// Its first bytes (b"VBSP" for a map).
    pub magic: &'a [u8],
}

/// Downloads `url` into dir/name (kept if already there). progress gets the
/// bytes received so far. A failure leaves nothing behind.
pub fn download(
    url: &str,
    dir: &Path,
    name: &str,
    want: &Expect,
    mut progress: impl FnMut(u64),
) -> Result<PathBuf, String> {
    let dst = dir.join(name);
    if dst.exists() {
        return Ok(dst);
    }
    let limit = want.size.unwrap_or(MAX_MAP).min(MAX_MAP);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{name}.part"));
    let res = (|| -> Result<(), String> {
        let resp = agent().get(url).call().map_err(|e| e.to_string())?;
        let mut body = resp.into_body().into_reader();
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(&part).map_err(|e| format!("can't write {}: {e}", part.display()))?,
        );
        let mut hash = Sha1::new();
        let mut total: u64 = 0;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let k = body.read(&mut buf).map_err(|e| format!("download failed: {e}"))?;
            if k == 0 {
                break;
            }
            if total == 0 && !buf[..k].starts_with(want.magic) {
                return Err("the file isn't what it should be".into());
            }
            total += k as u64;
            if total > limit {
                return Err("the file is bigger than the site said".into());
            }
            hash.update(&buf[..k]);
            out.write_all(&buf[..k]).map_err(|e| e.to_string())?;
            progress(total);
        }
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        if let Some(size) = want.size.filter(|&s| s != total) {
            return Err(format!("the file is {total} bytes, the site said {size}"));
        }
        if let Some(sha1) = want.sha1 {
            let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if got != sha1 {
                return Err("the file doesn't match the site's checksum".into());
            }
        }
        std::fs::rename(&part, &dst).map_err(|e| e.to_string())
    })();
    if let Err(err) = res {
        let _ = std::fs::remove_file(&part);
        return Err(err);
    }
    Ok(dst)
}

/// The file's size by a HEAD request: Ok(None) on 404.
pub fn head_size(url: &str) -> Result<Option<u64>, String> {
    match agent().head(url).call() {
        Ok(r) => {
            let size = r.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
            if size == 0 || size > MAX_MAP {
                return Err("the site gave no usable size for the file".into());
            }
            Ok(Some(size))
        }
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
