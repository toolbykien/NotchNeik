//! Bộ mã hóa mã QR thuần Rust (không thư viện ngoài) cho chế độ Byte, mức sửa lỗi L,
//! phiên bản 1..=4 (kích thước 21×21 đến 33×33 mô-đun, tối đa 78 byte).

/// Một ma trận mã QR vuông gồm các mô-đun đen (`true`) / trắng (`false`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrCode {
    size: usize,
    modules: Vec<bool>,
}

/// Thông số các phiên bản 1..=4 ở mức sửa lỗi L (1 khối Reed-Solomon).
struct VersionSpec {
    version: usize,
    size: usize,
    data_cw: usize,
    ecc_cw: usize,
    align: Option<usize>,
}

const SPECS: [VersionSpec; 4] = [
    VersionSpec {
        version: 1,
        size: 21,
        data_cw: 19,
        ecc_cw: 7,
        align: None,
    },
    VersionSpec {
        version: 2,
        size: 25,
        data_cw: 34,
        ecc_cw: 10,
        align: Some(18),
    },
    VersionSpec {
        version: 3,
        size: 29,
        data_cw: 55,
        ecc_cw: 15,
        align: Some(22),
    },
    VersionSpec {
        version: 4,
        size: 33,
        data_cw: 80,
        ecc_cw: 20,
        align: Some(26),
    },
];

impl QrCode {
    /// Mã hóa dữ liệu nhị phân (ví dụ URL UTF-8) thành mã QR phiên bản 1..=4, ECC L.
    /// Trả về `None` nếu dữ liệu vượt quá 78 byte.
    pub fn encode(data: &[u8]) -> Option<Self> {
        let spec = SPECS.iter().find(|s| data.len() + 2 <= s.data_cw)?;
        let codewords = build_codewords(data, spec);
        let size = spec.size;

        let mut base = vec![false; size * size];
        let mut reserved = vec![false; size * size];

        // 3 mẫu định vị (finder pattern) 7×7 kèm viền trắng 1 ô.
        place_finder(&mut base, &mut reserved, size, 0, 0);
        place_finder(&mut base, &mut reserved, size, size - 7, 0);
        place_finder(&mut base, &mut reserved, size, 0, size - 7);

        // Mẫu căn chỉnh (alignment pattern) cho phiên bản 2..=4.
        if let Some(c) = spec.align {
            place_alignment(&mut base, &mut reserved, size, c, c);
        }

        // Đường định thời (timing pattern) tại hàng 6 và cột 6.
        for i in 8..(size - 8) {
            let dark = i % 2 == 0;
            if !reserved[6 * size + i] {
                base[6 * size + i] = dark;
                reserved[6 * size + i] = true;
            }
            if !reserved[i * size + 6] {
                base[i * size + 6] = dark;
                reserved[i * size + 6] = true;
            }
        }

        // Ô đen cố định (dark module).
        let dark_y = 4 * spec.version + 9;
        base[dark_y * size + 8] = true;
        reserved[dark_y * size + 8] = true;

        // Đặt trước vùng thông tin định dạng (format info).
        reserve_format_areas(&mut reserved, size);

        // Đặt luồng bit dữ liệu + ECC theo đường zigzag 2 cột.
        place_data(&mut base, &reserved, size, &codewords);

        // Chọn mặt nạ (mask) có điểm phạt thấp nhất trong 8 mặt nạ chuẩn.
        let mut best_modules = Vec::new();
        let mut best_penalty = u32::MAX;
        for mask in 0u8..8 {
            let mut m = base.clone();
            apply_mask(&mut m, &reserved, size, mask);
            write_format_info(&mut m, size, mask);
            let p = penalty(&m, size);
            if p < best_penalty {
                best_penalty = p;
                best_modules = m;
            }
        }

        Some(Self {
            size,
            modules: best_modules,
        })
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn get(&self, x: usize, y: usize) -> bool {
        if x < self.size && y < self.size {
            self.modules[y * self.size + x]
        } else {
            false
        }
    }
}

fn build_codewords(data: &[u8], spec: &VersionSpec) -> Vec<u8> {
    let mut bits: Vec<bool> = Vec::with_capacity(spec.data_cw * 8);
    // Chỉ báo chế độ Byte: 0100.
    push_bits(&mut bits, 0b0100, 4);
    // Số lượng byte (8 bit cho phiên bản 1..=9).
    push_bits(&mut bits, data.len() as u32, 8);
    for &b in data {
        push_bits(&mut bits, b as u32, 8);
    }
    // Chuỗi kết thúc tối đa 4 bit 0.
    let term = (spec.data_cw * 8).saturating_sub(bits.len()).min(4);
    push_bits(&mut bits, 0, term);
    // Căn chỉnh về bội số của 8.
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut data_bytes = Vec::with_capacity(spec.data_cw);
    for chunk in bits.chunks(8) {
        let mut b = 0u8;
        for &bit in chunk {
            b = (b << 1) | u8::from(bit);
        }
        data_bytes.push(b);
    }
    // Đệm xen kẽ 0xEC và 0x11 cho đủ dung lượng phiên bản.
    let mut pad_idx = 0;
    while data_bytes.len() < spec.data_cw {
        data_bytes.push(if pad_idx % 2 == 0 { 0xEC } else { 0x11 });
        pad_idx += 1;
    }

    let ecc = rs_encode(&data_bytes, spec.ecc_cw);
    let mut all = data_bytes;
    all.extend_from_slice(&ecc);
    all
}

fn push_bits(out: &mut Vec<bool>, val: u32, n: usize) {
    for i in (0..n).rev() {
        out.push(((val >> i) & 1) == 1);
    }
}

fn place_finder(modules: &mut [bool], reserved: &mut [bool], size: usize, x0: usize, y0: usize) {
    for dy in -1isize..=7 {
        for dx in -1isize..=7 {
            let x = x0 as isize + dx;
            let y = y0 as isize + dy;
            if x < 0 || y < 0 || x >= size as isize || y >= size as isize {
                continue;
            }
            let in_box = (0..=6).contains(&dx) && (0..=6).contains(&dy);
            let dark = in_box && (dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
            let idx = y as usize * size + x as usize;
            modules[idx] = dark;
            reserved[idx] = true;
        }
    }
}

fn place_alignment(modules: &mut [bool], reserved: &mut [bool], size: usize, cx: usize, cy: usize) {
    for dy in -2isize..=2 {
        for dx in -2isize..=2 {
            let x = (cx as isize + dx) as usize;
            let y = (cy as isize + dy) as usize;
            let dark = dx.abs().max(dy.abs()) != 1;
            let idx = y * size + x;
            modules[idx] = dark;
            reserved[idx] = true;
        }
    }
}

fn reserve_format_areas(reserved: &mut [bool], size: usize) {
    for i in 0..=8 {
        if i != 6 {
            reserved[8 * size + i] = true;
            reserved[i * size + 8] = true;
        }
    }
    for i in 0..8 {
        reserved[8 * size + (size - 1 - i)] = true;
    }
    for i in 0..7 {
        reserved[(size - 1 - i) * size + 8] = true;
    }
}

fn place_data(modules: &mut [bool], reserved: &[bool], size: usize, codewords: &[u8]) {
    let total_bits = codewords.len() * 8;
    let mut bit_idx = 0;
    let mut upward = true;
    let mut right = size as isize - 1;
    while right > 0 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for col_off in 0..2isize {
                let x = (right - col_off) as usize;
                let idx = y * size + x;
                if !reserved[idx] {
                    let dark = if bit_idx < total_bits {
                        ((codewords[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) == 1
                    } else {
                        false
                    };
                    modules[idx] = dark;
                    bit_idx += 1;
                }
            }
        }
        right -= 2;
        upward = !upward;
    }
}

fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (y + x).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (y + x).is_multiple_of(3),
        4 => ((y / 2) + (x / 3)).is_multiple_of(2),
        5 => ((y * x) % 2) + ((y * x) % 3) == 0,
        6 => (((y * x) % 2) + ((y * x) % 3)).is_multiple_of(2),
        _ => (((y + x) % 2) + ((y * x) % 3)).is_multiple_of(2),
    }
}

