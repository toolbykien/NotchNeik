//! Bộ mã hóa ảnh động **GIF89a + LZW** thuần Rust, không phụ thuộc crate ngoài.
//!
//! Dùng bảng màu toàn cục cố định 256 màu (`6×6×6` khối RGB = 216 màu + 40 mức
//! xám mịn) để lượng tử hóa `O(1)` cực nhanh khi quay màn hình thời gian thực.

use std::io::{self, Write};

const CLEAR_CODE: u16 = 256;
const EOI_CODE: u16 = 257;
const FIRST_FREE_CODE: u16 = 258;
const MAX_CODE: u16 = 4096;

/// Mức RGB cố định cho khối 6×6×6.
const LEVELS: [u8; 6] = [0, 51, 102, 153, 204, 255];

/// Tạo bảng màu toàn cục 256 màu (768 byte RGB).
pub fn build_palette() -> [u8; 768] {
    let mut pal = [0u8; 768];
    let mut idx = 0usize;
    for &r in &LEVELS {
        for &g in &LEVELS {
            for &b in &LEVELS {
                pal[idx * 3] = r;
                pal[idx * 3 + 1] = g;
                pal[idx * 3 + 2] = b;
                idx += 1;
            }
        }
    }
    // 40 mức xám bổ sung (216..256).
    for i in 0..40usize {
        let v = ((i * 255) / 39) as u8;
        pal[idx * 3] = v;
        pal[idx * 3 + 1] = v;
        pal[idx * 3 + 2] = v;
        idx += 1;
    }
    pal
}

/// Lượng tử hóa một điểm ảnh RGB về chỉ số bảng màu cố định `O(1)`.
#[inline]
pub fn quantize_rgb(r: u8, g: u8, b: u8) -> u8 {
    // Nếu gần như xám, ánh xạ vào dải 40 mức xám mịn cho chuyển sắc mượt.
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    if max_c - min_c <= 8 {
        let lum = (r as u16 + g as u16 + b as u16) / 3;
        return 216 + ((lum * 39 + 127) / 255) as u8;
    }
    let ri = ((r as u16 * 5 + 127) / 255) as u8;
    let gi = ((g as u16 * 5 + 127) / 255) as u8;
    let bi = ((b as u16 * 5 + 127) / 255) as u8;
    ri * 36 + gi * 6 + bi
}

