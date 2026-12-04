use crate::{IrError, SectionId};

pub const MAGIC: [u8; 8] = *b"SUBLIR\0\0";
pub const FORMAT_VERSION: u16 = 1;

const HEADER_LEN: usize = 24;
const DIR_ENTRY_LEN: usize = 22;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContainerMeta {
    pub format: u16,
    pub schema: u64,
    pub flags: u32,
}

/// Serialize sections into the binary container:
///
/// ```text
/// magic "SUBLIR\0\0" | format u16 | schema u64 | flags u32 | count u16
/// [ id u16 | offset u64 | len u64 | crc32 u32 ] * count
/// payload bytes, in the same order as the directory
/// ```
pub fn write(sections: &[(SectionId, Vec<u8>)], schema: u64, flags: u32) -> Vec<u8> {
    assert!(sections.len() <= u16::MAX as usize, "too many IR sections");

    let count = sections.len();
    let dir_len = HEADER_LEN + DIR_ENTRY_LEN * count;
    let payload_len: usize = sections.iter().map(|(_, data)| data.len()).sum();

    let mut out = Vec::with_capacity(dir_len + payload_len);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&schema.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());

    let mut offset = dir_len as u64;
    let mut directory = Vec::with_capacity(DIR_ENTRY_LEN * count);
    for (id, data) in sections {
        directory.extend_from_slice(&(*id as u16).to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(&(data.len() as u64).to_le_bytes());
        directory.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
        offset += data.len() as u64;
    }
    out.extend_from_slice(&directory);

    for (_, data) in sections {
        out.extend_from_slice(data);
    }
    out
}

pub type SectionSlice<'a> = (SectionId, &'a [u8]);

pub fn read(bytes: &[u8]) -> Result<(ContainerMeta, Vec<SectionSlice<'_>>), IrError> {
    if bytes.len() < HEADER_LEN {
        return Err(IrError::Corrupt("truncated container header"));
    }
    if bytes[0..8] != MAGIC {
        return Err(IrError::BadMagic);
    }

    let format = u16::from_le_bytes([bytes[8], bytes[9]]);
    if format != FORMAT_VERSION {
        return Err(IrError::FormatMismatch {
            found: format,
            expected: FORMAT_VERSION,
        });
    }

    let schema = u64::from_le_bytes(
        bytes[10..18]
            .try_into()
            .map_err(|_| IrError::Corrupt("bad schema field"))?,
    );
    let flags = u32::from_le_bytes(
        bytes[18..22]
            .try_into()
            .map_err(|_| IrError::Corrupt("bad flags field"))?,
    );
    let count = u16::from_le_bytes([bytes[22], bytes[23]]) as usize;

    let dir_end = HEADER_LEN
        .checked_add(
            DIR_ENTRY_LEN
                .checked_mul(count)
                .ok_or(IrError::Corrupt("section count overflow"))?,
        )
        .ok_or(IrError::Corrupt("section directory overflow"))?;
    if bytes.len() < dir_end {
        return Err(IrError::Corrupt("truncated section directory"));
    }

    let mut sections = Vec::with_capacity(count);
    for index in 0..count {
        let base = HEADER_LEN + index * DIR_ENTRY_LEN;
        let raw_id = u16::from_le_bytes([bytes[base], bytes[base + 1]]);
        let offset = u64::from_le_bytes(
            bytes[base + 2..base + 10]
                .try_into()
                .map_err(|_| IrError::Corrupt("bad section offset"))?,
        ) as usize;
        let len = u64::from_le_bytes(
            bytes[base + 10..base + 18]
                .try_into()
                .map_err(|_| IrError::Corrupt("bad section length"))?,
        ) as usize;
        let checksum = u32::from_le_bytes(
            bytes[base + 18..base + 22]
                .try_into()
                .map_err(|_| IrError::Corrupt("bad section checksum"))?,
        );

        if offset < dir_end {
            return Err(IrError::Corrupt("section overlaps directory"));
        }
        let end = offset
            .checked_add(len)
            .ok_or(IrError::Corrupt("section range overflow"))?;
        if end > bytes.len() {
            return Err(IrError::Corrupt("section out of bounds"));
        }

        let data = &bytes[offset..end];
        if crc32fast::hash(data) != checksum {
            return Err(IrError::Corrupt("section checksum mismatch"));
        }

        let id = SectionId::from_u16(raw_id).ok_or(IrError::UnknownSection(raw_id))?;
        sections.push((id, data));
    }

    Ok((
        ContainerMeta {
            format,
            schema,
            flags,
        },
        sections,
    ))
}
