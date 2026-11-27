// The game's sound files where the game keeps them: VPK archives and the zip packed into a map.

use flate2::read::DeflateDecoder;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o + 2).map(|x| u16::from_le_bytes(x.try_into().unwrap()))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()))
}

struct VpkEntry {
    archive: u16,
    offset: u32,
    length: u32,
    preload: Vec<u8>,
}

/// A VPK (version 1 or 2) directory: lower-case path -> where its bytes are.
pub struct Vpk {
    dir_path: PathBuf,
    data: Vec<u8>,
    data_start: usize,
    files: HashMap<String, VpkEntry>,
}

impl Vpk {
    pub fn open(dir_path: &Path) -> Result<Vpk, String> {
        let data = std::fs::read(dir_path).map_err(|e| format!("{}: {e}", dir_path.display()))?;
        let bad = || format!("{} isn't a VPK", dir_path.display());
        let (sig, version, tree) = (u32_at(&data, 0), u32_at(&data, 4), u32_at(&data, 8));
        if sig != Some(0x55AA1234) {
            return Err(bad());
        }
        let header = if version == Some(1) { 12 } else { 28 };
        let data_start = header + tree.ok_or_else(bad)? as usize;
        let mut o = header;
        let string = |o: &mut usize| -> Option<String> {
            let e = *o + data.get(*o..)?.iter().position(|&c| c == 0)?;
            let s: String = data[*o..e].iter().map(|&c| c as char).collect(); // latin-1
            *o = e + 1;
            Some(s)
        };
        let mut files = HashMap::new();
        'ext: loop {
            let ext = string(&mut o).ok_or_else(bad)?;
            if ext.is_empty() {
                break 'ext;
            }
            loop {
                let path = string(&mut o).ok_or_else(bad)?;
                if path.is_empty() {
                    break;
                }
                loop {
                    let name = string(&mut o).ok_or_else(bad)?;
                    if name.is_empty() {
                        break;
                    }
                    // crc u32, preload u16, archive u16, offset u32, length u32, terminator u16
                    let preload = u16_at(&data, o + 4).ok_or_else(bad)? as usize;
                    let archive = u16_at(&data, o + 6).ok_or_else(bad)?;
                    let offset = u32_at(&data, o + 8).ok_or_else(bad)?;
                    let length = u32_at(&data, o + 12).ok_or_else(bad)?;
                    o += 18;
                    let pre = data.get(o..o + preload).ok_or_else(bad)?.to_vec();
                    o += preload;
                    let dir = if path.trim().is_empty() { String::new() } else { format!("{path}/") };
                    files.insert(
                        format!("{dir}{name}.{ext}").to_lowercase(),
                        VpkEntry { archive, offset, length, preload: pre },
                    );
                }
            }
        }
        Ok(Vpk { dir_path: dir_path.to_path_buf(), data, data_start, files })
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let e = self.files.get(path)?;
        let mut out = e.preload.clone();
        if e.length == 0 {
            return Some(out);
        }
        let (o, n) = (e.offset as usize, e.length as usize);
        if e.archive == 0x7FFF {
            out.extend_from_slice(self.data.get(self.data_start + o..self.data_start + o + n)?);
            return Some(out);
        }
        let dir = self.dir_path.to_string_lossy();
        let name = format!("{}_{:03}.vpk", dir.strip_suffix("_dir.vpk")?, e.archive);
        let mut f = std::fs::File::open(name).ok()?;
        f.seek(SeekFrom::Start(o as u64)).ok()?;
        let mut buf = vec![0u8; n];
        f.read_exact(&mut buf).ok()?;
        out.extend(buf);
        Some(out)
    }
}

struct ZipEntry {
    method: u16,
    compressed: usize,
    local: usize,
}

/// The files packed into a map (BSP lump 40, a zip): lower-case name -> entry.
pub struct MapPak {
    data: Vec<u8>,
    files: HashMap<String, ZipEntry>,
}

impl MapPak {
    /// None if the map has no packed files or can't be read.
    pub fn open(bsp: &Path) -> Option<MapPak> {
        let b = std::fs::read(bsp).ok()?;
        let lump = 8 + 40 * 16;
        let (offset, length) = (u32_at(&b, lump)? as usize, u32_at(&b, lump + 4)? as usize);
        if length == 0 || length > i32::MAX as usize {
            return None;
        }
        let data = b.get(offset..offset + length)?.to_vec();
        // The end of central directory record, searched from the end (a comment may follow it).
        let eocd = (0..=data.len().saturating_sub(22)).rev().find(|&i| u32_at(&data, i) == Some(0x06054b50))?;
        let count = u16_at(&data, eocd + 10)? as usize;
        let mut o = u32_at(&data, eocd + 16)? as usize;
        let mut files = HashMap::new();
        for _ in 0..count {
            if u32_at(&data, o)? != 0x02014b50 {
                return None;
            }
            let method = u16_at(&data, o + 10)?;
            let compressed = u32_at(&data, o + 20)? as usize;
            let (n, e, c) = (u16_at(&data, o + 28)? as usize, u16_at(&data, o + 30)? as usize, u16_at(&data, o + 32)?);
            let local = u32_at(&data, o + 42)? as usize;
            let name = String::from_utf8_lossy(data.get(o + 46..o + 46 + n)?).to_lowercase();
            files.insert(name, ZipEntry { method, compressed, local });
            o += 46 + n + e + c as usize;
        }
        Some(MapPak { data, files })
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let e = self.files.get(path)?;
        let d = &self.data;
        if u32_at(d, e.local)? != 0x04034b50 {
            return None;
        }
        let start = e.local + 30 + u16_at(d, e.local + 26)? as usize + u16_at(d, e.local + 28)? as usize;
        let raw = d.get(start..start + e.compressed)?;
        match e.method {
            0 => Some(raw.to_vec()),
            8 => {
                let mut out = vec![];
                DeflateDecoder::new(raw).read_to_end(&mut out).ok()?;
                Some(out)
            }
            _ => None,
        }
    }
}
