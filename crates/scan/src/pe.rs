//! Reads the file version from a Windows PE image's VERSIONINFO resource. Handles PE32 and
//! PE32+ (32-bit and 64-bit). It only reads bytes; it never loads or runs the image.

use ogpm_manifest::Version;

const RT_VERSION: u32 = 16;
/// `VS_FIXEDFILEINFO.dwSignature`, stored little-endian.
const FIXED_SIGNATURE: [u8; 4] = [0xBD, 0x04, 0xEF, 0xFE];
const SUBDIRECTORY: u32 = 0x8000_0000;

/// The `FileVersion` in the image's fixed version info, or None if the image has none.
pub fn file_version(image: &[u8]) -> Option<Version> {
    if image.get(0..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(image, 0x3C)? as usize;
    if image.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let coff = pe + 4;
    let section_count = u16_at(image, coff + 2)? as usize;
    let optional_size = u16_at(image, coff + 16)? as usize;
    let optional = coff + 20;
    let directories = match u16_at(image, optional)? {
        0x10B => optional + 96,
        0x20B => optional + 112,
        _ => return None,
    };
    // Data directory 2 is the resource table.
    let resource_rva = u32_at(image, directories + 2 * 8)?;
    if resource_rva == 0 {
        return None;
    }

    let sections_at = optional + optional_size;
    let mut sections = Vec::with_capacity(section_count);
    for i in 0..section_count {
        let s = sections_at + i * 40;
        sections.push(Section {
            virtual_size: u32_at(image, s + 8)?,
            virtual_address: u32_at(image, s + 12)?,
            raw_size: u32_at(image, s + 16)?,
            raw_pointer: u32_at(image, s + 20)?,
        });
    }
    let offset_of = |rva: u32| -> Option<usize> {
        sections
            .iter()
            .find(|s| rva >= s.virtual_address && rva - s.virtual_address < s.virtual_size.max(s.raw_size))
            .map(|s| (rva - s.virtual_address + s.raw_pointer) as usize)
    };

    let rsrc = offset_of(resource_rva)?;
    // Resource tree: type (RT_VERSION), then name or id, then language. The leaf is a data entry.
    let (_, type_ref) = entries(image, rsrc)?.into_iter().find(|(id, _)| *id == RT_VERSION)?;
    if type_ref & SUBDIRECTORY == 0 {
        return None;
    }
    let (_, name_ref) = entries(image, rsrc + (type_ref & !SUBDIRECTORY) as usize)?.into_iter().next()?;
    if name_ref & SUBDIRECTORY == 0 {
        return None;
    }
    let (_, lang_ref) = entries(image, rsrc + (name_ref & !SUBDIRECTORY) as usize)?.into_iter().next()?;
    if lang_ref & SUBDIRECTORY != 0 {
        return None;
    }
    let data_entry = rsrc + lang_ref as usize;
    let data_rva = u32_at(image, data_entry)?;
    let data_size = u32_at(image, data_entry + 4)? as usize;
    let data = offset_of(data_rva)?;
    fixed_info(image.get(data..data.checked_add(data_size)?)?)
}

struct Section {
    virtual_size: u32,
    virtual_address: u32,
    raw_size: u32,
    raw_pointer: u32,
}

/// (name-or-id, offset) for each entry of the resource directory at `dir`.
fn entries(image: &[u8], dir: usize) -> Option<Vec<(u32, u32)>> {
    let named = u16_at(image, dir + 12)? as usize;
    let ids = u16_at(image, dir + 14)? as usize;
    (0..named + ids)
        .map(|i| {
            let e = dir + 16 + i * 8;
            Some((u32_at(image, e)?, u32_at(image, e + 4)?))
        })
        .collect()
}

fn fixed_info(blob: &[u8]) -> Option<Version> {
    let at = blob.windows(4).position(|w| w == FIXED_SIGNATURE)?;
    let ms = u32_at(blob, at + 8)?;
    let ls = u32_at(blob, at + 12)?;
    Some(Version::from_parts(vec![
        (ms >> 16) as u64,
        (ms & 0xFFFF) as u64,
        (ls >> 16) as u64,
        (ls & 0xFFFF) as u64,
    ]))
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
