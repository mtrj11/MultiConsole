//! Cartridge byte-order normalization and header inspection. No boot emulation.
use crate::Error;

pub const MAX_ROM_SIZE: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteOrder {
    BigEndian,
    ByteSwapped,
    LittleEndian,
}

impl std::fmt::Display for ByteOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::BigEndian => "big-endian (.z64)",
            Self::ByteSwapped => "byte-swapped (.v64)",
            Self::LittleEndian => "little-endian (.n64)",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Header {
    pub title: String,
    pub entry_point: u32,
    pub crc1: u32,
    pub crc2: u32,
    pub country_code: u8,
    pub revision: u8,
}

#[derive(Debug, Clone)]
pub struct Cartridge {
    bytes: Vec<u8>,
    pub source_order: ByteOrder,
    pub header: Header,
}

impl Cartridge {
    pub fn parse(mut bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() < 0x40 || bytes.len() > MAX_ROM_SIZE || !bytes.len().is_multiple_of(4) {
            return Err(Error::Cartridge(
                "expected 64 bytes to 64 MiB, with a length divisible by four".into(),
            ));
        }
        let source_order = match bytes[..4] {
            [0x80, 0x37, 0x12, 0x40] => ByteOrder::BigEndian,
            [0x37, 0x80, 0x40, 0x12] => ByteOrder::ByteSwapped,
            [0x40, 0x12, 0x37, 0x80] => ByteOrder::LittleEndian,
            _ => return Err(Error::Cartridge("unrecognized byte-order signature".into())),
        };
        match source_order {
            ByteOrder::BigEndian => {}
            ByteOrder::ByteSwapped => bytes
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .for_each(|chunk| chunk.reverse()),
            ByteOrder::LittleEndian => bytes
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|chunk| chunk.reverse()),
        }
        let word = |offset| u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap());
        // Untrusted titles must not inject terminal escape/control sequences.
        let title: String = bytes[0x20..0x34]
            .iter()
            .map(|&b| {
                if b.is_ascii_graphic() || b == b' ' {
                    b as char
                } else {
                    ' '
                }
            })
            .collect();
        let header = Header {
            title: title.trim().to_owned(),
            entry_point: word(0x08),
            crc1: word(0x10),
            crc2: word(0x14),
            country_code: bytes[0x3e],
            revision: bytes[0x3f],
        };
        Ok(Self {
            bytes,
            source_order,
            header,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut bytes = vec![0; 0x1000];
        bytes[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        bytes[8..12].copy_from_slice(&0x8000_0400u32.to_be_bytes());
        bytes[0x20..0x24].copy_from_slice(b"TEST");
        bytes
    }

    #[test]
    fn normalizes_all_three_formats_without_using_extensions() {
        let original = fixture();
        for (width, order) in [
            (1, ByteOrder::BigEndian),
            (2, ByteOrder::ByteSwapped),
            (4, ByteOrder::LittleEndian),
        ] {
            let mut bytes = original.clone();
            bytes
                .chunks_exact_mut(width)
                .for_each(|chunk| chunk.reverse());
            let cart = Cartridge::parse(bytes).unwrap();
            assert_eq!(cart.bytes(), original);
            assert_eq!(cart.source_order, order);
            assert_eq!(cart.header.title, "TEST");
            assert_eq!(cart.header.entry_point, 0x8000_0400);
        }
    }

    #[test]
    fn rejects_bad_headers_and_lengths() {
        for length in 0..64 {
            assert!(Cartridge::parse(vec![0; length]).is_err());
        }
        assert!(Cartridge::parse(vec![0; 64]).is_err());
        let mut bytes = fixture();
        bytes.pop();
        assert!(Cartridge::parse(bytes).is_err());
    }

    #[test]
    fn sanitizes_titles() {
        let mut bytes = fixture();
        bytes[0x20] = 0x1b;
        assert!(!Cartridge::parse(bytes)
            .unwrap()
            .header
            .title
            .contains('\u{1b}'));
    }
}
