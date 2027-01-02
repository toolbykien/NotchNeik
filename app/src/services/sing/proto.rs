//! Giao thức ống nhị phân (`stdin` / `stdout`, Little-Endian) giữa ứng dụng chính và tiến trình
//! con `--sing-worker`:
//! - Khởi động: Worker gửi `MAGIC_READY` kèm mã phần cứng (`ExecutionBackend`) hoặc `MAGIC_ERR`.
//! - Mỗi lượt tách: App gửi `MAGIC_REQ` + `sample_rate` + `frame_count` + kênh trái + kênh phải
//!   (planar `f32`). Worker trả về `MAGIC_VOC` + `frame_count` + giọng hát kênh trái + kênh phải.

use std::io::{self, Read, Write};

const MAGIC_READY: &[u8; 4] = b"SRDY";
const MAGIC_ERR: &[u8; 4] = b"SERR";
const MAGIC_REQ: &[u8; 4] = b"SREQ";
const MAGIC_VOC: &[u8; 4] = b"SVOC";

const MAX_SEGMENT_FRAMES: usize = 96_000 * 120;
const MAX_ERR_BYTES: usize = 64 * 1024;

pub type SeparationRequest = (u32, Vec<f32>, Vec<f32>);

fn proto_err(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn read_tag(r: &mut impl Read) -> io::Result<[u8; 4]> {
    let mut tag = [0u8; 4];
    r.read_exact(&mut tag)?;
    Ok(tag)
}

fn read_u32_le(r: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn write_planar_f32(w: &mut impl Write, samples: &[f32]) -> io::Result<()> {
    let mut raw = Vec::with_capacity(samples.len() * 4);
    for &s in samples {
        raw.extend_from_slice(&s.to_le_bytes());
    }
    w.write_all(&raw)
}

fn read_planar_f32(r: &mut impl Read, count: usize) -> io::Result<Vec<f32>> {
    let mut raw = vec![0u8; count * 4];
    r.read_exact(&mut raw)?;
    Ok(raw.as_chunks::<4>().0.iter().map(|chunk| f32::from_le_bytes(*chunk)).collect())
}

pub fn write_worker_ready(w: &mut impl Write, backend_code: u32) -> io::Result<()> {
    w.write_all(MAGIC_READY)?;
    w.write_all(&backend_code.to_le_bytes())?;
    w.flush()
}

pub fn write_worker_error(w: &mut impl Write, detail: &str) -> io::Result<()> {
    let bytes = detail.as_bytes();
    let slice = &bytes[..bytes.len().min(MAX_ERR_BYTES)];
    w.write_all(MAGIC_ERR)?;
    w.write_all(&(slice.len() as u32).to_le_bytes())?;
    w.write_all(slice)?;
    w.flush()
}

fn read_remote_error(r: &mut impl Read) -> io::Result<io::Error> {
    let len = read_u32_le(r)? as usize;
    if len > MAX_ERR_BYTES {
        return Err(proto_err("sing: worker error payload exceeded limit"));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(io::Error::other(String::from_utf8_lossy(&buf).into_owned()))
}

pub fn read_worker_ready(r: &mut impl Read) -> io::Result<u32> {
    match &read_tag(r)? {
        MAGIC_READY => read_u32_le(r),
        MAGIC_ERR => Err(read_remote_error(r)?),
        _ => Err(proto_err("sing: unrecognized worker handshake")),
    }
}

pub fn write_segment_request(w: &mut impl Write, sample_rate: u32, left: &[f32], right: &[f32]) -> io::Result<()> {
    if left.len() != right.len() || left.len() > MAX_SEGMENT_FRAMES || sample_rate == 0 {
        return Err(proto_err("sing: invalid segment dimensions"));
    }
    w.write_all(MAGIC_REQ)?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&(left.len() as u32).to_le_bytes())?;
    write_planar_f32(w, left)?;
    write_planar_f32(w, right)?;
    w.flush()
}

pub fn read_segment_request(r: &mut impl Read) -> io::Result<Option<SeparationRequest>> {
    let tag = match read_tag(r) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    };
    if &tag != MAGIC_REQ {
        return Err(proto_err("sing: invalid request header"));
    }
    let sample_rate = read_u32_le(r)?;
    let frames = read_u32_le(r)? as usize;
    if sample_rate == 0 || frames > MAX_SEGMENT_FRAMES {
        return Err(proto_err("sing: invalid request metadata"));
    }
    let left = read_planar_f32(r, frames)?;
    let right = read_planar_f32(r, frames)?;
    Ok(Some((sample_rate, left, right)))
}

pub fn write_vocal_response(w: &mut impl Write, vocal_left: &[f32], vocal_right: &[f32]) -> io::Result<()> {
    if vocal_left.len() != vocal_right.len() {
        return Err(proto_err("sing: mismatched vocal channel lengths"));
    }
    w.write_all(MAGIC_VOC)?;
    w.write_all(&(vocal_left.len() as u32).to_le_bytes())?;
    write_planar_f32(w, vocal_left)?;
    write_planar_f32(w, vocal_right)?;
    w.flush()
}

pub fn read_vocal_response(r: &mut impl Read, expected_frames: usize) -> io::Result<(Vec<f32>, Vec<f32>)> {
    match &read_tag(r)? {
        MAGIC_VOC => {
            let frames = read_u32_le(r)? as usize;
            if frames != expected_frames {
                return Err(proto_err("sing: vocal response frame count mismatch"));
            }
            let left = read_planar_f32(r, frames)?;
            let right = read_planar_f32(r, frames)?;
            Ok((left, right))
        }
        MAGIC_ERR => Err(read_remote_error(r)?),
        _ => Err(proto_err("sing: invalid vocal response header")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn request_and_vocal_response_roundtrip_cleanly() {
        let l = vec![0.125, -0.75, 0.5, 0.0];
        let r = vec![-0.25, 0.5, -0.125, 0.875];
        let mut wire = Vec::new();
        write_segment_request(&mut wire, 48_000, &l, &r).unwrap();
        let mut cur = Cursor::new(wire);
        assert_eq!(read_segment_request(&mut cur).unwrap(), Some((48_000, l.clone(), r.clone())));
        assert_eq!(read_segment_request(&mut cur).unwrap(), None);

        let mut resp = Vec::new();
        write_vocal_response(&mut resp, &r, &l).unwrap();
        assert_eq!(read_vocal_response(&mut Cursor::new(&resp), 4).unwrap(), (r, l));
        assert!(read_vocal_response(&mut Cursor::new(&resp), 3).is_err());
    }

    #[test]
    fn worker_error_and_truncated_streams_are_rejected() {
        let mut buf = Vec::new();
        write_worker_ready(&mut buf, 1).unwrap();
        assert_eq!(read_worker_ready(&mut Cursor::new(&buf)).unwrap(), 1);

        let mut err_buf = Vec::new();
        write_worker_error(&mut err_buf, "DirectML device lost").unwrap();
        let e = read_worker_ready(&mut Cursor::new(&err_buf)).unwrap_err();
        assert!(e.to_string().contains("DirectML device lost"));

        let mut partial = Vec::new();
        write_vocal_response(&mut partial, &[0.5; 6], &[0.25; 6]).unwrap();
        partial.truncate(partial.len() - 5);
        assert!(read_vocal_response(&mut Cursor::new(partial), 6).is_err());
    }
}
