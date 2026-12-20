//! Minimal PE resource reader: extracts VS_FIXEDFILEINFO (FileVersion) from a
//! Windows executable without external dependencies.

struct Pe<'a> {
    b: &'a [u8],
}

impl<'a> Pe<'a> {
    fn u16(&self, off: usize) -> Option<u16> {
        self.b
            .get(off..off + 2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&self, off: usize) -> Option<u32> {
        self.b
            .get(off..off + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64(&self, off: usize) -> Option<u64> {
        self.b
            .get(off..off + 8)
            .map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
    }
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

/// Returns the 4-part file version from the PE's RT_VERSION resource.
pub fn pe_file_version(bytes: &[u8]) -> Option<[u16; 4]> {
    let p = Pe { b: bytes };
    if p.b.get(0..2)? != b"MZ" {
        return None;
    }
    let pe_off = p.u32(0x3c)? as usize;
    if p.b.get(pe_off..pe_off + 4)? != b"PE\0\0" {
        return None;
    }
    let coff = pe_off + 4;
    let num_sections = p.u16(coff + 2)? as usize;
    let opt_size = p.u16(coff + 16)? as usize;
    let opt = coff + 20;
    let magic = p.u16(opt)?;
    let (dd_off, num_dd_off) = match magic {
        0x10b => (opt + 96, opt + 92),   // PE32
        0x20b => (opt + 112, opt + 108), // PE32+
        _ => return None,
    };
    let num_dd = p.u32(num_dd_off)? as usize;
    if num_dd <= 2 {
        return None;
    }
    let res_rva = p.u32(dd_off + 2 * 8)?;
    let res_size = p.u32(dd_off + 2 * 8 + 4)?;
    if res_rva == 0 || res_size == 0 {
        return None;
    }
    let sections = opt + opt_size;
    let rva_to_off = |rva: u32| -> Option<usize> {
        for i in 0..num_sections {
            let s = sections + i * 40;
            let va = p.u32(s + 12)?;
            let vsize = p.u32(s + 8)?;
            let raw_size = p.u32(s + 16)?;
            let raw_ptr = p.u32(s + 20)?;
            let span = vsize.max(raw_size);
            if rva >= va && rva < va.checked_add(span)? {
                return Some((raw_ptr + (rva - va)) as usize);
            }
        }
        None
    };

    // Resource directory: type (level 0), name/id (level 1), lang (level 2) -> data entry.
    let base = rva_to_off(res_rva)?;
    let find_entry = |dir_off: usize, want_named: Option<u32>| -> Option<(bool, usize)> {
        let n_named = p.u16(dir_off + 12)? as usize;
        let n_id = p.u16(dir_off + 14)? as usize;
        let total = n_named + n_id;
        for i in 0..total {
            let e = dir_off + 16 + i * 8;
            let name = p.u32(e)?;
            let off = p.u32(e + 4)?;
            let is_named = name & 0x8000_0000 != 0;
            let id = if is_named { 0 } else { name };
            let matched = match want_named {
                Some(w) => !is_named && id == w,
                None => i == 0,
            };
            if matched {
                return Some((off & 0x8000_0000 != 0, (off & 0x7fff_ffff) as usize));
            }
        }
        None
    };
    // All entry offsets are relative to the resource directory base.
    let (_, l1_rel) = find_entry(base, Some(16))?; // RT_VERSION
    let l1 = base + l1_rel;
    let (_, l2_rel) = find_entry(l1, None)?;
    let l2 = base + l2_rel;
    let (_, data_rel) = find_entry(l2, None)?;
    let data_entry = base + data_rel;
    let data_rva = p.u32(data_entry)?;
    let data_off = rva_to_off(data_rva)?;
    let mut i = 0usize;
    if data_off >= bytes.len() {
        return None;
    }
    let available = bytes.len() - data_off;
    // Scan for VS_FIXEDFILEINFO signature within the version block.
    while i + 52 <= available {
        if p.u32(data_off + i) == Some(0xFEEF_04BD) {
            let ms = p.u32(data_off + i + 8)?;
            let ls = p.u32(data_off + i + 12)?;
            return Some([
                (ms >> 16) as u16,
                (ms & 0xffff) as u16,
                (ls >> 16) as u16,
                (ls & 0xffff) as u16,
            ]);
        }
        i += 4;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_pe_with_version() {
        // Minimal PE32 with one section and an RT_VERSION resource.
        let mut b = vec![0u8; 0x400];
        b[0..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        let coff = 0x44;
        b[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes()); // sections
        b[coff + 16..coff + 18].copy_from_slice(&224u16.to_le_bytes()); // opt size
        let opt = coff + 20;
        b[opt..opt + 2].copy_from_slice(&0x10bu16.to_le_bytes()); // PE32
        b[opt + 92..opt + 96].copy_from_slice(&16u32.to_le_bytes());
        // data dir 2 (resource): rva 0x1000, size 0x200
        b[opt + 96 + 16..opt + 96 + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        b[opt + 96 + 20..opt + 96 + 24].copy_from_slice(&0x200u32.to_le_bytes());
        let sec = opt + 224;
        // name, vsize, va, rawsize, rawptr
        b[sec + 8..sec + 12].copy_from_slice(&0x400u32.to_le_bytes());
        b[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        b[sec + 16..sec + 20].copy_from_slice(&0x400u32.to_le_bytes());
        b[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes());
        let raw = 0x200usize; // rva 0x1000
        let w16 = |b: &mut [u8], o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        let w32 = |b: &mut [u8], o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        // level 0: one id entry (type 16) -> subdir at rel 0x20
        w16(&mut b, raw + 14, 1);
        w16(&mut b, raw + 16, 16);
        w32(&mut b, raw + 20, 0x8000_0020);
        // level 1: one entry -> subdir rel 0x40
        w16(&mut b, raw + 0x20 + 14, 1);
        w32(&mut b, raw + 0x20 + 16, 1);
        w32(&mut b, raw + 0x20 + 20, 0x8000_0040);
        // level 2: one entry -> data entry rel 0x60
        w16(&mut b, raw + 0x40 + 14, 1);
        w32(&mut b, raw + 0x40 + 16, 0x409);
        w32(&mut b, raw + 0x40 + 20, 0x8000_0060);
        // data entry: rva 0x1100, size 0x80 (rva->raw: raw + 0x100)
        w32(&mut b, raw + 0x60, 0x1100);
        w32(&mut b, raw + 0x64, 0x80);
        let v = raw + 0x100 + 8;
        w32(&mut b, v, 0xFEEF_04BD);
        w32(&mut b, v + 8, (1 << 16) | 108);
        w32(&mut b, v + 12, (349 << 16) | 1020);
        assert_eq!(pe_file_version(&b), Some([1, 108, 349, 1020]));
    }
}
