use std::io::{self, Read, Seek, SeekFrom};

use crate::end_tag::END_TAG_SIGNATURE;

const ZIP_END_RECORD_SIZE: usize = 22;
const MAX_TAIL_SIZE: usize = ZIP_END_RECORD_SIZE + u16::MAX as usize + 2 + u16::MAX as usize;
const MIN_END_TAG_SIZE: usize = 2 + END_TAG_SIGNATURE.len();

pub(crate) struct ArchiveTail {
    pub archive_length: u64,
    pub end_tag: Option<Vec<u8>>,
}

impl ArchiveTail {
    pub(crate) fn read(reader: &mut (impl Read + Seek)) -> io::Result<Self> {
        let file_length = reader.seek(SeekFrom::End(0))?;
        let tail_length = file_length.min(MAX_TAIL_SIZE as u64) as usize;
        let tail_start = file_length.saturating_sub(tail_length as u64);
        reader.seek(SeekFrom::Start(tail_start))?;
        let mut tail = vec![0; tail_length];
        reader.read_exact(&mut tail)?;
        reader.seek(SeekFrom::Start(0))?;

        for (offset, record) in tail.windows(ZIP_END_RECORD_SIZE).enumerate() {
            // Signature, disk numbers zero, this disk's entry count equal to the total.
            let &[
                b'P',
                b'K',
                5,
                6,
                0,
                0,
                0,
                0,
                d0,
                d1,
                t0,
                t1,
                s0,
                s1,
                s2,
                s3,
                o0,
                o1,
                o2,
                o3,
                c0,
                c1,
            ] = record
            else {
                continue;
            };
            if [d0, d1] != [t0, t1] {
                continue;
            }
            let directory_size = u32::from_le_bytes([s0, s1, s2, s3]);
            let directory_offset = u32::from_le_bytes([o0, o1, o2, o3]);
            if directory_size != u32::MAX
                && directory_offset != u32::MAX
                && u64::from(directory_size).saturating_add(u64::from(directory_offset))
                    > tail_start.saturating_add(offset as u64)
            {
                continue;
            }
            let comment_length = usize::from(u16::from_le_bytes([c0, c1]));
            let tag_start = offset
                .saturating_add(ZIP_END_RECORD_SIZE)
                .saturating_add(comment_length);
            let Some(tag) = tail.get(tag_start..) else {
                continue;
            };
            if tag.is_empty() {
                return Ok(Self {
                    archive_length: file_length,
                    end_tag: None,
                });
            }
            if tag.len() < MIN_END_TAG_SIZE {
                continue;
            }
            let &[l0, l1, ..] = tag else {
                continue;
            };
            let declared_size = usize::from(u16::from_le_bytes([l0, l1]));
            if declared_size + 2 != tag.len() && !tag.ends_with(END_TAG_SIGNATURE) {
                continue;
            }
            return Ok(Self {
                archive_length: tail_start.saturating_add(tag_start as u64),
                end_tag: Some(tag.to_vec()),
            });
        }
        Ok(Self {
            archive_length: file_length,
            end_tag: None,
        })
    }
}

pub(crate) struct ArchiveReader<R> {
    reader: R,
    length: u64,
    position: u64,
}

impl<R: Read + Seek> ArchiveReader<R> {
    pub(crate) fn new(mut reader: R, length: u64) -> io::Result<Self> {
        reader.seek(SeekFrom::Start(0))?;
        Ok(Self {
            reader,
            length,
            position: 0,
        })
    }
}

impl<R: Read> Read for ArchiveReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = (self.length.saturating_sub(self.position)).min(buffer.len() as u64) as usize;
        let read = self
            .reader
            .read(buffer.get_mut(..length).unwrap_or_default())?;
        self.position = self.position.saturating_add(read as u64);
        Ok(read)
    }
}

impl<R: Seek> Seek for ArchiveReader<R> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let position = match from {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.length.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        }
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "archive seek is out of range")
        })?;
        self.position = self.reader.seek(SeekFrom::Start(position))?;
        Ok(self.position)
    }
}
