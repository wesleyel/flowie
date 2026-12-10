//! Style flags for the embedded KaTeX faces.
//!
//! The KaTeX TrueType files leave `OS/2.fsSelection` at `REGULAR` and `head.macStyle` at 0 for every
//! face, Italic and Bold included. Text systems that pick a face from those flags (cosmic-text /
//! fontdb, used by GPUI on the web and Linux) then see `KaTeX_Main` Regular and Italic as the
//! same face and may draw upright glyphs from the Italic file. Core Text reads the name table and is
//! unaffected, but correct flags help every platform.

use std::borrow::Cow;

const FS_ITALIC: u16 = 1 << 0;
const FS_BOLD: u16 = 1 << 5;
const FS_REGULAR: u16 = 1 << 6;
const MAC_BOLD: u16 = 1 << 0;
const MAC_ITALIC: u16 = 1 << 1;
const CHECKSUM_MAGIC: u32 = 0xB1B0_AFBA;

/// Return `bytes` with italic/bold style flags set from the face suffix of `file_name`
/// (`KaTeX_Main-BoldItalic.ttf` → bold + italic). Regular faces, and files whose tables cannot be
/// found, are returned unchanged.
pub(crate) fn with_style_flags(file_name: &str, bytes: Cow<'static, [u8]>) -> Cow<'static, [u8]> {
    let face = file_name.trim_end_matches(".ttf").rsplit_once('-').map_or("Regular", |(_, face)| face);
    let (bold, italic) = (face.contains("Bold"), face.contains("Italic"));
    if !bold && !italic {
        return bytes;
    }
    let mut data = bytes.into_owned();
    patch(&mut data, bold, italic);
    Cow::Owned(data)
}

fn patch(data: &mut [u8], bold: bool, italic: bool) -> Option<()> {
    let os2 = table(data, *b"OS/2")?;
    let head = table(data, *b"head")?;
    if os2.len < 64 || head.len < 54 {
        return None;
    }

    let mut fs_selection = read_u16(data, os2.offset + 62)? & !FS_REGULAR;
    let mut mac_style = read_u16(data, head.offset + 44)?;
    if bold {
        fs_selection |= FS_BOLD;
        mac_style |= MAC_BOLD;
    }
    if italic {
        fs_selection |= FS_ITALIC;
        mac_style |= MAC_ITALIC;
    }
    write_u16(data, os2.offset + 62, fs_selection)?;
    write_u16(data, head.offset + 44, mac_style)?;

    // Keep the font valid for strict loaders: refresh both table checksums (head's is computed with
    // checkSumAdjustment zeroed) and then the whole-file adjustment.
    write_u32(data, head.offset + 8, 0)?;
    let os2_sum = checksum(data.get(os2.offset..os2.offset + os2.len)?);
    let head_sum = checksum(data.get(head.offset..head.offset + head.len)?);
    write_u32(data, os2.record + 4, os2_sum)?;
    write_u32(data, head.record + 4, head_sum)?;
    let adjustment = CHECKSUM_MAGIC.wrapping_sub(checksum(data));
    write_u32(data, head.offset + 8, adjustment)
}

struct Table {
    /// Offset of the table's 16-byte directory record.
    record: usize,
    offset: usize,
    len: usize,
}

fn table(data: &[u8], tag: [u8; 4]) -> Option<Table> {
    let count = usize::from(read_u16(data, 4)?);
    (0..count).map(|i| 12 + 16 * i).find_map(|record| {
        if data.get(record..record + 4)? != tag {
            return None;
        }
        let offset = read_u32(data, record + 8)? as usize;
        let len = read_u32(data, record + 12)? as usize;
        (offset.checked_add(len)? <= data.len()).then_some(Table { record, offset, len })
    })
}

/// OpenType checksum: the wrapping sum of big-endian `u32`s, zero-padding the tail.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn read_u16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn write_u16(data: &mut [u8], at: usize, value: u16) -> Option<()> {
    data.get_mut(at..at + 2)?.copy_from_slice(&value.to_be_bytes());
    Some(())
}

fn write_u32(data: &mut [u8], at: usize, value: u32) -> Option<()> {
    data.get_mut(at..at + 4)?.copy_from_slice(&value.to_be_bytes());
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{font_bytes, FONT_FILES};

    fn styled(name: &str) -> Cow<'static, [u8]> {
        with_style_flags(name, font_bytes(name).expect("embedded font"))
    }

    #[test]
    fn faces_report_the_style_in_their_file_name() {
        for name in FONT_FILES {
            let bytes = styled(name);
            let face = ttf_parser::Face::parse(&bytes, 0).expect("patched font parses");
            assert_eq!(face.is_italic(), name.contains("Italic"), "{name} italic flag");
            assert_eq!(face.is_bold(), name.contains("Bold"), "{name} bold flag");
            let os2 = table(&bytes, *b"OS/2").expect("OS/2 table");
            let regular = read_u16(&bytes, os2.offset + 62).expect("fsSelection") & FS_REGULAR != 0;
            assert_eq!(regular, !name.contains("Italic") && !name.contains("Bold"), "{name} regular flag");
        }
    }

    #[test]
    fn regular_faces_are_left_untouched() {
        assert!(matches!(styled("KaTeX_Main-Regular.ttf"), Cow::Borrowed(_)));
        assert!(matches!(styled("KaTeX_Size1-Regular.ttf"), Cow::Borrowed(_)));
    }

    #[test]
    fn patched_faces_keep_valid_checksums() {
        for name in ["KaTeX_Main-Italic.ttf", "KaTeX_Main-BoldItalic.ttf", "KaTeX_SansSerif-Bold.ttf"] {
            let data = styled(name);
            assert_eq!(checksum(&data), CHECKSUM_MAGIC, "{name} whole-file checksum");
            for tag in [*b"OS/2", *b"head"] {
                let t = table(&data, tag).expect("table present");
                let mut body = data[t.offset..t.offset + t.len].to_vec();
                if tag == *b"head" {
                    body[8..12].fill(0);
                }
                assert_eq!(read_u32(&data, t.record + 4), Some(checksum(&body)), "{name} table checksum");
            }
        }
    }
}