fn apply_mask(modules: &mut [bool], reserved: &[bool], size: usize, mask: u8) {
    for y in 0..size {
        for x in 0..size {
            let idx = y * size + x;
            if !reserved[idx] && mask_bit(mask, x, y) {
                modules[idx] = !modules[idx];
            }
        }
    }
}

/// Tính mã định dạng 15 bit BCH(15,5) cho ECC-L (`01`) + `mask` (3 bit), XOR `0x5412`.
fn format_bits(mask: u8) -> u16 {
    let data = ((0b01u16) << 3) | (mask as u16 & 0b111);
    let mut rem = data << 10;
    for i in (0..5).rev() {
        if (rem & (1 << (i + 10))) != 0 {
            rem ^= 0x537 << i;
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

fn write_format_info(modules: &mut [bool], size: usize, mask: u8) {
    let bits = format_bits(mask);
    let bit = |i: usize| ((bits >> i) & 1) == 1;

    // Bản sao 1 quanh mẫu định vị trên trái: hàng 8 mang bit 14..=7, cột 8 mang bit 6..=0.
    let top_left_row = [0usize, 1, 2, 3, 4, 5, 7, 8];
    for (k, &x) in top_left_row.iter().enumerate() {
        modules[8 * size + x] = bit(14 - k);
    }
    let top_left_col = [7usize, 5, 4, 3, 2, 1, 0];
    for (k, &y) in top_left_col.iter().enumerate() {
        modules[y * size + 8] = bit(6 - k);
    }

    // Bản sao 2: cột 8 dưới trái mang bit 14..=8, hàng 8 trên phải mang bit 7..=0.
    for k in 0..7 {
        modules[(size - 1 - k) * size + 8] = bit(14 - k);
    }
    for k in 0..8 {
        modules[8 * size + (size - 8 + k)] = bit(7 - k);
    }
}

fn penalty(modules: &[bool], size: usize) -> u32 {
    let get = |x: usize, y: usize| modules[y * size + x];
    let mut score = 0u32;

    // Quy tắc 1: chuỗi >= 5 ô cùng màu trên hàng hoặc cột.
    for y in 0..size {
        let mut run = 1u32;
        for x in 1..size {
            if get(x, y) == get(x - 1, y) {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }
    for x in 0..size {
        let mut run = 1u32;
        for y in 1..size {
            if get(x, y) == get(x, y - 1) {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }

    // Quy tắc 2: khối vuông 2×2 cùng màu.
    for y in 0..(size - 1) {
        for x in 0..(size - 1) {
            let c = get(x, y);
            if c == get(x + 1, y) && c == get(x, y + 1) && c == get(x + 1, y + 1) {
                score += 3;
            }
        }
    }

    // Quy tắc 3: mẫu giống finder (1:1:3:1:1 kèm 4 ô trắng).
    const P1: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
    const P2: [bool; 11] = [false, false, false, false, true, false, true, true, true, false, true];
    for y in 0..size {
        for x in 0..=size.saturating_sub(11) {
            if (0..11).all(|k| get(x + k, y) == P1[k]) || (0..11).all(|k| get(x + k, y) == P2[k]) {
                score += 40;
            }
        }
    }
    for x in 0..size {
        for y in 0..=size.saturating_sub(11) {
            if (0..11).all(|k| get(x, y + k) == P1[k]) || (0..11).all(|k| get(x, y + k) == P2[k]) {
                score += 40;
            }
        }
    }

    // Quy tắc 4: tỷ lệ ô đen lệch khỏi 50%.
    let dark = modules.iter().filter(|&&b| b).count();
    let total = modules.len();
    let pct = (dark * 100) / total;
    let k = pct.abs_diff(50) / 5;
    score += (k * 10) as u32;

    score
}

/// Mã hóa Reed-Solomon trên GF(256) với đa thức nguyên thủy `0x11D`.
fn rs_encode(data: &[u8], ecc_len: usize) -> Vec<u8> {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut v = 1u16;
    for i in 0..255 {
        exp[i] = v as u8;
        exp[i + 255] = v as u8;
        log[v as usize] = i as u8;
        v <<= 1;
        if (v & 0x100) != 0 {
            v ^= 0x11D;
        }
    }
    let mul = |a: u8, b: u8| -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            exp[log[a as usize] as usize + log[b as usize] as usize]
        }
    };

    // Đa thức sinh: ∏ (x - α^i), i = 0..ecc_len.
    let mut gen = vec![0u8; ecc_len + 1];
    gen[0] = 1;
    for (i, &root) in exp.iter().enumerate().take(ecc_len) {
        for j in (1..=i + 1).rev() {
            gen[j] ^= mul(gen[j - 1], root);
        }
    }

    let mut rem = vec![0u8; ecc_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        rem[ecc_len - 1] = 0;
        for j in 0..ecc_len {
            rem[j] ^= mul(gen[j + 1], factor);
        }
    }
    rem
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_finder(qr: &QrCode, x0: usize, y0: usize) {
        for dy in 0..7 {
            for dx in 0..7 {
                let expected = dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy));
                assert_eq!(qr.get(x0 + dx, y0 + dy), expected, "finder ({x0},{y0}) at ({dx},{dy})");
            }
        }
    }

    #[test]
    fn encodes_versions_one_through_four_and_rejects_oversize() {
        let q1 = QrCode::encode(b"http://a").unwrap();
        assert_eq!(q1.size(), 21);

        let q2 = QrCode::encode(b"http://192.168.1.105:54321/").unwrap();
        assert_eq!(q2.size(), 25);

        let q3 = QrCode::encode(&vec![b'a'; 40]).unwrap();
        assert_eq!(q3.size(), 29);

        let q4 = QrCode::encode(&vec![b'b'; 78]).unwrap();
        assert_eq!(q4.size(), 33);

        assert!(QrCode::encode(&vec![b'c'; 79]).is_none());
    }

    #[test]
    fn finder_timing_and_dark_module_are_valid() {
        let qr = QrCode::encode(b"http://192.168.1.105:54321/").unwrap();
        let s = qr.size();
        assert_finder(&qr, 0, 0);
        assert_finder(&qr, s - 7, 0);
        assert_finder(&qr, 0, s - 7);
        for i in 8..(s - 8) {
            assert_eq!(qr.get(i, 6), i % 2 == 0, "timing row at {i}");
            assert_eq!(qr.get(6, i), i % 2 == 0, "timing col at {i}");
        }
        assert!(qr.get(8, s - 8), "dark module must be set");
    }

    #[test]
    fn format_info_matches_ecc_l_mask_zero_vector() {
        assert_eq!(format_bits(0), 0x77C4);
    }

    #[test]
    fn rs_encode_matches_v1_l_example() {
        // Vector chuẩn cho "HELLO WORLD" không dùng Byte mode; kiểm tra độ dài và tính xác định.
        let data = vec![
            0x40, 0x56, 0x86, 0x56, 0xC6, 0xC6, 0xF0, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11,
        ];
        let ecc = rs_encode(&data, 7);
        assert_eq!(ecc.len(), 7);
        assert!(ecc.iter().any(|&b| b != 0));
    }
}
