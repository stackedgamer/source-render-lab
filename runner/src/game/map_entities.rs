// A map's entities: the BSP's entity lump as key-value blocks, plain (CS:S) or LZMA-packed (Strata Source maps).

use std::path::Path;

pub type Entity = Vec<(String, String)>;

/// The entities of the map in `bsp`, None if it can't be read.
pub fn read(bsp: &Path) -> Option<Vec<Entity>> {
    from_bsp(&std::fs::read(bsp).ok()?)
}

/// The entities of a map already read.
pub fn from_bsp(b: &[u8]) -> Option<Vec<Entity>> {
    let at = |o: usize| b.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize);
    // The header: "VBSP", the version, then lump 0 (the entities) as offset and length.
    if b.get(0..4)? != b"VBSP" {
        return None;
    }
    let (offset, length) = (at(8)?, at(12)?);
    let lump = b.get(offset..offset.checked_add(length)?)?;
    let text = if lump.starts_with(b"LZMA") { unpack(lump)? } else { lump.to_vec() };
    Some(entities(&String::from_utf8_lossy(&text)))
}

/// A packed lump: "LZMA", the unpacked size, the packed size, 5 property bytes, the data.
fn unpack(lump: &[u8]) -> Option<Vec<u8>> {
    let word = |i: usize| lump.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let (size, packed) = (word(4)?, word(8)? as usize);
    let props = lump.get(12..17)?;
    let data = lump.get(17..17usize.checked_add(packed)?)?;
    // As an LZMA "alone" stream: the properties, the unpacked size, the data.
    let mut alone = Vec::with_capacity(data.len() + 13);
    alone.extend_from_slice(props);
    alone.extend_from_slice(&(size as u64).to_le_bytes());
    alone.extend_from_slice(data);
    let mut out = Vec::with_capacity(size as usize);
    lzma_rs::lzma_decompress(&mut &alone[..], &mut out).ok()?;
    Some(out)
}

pub fn key<'a>(e: &'a Entity, k: &str) -> Option<&'a str> {
    e.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
}

/// `{ "key" "value" ... }` blocks.
pub fn entities(text: &str) -> Vec<Entity> {
    let mut all = vec![];
    let mut current: Option<Entity> = None;
    let mut quoted = text.split('"');
    let mut pending: Option<String> = None;
    // Outside quotes only braces matter; inside, keys and values alternate.
    while let Some(outside) = quoted.next() {
        for c in outside.chars() {
            match c {
                '{' => current = Some(vec![]),
                '}' => all.extend(current.take()),
                _ => {}
            }
        }
        let Some(inside) = quoted.next() else { break };
        if let Some(e) = current.as_mut() {
            match pending.take() {
                Some(k) => e.push((k, inside.to_string())),
                None => pending = Some(inside.to_string()),
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A BSP holding only its header and `lump` as the entity lump.
    fn bsp(lump: &[u8]) -> Vec<u8> {
        let mut b = b"VBSP".to_vec();
        b.extend_from_slice(&20u32.to_le_bytes());
        let offset = 8 + 64 * 16;
        b.extend_from_slice(&(offset as u32).to_le_bytes());
        b.extend_from_slice(&(lump.len() as u32).to_le_bytes());
        b.resize(offset, 0);
        b.extend_from_slice(lump);
        b
    }

    #[test]
    fn reads_plain_and_packed_lumps() {
        let text = b"{ \"classname\" \"worldspawn\" }\n{ \"classname\" \"light\" \"style\" \"0\" }\n";
        let dir = std::env::temp_dir().join(format!("srl-map-entities-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The packed lump as Strata writes it, from an "alone" stream: properties, size, data.
        let mut alone = vec![];
        lzma_rs::lzma_compress(&mut &text[..], &mut alone).unwrap();
        let mut packed = b"LZMA".to_vec();
        packed.extend_from_slice(&(text.len() as u32).to_le_bytes());
        packed.extend_from_slice(&((alone.len() - 13) as u32).to_le_bytes());
        packed.extend_from_slice(&alone[..5]);
        packed.extend_from_slice(&alone[13..]);
        for (name, lump) in [("plain.bsp", text.to_vec()), ("packed.bsp", packed)] {
            let f = dir.join(name);
            std::fs::write(&f, bsp(&lump)).unwrap();
            let e = read(&f).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(e.len(), 2, "{name}");
            assert_eq!(key(&e[1], "CLASSNAME"), Some("light"), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