/// Thu nhỏ ảnh RGBA theo chiều rộng tối đa `max_w` (nearest-neighbor) để giữ file nhẹ.
pub fn downscale_rgba(src: &[u8], sw: u32, sh: u32, max_w: u32) -> (Vec<u8>, u32, u32) {
    if sw == 0 || sh == 0 || sw <= max_w {
        return (src.to_vec(), sw, sh);
    }
    let dw = max_w.max(1);
    let dh = ((sh as u64 * dw as u64) / sw as u64).max(1) as u32;
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    for dy in 0..dh {
        let sy = ((dy as u64 * sh as u64) / dh as u64) as usize;
        for dx in 0..dw {
            let sx = ((dx as u64 * sw as u64) / dw as u64) as usize;
            let si = (sy * sw as usize + sx) * 4;
            let di = (dy as usize * dw as usize + dx as usize) * 4;
            if si + 4 <= src.len() {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
    }
    (dst, dw, dh)
}

/// Bộ ghi sub-block + bit-packer LSB-first cho luồng GIF LZW.
struct LzwWriter<'a, W: Write> {
    out: &'a mut W,
    bit_buf: u64,
    bit_count: u8,
    block: [u8; 255],
    block_len: usize,
}

impl<'a, W: Write> LzwWriter<'a, W> {
    fn new(out: &'a mut W) -> Self {
        Self {
            out,
            bit_buf: 0,
            bit_count: 0,
            block: [0u8; 255],
            block_len: 0,
        }
    }

    fn push_byte(&mut self, b: u8) -> io::Result<()> {
        self.block[self.block_len] = b;
        self.block_len += 1;
        if self.block_len == 255 {
            self.flush_block()?;
        }
        Ok(())
    }

    fn flush_block(&mut self) -> io::Result<()> {
        if self.block_len > 0 {
            self.out.write_all(&[self.block_len as u8])?;
            self.out.write_all(&self.block[..self.block_len])?;
            self.block_len = 0;
        }
        Ok(())
    }

    fn write_code(&mut self, code: u16, code_size: u8) -> io::Result<()> {
        self.bit_buf |= (code as u64) << self.bit_count;
        self.bit_count += code_size;
        while self.bit_count >= 8 {
            self.push_byte((self.bit_buf & 0xff) as u8)?;
            self.bit_buf >>= 8;
            self.bit_count -= 8;
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        if self.bit_count > 0 {
            self.push_byte((self.bit_buf & 0xff) as u8)?;
        }
        self.flush_block()?;
        self.out.write_all(&[0]) // block terminator
    }
}

/// Mã hóa mảng chỉ số palette thành các sub-block LZW với min code size = 8.
fn write_lzw_indices<W: Write>(out: &mut W, indices: &[u8]) -> io::Result<()> {
    out.write_all(&[8])?; // LZW minimum code size = 8
    let mut bw = LzwWriter::new(out);
    let mut code_size: u8 = 9;
    let mut next_code: u16 = FIRST_FREE_CODE;
    // Bảng băm mở nhỏ: ánh xạ `(prefix_code, byte) -> code`.
    const TABLE_CAP: usize = 8192;
    let mut table_key = vec![u32::MAX; TABLE_CAP];
    let mut table_val = vec![0u16; TABLE_CAP];

    bw.write_code(CLEAR_CODE, code_size)?;
    if indices.is_empty() {
        bw.write_code(EOI_CODE, code_size)?;
        return bw.finish();
    }

    let mut prefix: u16 = indices[0] as u16;
    for &b in &indices[1..] {
        let key = ((prefix as u32) << 8) | b as u32;
        let mut slot = ((key.wrapping_mul(2654435761)) >> 19) as usize & (TABLE_CAP - 1);
        let mut found = None;
        loop {
            let k = table_key[slot];
            if k == u32::MAX {
                break;
            }
            if k == key {
                found = Some(table_val[slot]);
                break;
            }
            slot = (slot + 1) & (TABLE_CAP - 1);
        }
        if let Some(code) = found {
            prefix = code;
        } else {
            bw.write_code(prefix, code_size)?;
            if next_code < MAX_CODE {
                table_key[slot] = key;
                table_val[slot] = next_code;
                next_code += 1;
                if next_code == (1u16 << code_size) && code_size < 12 {
                    code_size += 1;
                }
            } else {
                bw.write_code(CLEAR_CODE, code_size)?;
                table_key.fill(u32::MAX);
                next_code = FIRST_FREE_CODE;
                code_size = 9;
            }
            prefix = b as u16;
        }
    }
    bw.write_code(prefix, code_size)?;
    bw.write_code(EOI_CODE, code_size)?;
    bw.finish()
}

pub struct GifEncoder<W: Write> {
    out: W,
    width: u16,
    height: u16,
}

impl<W: Write> GifEncoder<W> {
    pub fn new(mut out: W, width: u16, height: u16) -> io::Result<Self> {
        out.write_all(b"GIF89a")?;
        out.write_all(&width.to_le_bytes())?;
        out.write_all(&height.to_le_bytes())?;
        // Packed: GCT flag=1, color res=7, sort=0, size=7 (256 colors) -> 0xF7.
        out.write_all(&[0xF7, 0x00, 0x00])?;
        let pal = build_palette();
        out.write_all(&pal)?;
        // Netscape 2.0 Application Extension (lặp vô hạn).
        out.write_all(&[0x21, 0xFF, 0x0B])?;
        out.write_all(b"NETSCAPE2.0")?;
        out.write_all(&[0x03, 0x01, 0x00, 0x00, 0x00])?;
        Ok(Self { out, width, height })
    }

    pub fn add_frame(&mut self, rgba: &[u8], delay_cs: u16) -> io::Result<()> {
        let pixels = self.width as usize * self.height as usize;
        if rgba.len() < pixels * 4 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "RGBA buffer too small"));
        }
        // Graphic Control Extension.
        self.out.write_all(&[0x21, 0xF9, 0x04, 0x04])?;
        self.out.write_all(&delay_cs.to_le_bytes())?;
        self.out.write_all(&[0x00, 0x00])?;
        // Image Descriptor.
        self.out.write_all(&[0x2C, 0x00, 0x00, 0x00, 0x00])?;
        self.out.write_all(&self.width.to_le_bytes())?;
        self.out.write_all(&self.height.to_le_bytes())?;
        self.out.write_all(&[0x00])?;

        let mut indices = Vec::with_capacity(pixels);
        for px in rgba[..pixels * 4].as_chunks::<4>().0 {
            indices.push(quantize_rgb(px[0], px[1], px[2]));
        }
        write_lzw_indices(&mut self.out, &indices)
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&[0x3B])?; // trailer
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_gif89a_with_two_frames() {
        let mut buf = Vec::new();
        let mut enc = GifEncoder::new(&mut buf, 8, 8).unwrap();
        let f1 = [255u8, 0, 0, 255].repeat(64);
        let f2 = [0u8, 128, 255, 255].repeat(64);
        enc.add_frame(&f1, 10).unwrap();
        enc.add_frame(&f2, 10).unwrap();
        enc.finish().unwrap();

        assert_eq!(&buf[..6], b"GIF89a");
        assert!(buf.windows(11).any(|w| w == b"NETSCAPE2.0"));
        assert_eq!(buf.last().copied(), Some(0x3B));
        assert!(buf.len() > 800);
    }

    #[test]
    fn quantizes_and_downscales_properly() {
        assert_eq!(quantize_rgb(0, 0, 0), 216);
        assert_eq!(quantize_rgb(255, 255, 255), 255);
        assert_eq!(quantize_rgb(255, 0, 0), 5 * 36);
        assert_eq!(quantize_rgb(0, 0, 255), 5);

        let src = vec![42u8; 20 * 10 * 4];
        let (dst, dw, dh) = downscale_rgba(&src, 20, 10, 10);
        assert_eq!((dw, dh), (10, 5));
        assert_eq!(dst.len(), 10 * 5 * 4);
    }
}
