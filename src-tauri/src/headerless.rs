//! Headerless RAW dumps (no TIFF/EXIF container), recognised by exact file size.
//!
//! Currently: Nikon Coolpix `DSCNxxxx.RAW` dumps — 4336×3248 RGGB, 12 bit,
//! packed "msb32" (each little-endian u32 word read MSB-first, 8 samples per
//! 12 bytes), rows without padding, the rest of the file filled with 0xFF.

use std::path::Path;

use anyhow::{bail, Result};

pub struct Layout {
    pub file_size: u64,
    pub width: usize,
    pub height: usize,
    pub cfa: &'static str,
    pub black: f32,
    pub white: f32,
    pub make: &'static str,
    pub model: &'static str,
    /// XYZ(D65) -> camera, row major (borrowed from a sensor of the same family).
    pub xyz_to_cam: [f32; 9],
}

const LAYOUTS: &[Layout] = &[Layout {
    file_size: 21_127_168,
    width: 4336,
    height: 3248,
    cfa: "RGGB",
    black: 0.0,
    white: 4094.0,
    make: "Nikon",
    model: "Coolpix (RAW-Dump)",
    // Coolpix P1000 D65 matrix (same 1/2.3" BSI sensor family, same msb32 packing)
    xyz_to_cam: [1.4294, -0.6116, -0.1333, -0.1628, 1.0219, 0.1637, -0.0014, 0.1158, 0.5022],
}];

impl Layout {
    fn data_len(&self) -> usize {
        self.width * self.height * 3 / 2
    }
}

/// Match a file by size + structure (padding after the image data must be 0xFF).
pub fn detect_bytes(buf: &[u8]) -> Option<&'static Layout> {
    let l = LAYOUTS.iter().find(|l| l.file_size == buf.len() as u64)?;
    let tail = &buf[l.data_len()..];
    // headerless dumps start right with pixel data, i.e. no known container magic
    let container = buf.starts_with(b"II") || buf.starts_with(b"MM") || buf.starts_with(b"FUJIFILM") || buf.starts_with(&[0xFF, 0xD8]);
    (!container && tail.iter().all(|&b| b == 0xFF)).then_some(l)
}

pub fn detect(path: &Path) -> Option<&'static Layout> {
    let len = std::fs::metadata(path).ok()?.len();
    let l = LAYOUTS.iter().find(|l| l.file_size == len)?;
    // cheap check: read only the padding tail + first bytes
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 8];
    f.read_exact(&mut head).ok()?;
    if head.starts_with(b"II") || head.starts_with(b"MM") || head.starts_with(b"FUJIFILM") || head.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    f.seek(SeekFrom::Start(l.data_len() as u64)).ok()?;
    let mut tail = Vec::new();
    f.read_to_end(&mut tail).ok()?;
    tail.iter().all(|&b| b == 0xFF).then_some(l)
}

/// Unpack the sensor data to normalised floats (0 = black, 1 = white).
pub fn load(path: &Path, l: &Layout) -> Result<Vec<f32>> {
    let buf = std::fs::read(path)?;
    if buf.len() as u64 != l.file_size {
        bail!("Unerwartete Dateigröße");
    }
    Ok(unpack(&buf[..l.data_len()], l))
}

fn unpack(data: &[u8], l: &Layout) -> Vec<f32> {
    use rayon::prelude::*;
    let scale = 1.0 / (l.white - l.black);
    let mut out = vec![0f32; l.width * l.height];
    out.par_chunks_mut(8).zip(data.par_chunks(12)).for_each(|(o, c)| {
        let w = |i: usize| u32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]) as u128;
        let v = (w(0) << 64) | (w(4) << 32) | w(8);
        for (k, px) in o.iter_mut().enumerate() {
            let s = ((v >> (84 - 12 * k)) & 0xFFF) as f32;
            *px = ((s - l.black) * scale).max(0.0);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpack_msb32() {
        // bytes 00 2f 50 01 | 90 01 2c f0 | 36 40 02 33 -> words 01502f00 f02c0190 33024036
        let d = [0x00, 0x2f, 0x50, 0x01, 0x90, 0x01, 0x2c, 0xf0, 0x36, 0x40, 0x02, 0x33];
        let l = Layout { width: 8, height: 1, white: 1.0, ..LAYOUTS[0] };
        let v = unpack(&d, &l);
        let s: Vec<u32> = v.iter().map(|x| *x as u32).collect();
        assert_eq!(s, vec![0x015, 0x02f, 0x00f, 0x02c, 0x019, 0x033, 0x024, 0x036]);
    }
}
