// Source's little-endian bit stream (bf_read): bits read LSB first, plus its coordinate encodings.

#[derive(Clone)]
pub struct Bits<'a> {
    data: &'a [u8],
    pub pos: usize,
    pub end: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, pos: 0, end: data.len() * 8 }
    }

    pub fn left(&self) -> usize {
        self.end.saturating_sub(self.pos)
    }

    /// Up to 64 bits. Reading past the data gives zeros (as the padded Python reader did).
    pub fn bits(&mut self, n: u32) -> u64 {
        if n == 0 {
            return 0;
        }
        let p = self.pos;
        let byte = p >> 3;
        let mut buf = [0u8; 16];
        let avail = self.data.len().saturating_sub(byte).min(16);
        if avail > 0 {
            buf[..avail].copy_from_slice(&self.data[byte..byte + avail]);
        }
        let v = u128::from_le_bytes(buf) >> (p & 7);
        self.pos = p + n as usize;
        if n >= 64 {
            v as u64
        } else {
            (v as u64) & ((1u64 << n) - 1)
        }
    }

    pub fn bit(&mut self) -> bool {
        self.bits(1) == 1
    }

    pub fn sbits(&mut self, n: u32) -> i64 {
        let v = self.bits(n);
        if n > 0 && n < 64 && (v >> (n - 1)) & 1 == 1 {
            v as i64 - (1i64 << n)
        } else {
            v as i64
        }
    }

    pub fn byte(&mut self) -> u64 {
        self.bits(8)
    }

    pub fn word(&mut self) -> u64 {
        self.bits(16)
    }

    pub fn long(&mut self) -> u64 {
        self.bits(32)
    }

    pub fn float(&mut self) -> f32 {
        f32::from_bits(self.bits(32) as u32)
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        if self.pos & 7 == 0 {
            let o = self.pos >> 3;
            self.pos += n * 8;
            let mut v = self.data.get(o..(o + n).min(self.data.len())).unwrap_or(&[]).to_vec();
            v.resize(n, 0);
            return v;
        }
        (0..n).map(|_| self.bits(8) as u8).collect()
    }

    pub fn string(&mut self) -> String {
        let mut out = vec![];
        while out.len() < 4096 {
            let c = self.bits(8) as u8;
            if c == 0 {
                break;
            }
            out.push(c);
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    pub fn ubitvar(&mut self) -> u64 {
        let n = [4, 8, 12, 32][self.bits(2) as usize];
        self.bits(n)
    }

    pub fn varint32(&mut self) -> u64 {
        let mut v = 0;
        for i in 0..5 {
            let b = self.bits(8);
            v |= (b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                break;
            }
        }
        v
    }

    /// A reader over the next n bits (sharing the data); skips them here.
    pub fn sub(&mut self, n: usize) -> Bits<'a> {
        let r = Bits { data: self.data, pos: self.pos, end: self.pos + n };
        self.pos += n;
        r
    }

    pub fn coord(&mut self) -> f64 {
        let i = self.bit();
        let f = self.bit();
        if !i && !f {
            return 0.0;
        }
        let s = self.bit();
        let iv = if i { self.bits(14) + 1 } else { 0 };
        let fv = if f { self.bits(5) } else { 0 };
        let v = iv as f64 + fv as f64 / 32.0;
        if s {
            -v
        } else {
            v
        }
    }

    pub fn coord_mp(&mut self, integral: bool, lowprec: bool) -> f64 {
        let inb = self.bit();
        let wide = if inb { 11 } else { 14 };
        let (s, v) = if integral {
            if self.bit() {
                let s = self.bit();
                (s, (self.bits(wide) + 1) as f64)
            } else {
                (false, 0.0)
            }
        } else {
            let i = self.bit();
            let s = self.bit();
            let iv = if i { self.bits(wide) + 1 } else { 0 };
            let frac = if lowprec { self.bits(3) as f64 / 8.0 } else { self.bits(5) as f64 / 32.0 };
            (s, iv as f64 + frac)
        };
        if s {
            -v
        } else {
            v
        }
    }

    pub fn normal(&mut self) -> f64 {
        let s = self.bit();
        let v = self.bits(11) as f64 * (1.0 / 2047.0);
        if s {
            -v
        } else {
            v
        }
    }

    pub fn vec3coord(&mut self) -> [f64; 3] {
        let (fx, fy, fz) = (self.bit(), self.bit(), self.bit());
        let mut c = |on: bool| if on { self.coord() } else { 0.0 };
        [c(fx), c(fy), c(fz)]
    }
}

/// Source's Q_log2: the index of the highest set bit.
pub fn log2(mut n: u64) -> u32 {
    let mut r = 0;
    while n > 1 {
        n >>= 1;
        r += 1;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lsb_first() {
        let d = [0b1010_1101u8, 0xFF, 0x01];
        let mut r = Bits::new(&d);
        assert!(r.bit());
        assert_eq!(r.bits(3), 0b110);
        assert_eq!(r.bits(8), 0xFA);
        assert_eq!(r.sbits(4), -1);
        assert_eq!(r.left(), 8);
        let mut v = Bits::new(&[0x96, 0x01]);
        assert_eq!(v.varint32(), 150);
        assert_eq!(log2(64), 6);
        assert_eq!(log2(1), 0);
    }
}
