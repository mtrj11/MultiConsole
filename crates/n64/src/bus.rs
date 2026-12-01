use crate::{Cartridge, Error};

pub const RAM_SIZE: usize = 8 * 1024 * 1024;

pub struct Bus {
    ram: Vec<u8>,
    cartridge: Option<Cartridge>,
}

impl Default for Bus {
    fn default() -> Self {
        Self {
            ram: vec![0; RAM_SIZE],
            cartridge: None,
        }
    }
}

impl Bus {
    pub fn insert_cartridge(&mut self, cartridge: Cartridge) {
        self.cartridge = Some(cartridge);
    }
    pub fn clear_ram(&mut self) {
        self.ram.fill(0);
    }

    // Only unmapped, sign-extended 32-bit KSEG0/KSEG1 addresses are accepted.
    // Zero-extended aliases are intentionally accepted for diagnostic convenience.
    fn physical(address: u64, write: bool) -> Result<usize, Error> {
        let low = address as u32;
        let upper = address >> 32;
        if (upper == 0 || upper == u32::MAX as u64) && (0x8000_0000..0xc000_0000).contains(&low) {
            Ok((low & 0x1fff_ffff) as usize)
        } else {
            Err(Error::Unmapped { address, write })
        }
    }

    fn aligned(address: u64, width: usize) -> Result<(), Error> {
        if address.is_multiple_of(width as u64) {
            Ok(())
        } else {
            Err(Error::Misaligned {
                address,
                alignment: width,
            })
        }
    }

    pub fn read<const N: usize>(&self, address: u64) -> Result<[u8; N], Error> {
        assert!([1, 2, 4, 8].contains(&N));
        Self::aligned(address, N)?;
        let physical = Self::physical(address, false)?;
        let bytes = if physical < RAM_SIZE {
            self.ram.get(physical..physical + N)
        } else if (0x1000_0000..0x1400_0000).contains(&physical) {
            let offset = physical - 0x1000_0000;
            self.cartridge
                .as_ref()
                .and_then(|cart| cart.bytes().get(offset..offset + N))
        } else {
            None
        };
        bytes
            .map(|slice| slice.try_into().unwrap())
            .ok_or(Error::Unmapped {
                address,
                write: false,
            })
    }

    pub fn write<const N: usize>(&mut self, address: u64, bytes: [u8; N]) -> Result<(), Error> {
        assert!([1, 2, 4, 8].contains(&N));
        Self::aligned(address, N)?;
        let physical = Self::physical(address, true)?;
        if (0x1000_0000..0x1400_0000).contains(&physical) {
            return Err(Error::ReadOnly { address });
        }
        let target = self
            .ram
            .get_mut(physical..physical + N)
            .ok_or(Error::Unmapped {
                address,
                write: true,
            })?;
        target.copy_from_slice(&bytes);
        Ok(())
    }

    /// Loads raw instructions into RAM; this is a debugger facility, not cartridge boot.
    pub fn load_program(&mut self, address: u64, bytes: &[u8]) -> Result<(), Error> {
        Self::aligned(address, 4)?;
        let offset = Self::physical(address, true)?;
        let end = offset
            .checked_add(bytes.len())
            .ok_or_else(|| Error::Program("program length overflow".into()))?;
        let target = self
            .ram
            .get_mut(offset..end)
            .ok_or_else(|| Error::Program("program does not fit in RDRAM".into()))?;
        target.copy_from_slice(bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_and_uncached_segments_alias_big_endian_ram() {
        let mut bus = Bus::default();
        bus.write(0xffff_ffff_8000_0100, 0x1234_5678u32.to_be_bytes())
            .unwrap();
        assert_eq!(
            bus.read::<4>(0xa000_0100).unwrap(),
            [0x12, 0x34, 0x56, 0x78]
        );
        assert_eq!(bus.read::<1>(0x8000_0101).unwrap(), [0x34]);
    }

    #[test]
    fn faults_instead_of_silently_aliasing_invalid_addresses() {
        let mut bus = Bus::default();
        assert!(matches!(
            bus.read::<4>(0x8000_0001),
            Err(Error::Misaligned { .. })
        ));
        for address in [
            0,
            0x0080_0000,
            0x8080_0000,
            0x8440_0000,
            0x0000_0001_8000_0000,
        ] {
            assert!(matches!(
                bus.read::<4>(address),
                Err(Error::Unmapped { .. })
            ));
        }
        assert!(matches!(
            bus.write(0xb000_0000, [0; 4]),
            Err(Error::ReadOnly { .. })
        ));
        assert!(bus.load_program(0x807f_fffc, &[0; 8]).is_err());
    }
}
