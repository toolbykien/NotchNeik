//! Mã hóa dữ liệu nhạy cảm gắn với tài khoản Windows hiện tại (DPAPI):
//! tài khoản khác hoặc máy tính khác không thể giải mã được và ứng dụng không
//! cần tự cất giữ khóa bí mật nào (dùng cho URL lịch iCal và bản lưu `.ics`).

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

/// Mã hóa theo từng khối 1 MB để hỗ trợ tệp lịch nhiều năm có dung lượng lớn.
const PIECE: usize = 1024 * 1024;

pub fn seal(plain: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(plain.len() + 512);
    for piece in plain.chunks(PIECE) {
        let shut = one(piece, true)?;
        out.extend((shut.len() as u32).to_le_bytes());
        out.extend(shut);
    }
    Some(out)
}

/// Trả về `None` nếu dữ liệu hỏng hoặc được mã hóa bởi người dùng / máy tính khác.
pub fn unseal(mut shut: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(shut.len());
    while !shut.is_empty() {
        let (len, rest) = shut.split_at_checked(4)?;
        let (piece, rest) = rest.split_at_checked(u32::from_le_bytes(len.try_into().ok()?) as usize)?;
        out.extend(one(piece, false)?);
        shut = rest;
    }
    Some(out)
}

fn one(bytes: &[u8], shut: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).ok()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` chỉ đọc và sống hết lời gọi; bộ nhớ `output.pbData` do Windows cấp phát
    // được sao chép ngay và giải phóng đúng một lần qua `LocalFree`.
    unsafe {
        if shut {
            CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).ok()?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output).ok()?;
        }
        if output.pbData.is_null() {
            return None;
        }
        let made = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(output.pbData.cast()));
        Some(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_without_exposing_plaintext() {
        let text = b"https://calendar.example.com/secret-token/basic.ics".as_slice();
        let shut = seal(text).unwrap();
        assert!(!shut.windows(11).any(|w| w == b"example.com"));
        assert_eq!(unseal(&shut).as_deref(), Some(text));
        assert_eq!(seal(b"").as_deref(), Some(b"".as_slice()));
        assert_eq!(unseal(b"").as_deref(), Some(b"".as_slice()));
    }

    #[test]
    fn handles_multi_megabyte_payloads() {
        let big: Vec<u8> = (0..PIECE * 2 + 7).map(|i| (i % 251) as u8).collect();
        assert_eq!(unseal(&seal(&big).unwrap()), Some(big));
    }

    #[test]
    fn rejects_corrupted_ciphertext() {
        let mut shut = seal(b"secret").unwrap();
        assert_eq!(unseal(&shut[..shut.len() - 1]), None);
        assert_eq!(unseal(&[1, 0]), None);
        assert_eq!(unseal(&[255, 255, 255, 255, 0]), None);
        let last = shut.len() - 1;
        shut[last] ^= 1;
        assert_eq!(unseal(&shut), None);
    }
}
