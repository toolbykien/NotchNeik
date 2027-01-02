//! Giải mã và đóng gói khóa Registry `CloudStore` của tính năng Ánh sáng đêm
//! (Night Light) trên Windows 10/11. Chỉ ghi đè khi cấu trúc nhị phân khớp đúng
//! định dạng chuẩn của Windows.

const HEAD: [u8; 10] = [0x43, 0x42, 1, 0, 0x0A, 2, 1, 0, 0x2A, 6];
const BODY: [u8; 3] = [0x2A, 0x2B, 0x0E];
const INNER: [u8; 4] = [0x43, 0x42, 1, 0];
const LIT: [u8; 2] = [0x10, 0];
const BY_HAND: [u8; 3] = [0xD0, 0x0A, 2];
const SINCE: [u8; 2] = [0xC6, 0x14];

/// Đọc trạng thái bật/tắt Ánh sáng đêm; trả về `None` nếu khóa chưa khởi tạo hoặc khác cấu trúc.
pub fn is_on(data: &[u8]) -> Option<bool> {
    let rest = data.strip_prefix(&HEAD)?;
    let time = rest.iter().take(9).position(|b| b & 0x80 == 0)? + 1;
    let (len, rest) = rest[time..].strip_prefix(&BODY)?.split_first()?;
    let inner = rest.get(..usize::from(*len))?.strip_prefix(&INNER)?;
    Some(inner.starts_with(&LIT))
}

/// Tạo gói byte chuẩn Windows ghi vào `CloudStore` khi người dùng bật/tắt thủ công (`now` là giây Unix).
pub fn data(on: bool, now: u64) -> Vec<u8> {
    let mut inner = INNER.to_vec();
    if on {
        inner.extend(LIT);
    }
    inner.extend(BY_HAND);
    inner.extend(SINCE);
    // FILETIME 100ns tính từ năm 1601.
    varint(&mut inner, (now + 11_644_473_600) * 10_000_000);
    inner.push(0);
    let mut out = HEAD.to_vec();
    varint(&mut out, now);
    out.extend(BODY);
    out.push(inner.len() as u8);
    out.extend(inner);
    out.extend([0; 3]);
    out
}

fn varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BY_SCHEDULE: [u8; 40] = [
        0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06, 0x9C, 0xF8, 0xB4, 0xD9, 0x06, 0x2A, 0x2B, 0x0E, 0x12, 0x43, 0x42, 0x01,
        0x00, 0x10, 0x00, 0xC6, 0x14, 0xF4, 0x8B, 0xE5, 0xEE, 0xC9, 0xF7, 0xE4, 0xEE, 0x01, 0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn parses_windows_schedule_and_manual_blobs() {
        assert_eq!(is_on(&BY_SCHEDULE), Some(true));
        for cut in 0..37 {
            assert_eq!(is_on(&BY_SCHEDULE[..cut]), None);
        }
        let (on, off) = (data(true, 1_798_000_000), data(false, 1_798_000_000));
        assert_eq!((is_on(&on), is_on(&off)), (Some(true), Some(false)));
    }
}
