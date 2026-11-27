// The two compressions a demo's string tables use: Valve's LZSS and raw snappy.

pub fn decompress(raw: &[u8]) -> Result<Vec<u8>, String> {
    match raw.get(..4) {
        Some(b"LZSS") => lzss(raw),
        Some(b"SNAP") => snappy(&raw[4..]),
        _ => Err(format!("unknown string table compression {:?}", raw.get(..4))),
    }
}

/// Raw snappy block: varint length, then literals and back-references.
fn snappy(raw: &[u8]) -> Result<Vec<u8>, String> {
    let short = || "snappy: data ends early".to_string();
    let byte = |o: usize| raw.get(o).copied().ok_or_else(short);
    let le = |o: usize, n: usize| -> Result<usize, String> {
        let b = raw.get(o..o + n).ok_or_else(short)?;
        Ok(b.iter().rev().fold(0usize, |v, &x| (v << 8) | x as usize))
    };
    let (mut o, mut size, mut shift) = (0, 0usize, 0);
    loop {
        let c = byte(o)?;
        o += 1;
        size |= ((c & 0x7F) as usize) << shift;
        shift += 7;
        if c & 0x80 == 0 {
            break;
        }
    }
    let mut out: Vec<u8> = Vec::with_capacity(size);
    while o < raw.len() {
        let tag = raw[o];
        o += 1;
        let (len, off) = match tag & 3 {
            0 => {
                let mut len = (tag >> 2) as usize;
                if len >= 60 {
                    let nb = len - 59;
                    len = le(o, nb)?;
                    o += nb;
                }
                len += 1;
                out.extend_from_slice(raw.get(o..o + len).ok_or_else(short)?);
                o += len;
                continue;
            }
            1 => {
                let len = ((tag >> 2) & 7) as usize + 4;
                let off = (((tag >> 5) as usize) << 8) | byte(o)? as usize;
                o += 1;
                (len, off)
            }
            2 => {
                let r = ((tag >> 2) as usize + 1, le(o, 2)?);
                o += 2;
                r
            }
            _ => {
                let r = ((tag >> 2) as usize + 1, le(o, 4)?);
                o += 4;
                r
            }
        };
        let start = out.len().checked_sub(off).ok_or("snappy: bad back-reference")?;
        for i in 0..len {
            let c = out[start + i];
            out.push(c);
        }
    }
    if out.len() != size {
        return Err(format!("snappy: got {} bytes, expected {size}", out.len()));
    }
    Ok(out)
}

/// Valve's LZSS (lzss.cpp): 'LZSS', actual size, then the data.
fn lzss(raw: &[u8]) -> Result<Vec<u8>, String> {
    let short = || "lzss: data ends early".to_string();
    let byte = |o: usize| raw.get(o).copied().ok_or_else(short);
    let mut out: Vec<u8> = vec![];
    let (mut o, mut cmd, mut getcmd) = (8, 0u8, 0);
    loop {
        if getcmd == 0 {
            cmd = byte(o)?;
            o += 1;
        }
        getcmd = (getcmd + 1) & 7;
        if cmd & 1 == 1 {
            let (a, b) = (byte(o)? as usize, byte(o + 1)? as usize);
            let pos = (a << 4) | (b >> 4);
            let count = (b & 0xF) + 1;
            o += 2;
            if count == 1 {
                break;
            }
            let src = out.len().checked_sub(pos + 1).ok_or("lzss: bad back-reference")?;
            for i in 0..count {
                let c = out[src + i];
                out.push(c);
            }
        } else {
            out.push(byte(o)?);
            o += 1;
        }
        cmd >>= 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snappy_literal_and_copy() {
        // length 8: literal "ab", then copy 6 bytes from offset 2.
        let raw = [b'S', b'N', b'A', b'P', 8, 0x04, b'a', b'b', ((6 - 4) << 2) | 1, 2];
        assert_eq!(decompress(&raw).unwrap(), b"abababab");
    }

    #[test]
    fn lzss_literal_and_copy() {
        // cmd 0b0100: two literals, a copy of 3 from 2 back, then the end marker.
        let mut raw = b"LZSS\0\0\0\0".to_vec();
        raw.extend([0b1100, b'x', b'y', 0x00, 0x12, 0x00, 0x00]);
        assert_eq!(decompress(&raw).unwrap(), b"xyxyx");
    }
}
