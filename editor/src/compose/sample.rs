// The two sizes of colour value a picture is made of: 8-bit (the viewer,
// scrubbing, 8-bit exports) and 16-bit (a 10-bit export, so its picture never
// passes through 8 bits on the way from the files to the encoder).

use std::borrow::Cow;

pub trait Sample: Copy + Default + Send + Sync + PartialEq + std::fmt::Debug + 'static {
    /// White, and solid.
    const MAX: u32;
    /// Bits above 8: `value >> SHIFT` is on the 8-bit scale (256-entry tables).
    const SHIFT: u32;
    /// ffmpeg's name for RGBA pixels of these values.
    const RGBA: &'static str;
    fn get(self) -> u32;
    /// From a value already within 0..=MAX.
    fn put(v: u32) -> Self;
    /// From an 8-bit value (255 is white).
    fn from8(v: u8) -> Self;
    /// ffmpeg's raw pixels as values.
    fn from_bytes(b: Vec<u8>) -> Vec<Self>;
    /// Values as ffmpeg's raw pixels.
    fn bytes(px: &[Self]) -> Cow<'_, [u8]>;
    /// The pixels as 8-bit or as 16-bit values, for the few steps that work
    /// differently at each (tables for 8 bits, finer arithmetic for 16).
    fn depth(px: &mut [Self]) -> Depth<'_>;
}

pub enum Depth<'a> {
    Eight(&'a mut [u8]),
    Sixteen(&'a mut [u16]),
}

impl Sample for u8 {
    const MAX: u32 = 255;
    const SHIFT: u32 = 0;
    const RGBA: &'static str = "rgba";
    fn get(self) -> u32 {
        self as u32
    }
    fn put(v: u32) -> u8 {
        v as u8
    }
    fn from8(v: u8) -> u8 {
        v
    }
    fn from_bytes(b: Vec<u8>) -> Vec<u8> {
        b
    }
    fn bytes(px: &[u8]) -> Cow<'_, [u8]> {
        Cow::Borrowed(px)
    }
    fn depth(px: &mut [u8]) -> Depth<'_> {
        Depth::Eight(px)
    }
}

impl Sample for u16 {
    const MAX: u32 = 65535;
    const SHIFT: u32 = 8;
    const RGBA: &'static str = "rgba64le";
    fn get(self) -> u32 {
        self as u32
    }
    fn put(v: u32) -> u16 {
        v as u16
    }
    fn from8(v: u8) -> u16 {
        v as u16 * 257
    }
    fn from_bytes(b: Vec<u8>) -> Vec<u16> {
        b.as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect()
    }
    fn bytes(px: &[u16]) -> Cow<'_, [u8]> {
        Cow::Owned(px.iter().flat_map(|v| v.to_le_bytes()).collect())
    }
    fn depth(px: &mut [u16]) -> Depth<'_> {
        Depth::Sixteen(px)
    }
}

/// The nearest whole number to `x`, for a change of up to ±MAX: `round()` is
/// a slow call without building for newer processors.
pub(super) fn whole<S: Sample>(x: f32) -> i32 {
    let m = S::MAX as f32 + 1.0;
    (x + m + 0.5) as i32 - m as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_rounds() {
        assert_eq!(u16::from_bytes(u16::bytes(&[0, 1, 65535]).into_owned()), [0, 1, 65535]);
        assert_eq!(u16::from8(255), 65535);
        assert_eq!((whole::<u8>(-2.6), whole::<u8>(2.5), whole::<u16>(-3000.4)), (-3, 3, -3000));
    }
}
