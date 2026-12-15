use super::binary::Reader;
use crate::{Error, Result};

/// A length-prefixed mask. Keep all bytes so newer bits cannot shift the fields
/// that follow the header, even when this reader does not know their meaning.
#[derive(Clone, Copy)]
pub(crate) struct Mask<'a>(&'a [u8]);

impl<'a> Mask<'a> {
    pub(crate) fn read(reader: &mut Reader<'a>) -> Result<Self> {
        let size = usize::from(reader.read_u8("mask byte count")?);
        Ok(Self(reader.read_bytes(size, "mask")?))
    }

    pub(crate) fn contains(self, bit: usize) -> bool {
        self.0
            .get(bit / 8)
            .is_some_and(|byte| byte & (1 << (bit % 8)) != 0)
    }

    pub(crate) fn read_if_present<T>(
        self,
        bit: usize,
        read: impl FnOnce() -> Result<T>,
    ) -> Result<Option<T>> {
        self.contains(bit).then(read).transpose()
    }

    pub(crate) fn low_u32(self) -> u32 {
        let mut bytes = [0; 4];
        let count = self.0.len().min(bytes.len());
        bytes[..count].copy_from_slice(&self.0[..count]);
        u32::from_le_bytes(bytes)
    }

    pub(crate) fn byte_count(self) -> u8 {
        self.0.len() as u8
    }

    pub(crate) fn bytes(self) -> &'a [u8] {
        self.0
    }

    pub(crate) fn has_other_bits(self, known: u32) -> bool {
        self.low_u32() & !known != 0 || self.0.iter().skip(4).any(|byte| *byte != 0)
    }

    pub(crate) fn explicit_flexible_offset(self, stored_offset: usize) -> Option<usize> {
        (stored_offset != 0 || self.0.iter().any(|byte| *byte != 0)).then_some(stored_offset)
    }
}

/// One native typed frame, split into independently bounded fixed and flexible
/// data. Neither decoder can consume bytes from the next frame or object hash.
pub(crate) struct Frame<'a> {
    pub(crate) kind: i16,
    pub(crate) properties: Mask<'a>,
    pub(crate) fields: Mask<'a>,
    pub(crate) fixed: &'a [u8],
    pub(crate) flexible: &'a [u8],
}

impl<'a> Frame<'a> {
    pub(crate) fn read(reader: &mut Reader<'a>) -> Result<Self> {
        let size = usize::try_from(reader.read_u32("frame size")?)
            .map_err(|_| Error::Format("frame size does not fit in memory".into()))?;
        if size < 12 {
            return Err(Error::Format(format!("invalid frame size {size}")));
        }
        let data = reader.read_bytes(size - 4, "frame data")?;
        let mut header = Reader::new(data, "frame header");
        let kind = header.read_i16("frame type")?;
        let flexible_offset = header.read_u32("flexible-data offset")? as usize;
        let properties = Mask::read(&mut header)?;
        let fields = Mask::read(&mut header)?;
        let fixed_end = fields
            .explicit_flexible_offset(flexible_offset)
            .unwrap_or(size);
        if fixed_end < header.position() + 4 || fixed_end > size {
            return Err(Error::Format(format!(
                "frame type {kind}: flexible-data offset {flexible_offset} is outside its data"
            )));
        }
        Ok(Self {
            kind,
            properties,
            fields,
            fixed: &data[header.position()..fixed_end - 4],
            flexible: &data[fixed_end - 4..],
        })
    }

    /// Validate and skip the remaining frames, returning whether any were present.
    pub(crate) fn skip_extensions(reader: &mut Reader<'a>) -> Result<bool> {
        let mut has_extensions = false;
        while reader.remaining() != 0 {
            Self::read(reader)?;
            has_extensions = true;
        }
        Ok(has_extensions)
    }

    pub(crate) fn expect_kind(&self, expected: i16) -> Result<()> {
        if self.kind != expected {
            return Err(Error::Format(format!(
                "expected frame type {expected}, found {}",
                self.kind
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_masks_and_data_stay_inside_their_frame() {
        // 18-byte header, three fixed bytes and two flexible bytes. The fifth
        // field-mask byte contains a future bit beyond a u32.
        let data = [
            23, 0, 0, 0, 1, 0, 21, 0, 0, 0, 1, 5, 5, 8, 0, 0, 0, 1, 10, 11, 12, 13, 14, 99,
        ];
        let mut reader = Reader::new(&data, "object");
        let frame = Frame::read(&mut reader).unwrap();
        frame.expect_kind(1).unwrap();
        assert!(frame.properties.contains(2));
        assert!(frame.fields.contains(32));
        assert_eq!(frame.fields.low_u32(), 8);
        assert_eq!(frame.fixed, [10, 11, 12]);
        assert_eq!(frame.flexible, [13, 14]);
        assert_eq!(reader.read_u8("next record").unwrap(), 99);
    }

    #[test]
    fn malformed_headers_cannot_borrow_from_the_next_frame() {
        let mut bytes = [0; 16];
        bytes[10] = 2;
        bytes[13] = 1;
        for (size, expected) in [
            (11_u32, "invalid frame size 11"),
            (
                12,
                "frame header: truncated mask at offset 0x7 (need 2 bytes, have 1)",
            ),
            (
                13,
                "frame header: truncated mask byte count at offset 0x9 (need 1 bytes, have 0)",
            ),
            (
                14,
                "frame header: truncated mask at offset 0xa (need 1 bytes, have 0)",
            ),
        ] {
            bytes[..4].copy_from_slice(&size.to_le_bytes());
            assert!(matches!(
                Frame::read(&mut Reader::new(&bytes, "object")),
                Err(Error::Format(message)) if message == expected
            ));
        }
    }

    #[test]
    fn rejects_flexible_offsets_outside_the_frame_data() {
        let mut bytes = [13, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 8];
        for offset in [0_u32, 12, 14, u32::MAX] {
            bytes[6..10].copy_from_slice(&offset.to_le_bytes());
            let expected =
                format!("frame type 1: flexible-data offset {offset} is outside its data");
            assert!(matches!(Frame::read(&mut Reader::new(&bytes, "object")),
                Err(Error::Format(message)) if message == expected));
        }
    }

    #[test]
    fn frame_without_flexible_fields_honors_an_explicit_offset() {
        let mut bytes = [14, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 42, 43];
        for (offset, fixed, flexible) in
            [(0_u32, &[42, 43][..], &[][..]), (13, &[42][..], &[43][..])]
        {
            bytes[6..10].copy_from_slice(&offset.to_le_bytes());
            let frame = Frame::read(&mut Reader::new(&bytes, "object")).unwrap();
            assert_eq!(frame.fixed, fixed);
            assert_eq!(frame.flexible, flexible);
            assert!(frame.expect_kind(0).is_err());
        }
    }
}
