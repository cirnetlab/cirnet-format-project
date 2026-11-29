//! Shared preflight and indexing for single-disk portable ZIP32 containers.
use crate::{
    Error, ProjectPath, Result,
    error::{check_limit, io},
    path::unique_paths,
};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
};
use zip::{CompressionMethod, ZipArchive};

fn word(bytes: &[u8], start: usize) -> u16 {
    u16::from_le_bytes([bytes[start], bytes[start + 1]])
}

fn long(bytes: &[u8], start: usize) -> u32 {
    u32::from_le_bytes([
        bytes[start],
        bytes[start + 1],
        bytes[start + 2],
        bytes[start + 3],
    ])
}

fn read_header(reader: &mut (impl Read + Seek), at: u64, bytes: &mut [u8]) -> Result<()> {
    reader
        .seek(SeekFrom::Start(at))
        .and_then(|_| reader.read_exact(bytes))
        .map_err(|error| io("ZIP record", error))
}

// Validate profile boundaries before the library allocates and indexes the directory.
// In particular, the reported count must describe the entire central directory.
fn check_zip_records(
    reader: &mut (impl Read + Seek),
    start: u64,
    end: u64,
    count: usize,
    strict: bool,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<()> {
    let mut next = start;
    let mut central = [0u8; 46];
    let mut local = [0u8; 30];
    let mut central_name = [0u8; 240];
    let mut local_name = [0u8; 240];
    let mut ranges = Vec::with_capacity(count);
    for _ in 0..count {
        check()?;
        if next + central.len() as u64 > end {
            return Err(Error::Package("truncated central directory entry".into()));
        }
        read_header(reader, next, &mut central)?;
        let name_len = usize::from(word(&central, 28));
        let local_start = u64::from(long(&central, 42));
        let compressed = u64::from(long(&central, 20));
        let compressed_end = local_start + local.len() as u64 + name_len as u64 + compressed;
        if &central[..4] != b"PK\x01\x02"
            || word(&central, 34) != 0
            || word(&central, 8) & !0x0806 != 0
            || (strict
                && (word(&central, 30) != 0
                    || word(&central, 32) != 0
                    || word(&central, 6) > 20
                    || (word(&central, 10) == 0 && word(&central, 8) & 6 != 0)))
            || !(1..=central_name.len()).contains(&name_len)
            || compressed_end > start
        {
            return Err(Error::Package("invalid central directory entry".into()));
        }
        let next_entry = next
            + central.len() as u64
            + name_len as u64
            + u64::from(word(&central, 30))
            + u64::from(word(&central, 32));
        if next_entry > end {
            return Err(Error::Package(
                "central directory entry exceeds its bounds".into(),
            ));
        }
        reader
            .read_exact(&mut central_name[..name_len])
            .map_err(|error| io("ZIP central name", error))?;
        read_header(reader, local_start, &mut local)?;
        if &local[..4] != b"PK\x03\x04"
            || usize::from(word(&local, 26)) != name_len
            || word(&local, 6) != word(&central, 8)
            || word(&local, 8) != word(&central, 10)
            || (strict && (word(&local, 28) != 0 || word(&local, 4) != word(&central, 6)))
            || local[14..26] != central[16..28]
            || compressed_end + u64::from(word(&local, 28)) > start
        {
            return Err(Error::Package(
                "conflicting or out-of-bounds local ZIP header".into(),
            ));
        }
        reader
            .read_exact(&mut local_name[..name_len])
            .map_err(|error| io("ZIP local name", error))?;
        if local_name[..name_len] != central_name[..name_len] {
            return Err(Error::Package("local and central ZIP names differ".into()));
        }
        ranges.push((local_start, compressed_end + u64::from(word(&local, 28))));
        next = next_entry;
    }
    if next != end {
        return Err(Error::Package(
            "ZIP central directory has unreported records".into(),
        ));
    }
    ranges.sort_unstable();
    let mut local_end = 0;
    for (offset, end) in ranges {
        if offset != local_end {
            return Err(Error::Package(
                "overlapping or undeclared local ZIP data".into(),
            ));
        }
        local_end = end;
    }
    if local_end != start {
        return Err(Error::Package(
            "undeclared data before the central directory".into(),
        ));
    }
    Ok(())
}

// Limit the central directory before the ZIP library builds its in-memory index.
// Both profiles accept canonical end records with no comment, split volumes, or ZIP64.
fn preflight(
    mut reader: impl Read + Seek,
    limits: &ArchiveLimits,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<(usize, u64)> {
    check()?;
    let len = reader
        .seek(SeekFrom::End(0))
        .map_err(|error| io("ZIP size", error))?;
    check_limit(
        "ZIP bytes",
        len,
        limits.max_archive_bytes.min(ZIP32_MAX_BYTES),
    )?;
    if len < 22 {
        return Err(Error::Package("truncated ZIP end record".into()));
    }
    reader
        .seek(SeekFrom::End(-22))
        .map_err(|error| io("ZIP end record", error))?;
    let mut end = [0u8; 22];
    reader
        .read_exact(&mut end)
        .map_err(|error| io("ZIP end record", error))?;
    let entries = word(&end, 10) as usize;
    if &end[..4] != b"PK\x05\x06"
        || word(&end, 4) != 0
        || word(&end, 6) != 0
        || word(&end, 8) != word(&end, 10)
        || word(&end, 20) != 0
        || entries as u64 * 46 > u64::from(long(&end, 12))
        || u64::from(long(&end, 12)) + u64::from(long(&end, 16)) != len - 22
    {
        return Err(Error::Package(
            "expected a single-disk, comment-free ZIP32 directory".into(),
        ));
    }
    check_limit(
        "ZIP directory bytes",
        long(&end, 12).into(),
        limits.max_directory_bytes,
    )?;
    check_limit(
        "ZIP members",
        entries as u64,
        limits.max_members.min(ZIP32_MAX_MEMBERS),
    )?;
    check_zip_records(
        &mut reader,
        u64::from(long(&end, 16)),
        len - 22,
        entries,
        limits.strict,
        check,
    )?;
    Ok((entries, len))
}

pub(crate) const ZIP32_MAX_BYTES: u64 = u32::MAX as u64 - 1;
pub(crate) const ZIP32_MAX_MEMBERS: u64 = 65_534;

pub(crate) struct ArchiveLimits {
    pub(crate) max_archive_bytes: u64,
    pub(crate) max_directory_bytes: u64,
    pub(crate) max_members: u64,
    pub(crate) max_member_bytes: u64,
    pub(crate) max_compression_ratio: u64,
    pub(crate) strict: bool,
}

pub(crate) struct Member {
    pub(crate) index: usize,
    pub(crate) bytes: u64,
    pub(crate) compression: zip::CompressionMethod,
}

pub(crate) struct IndexedArchive<R> {
    pub(crate) zip: ZipArchive<R>,
    pub(crate) members: BTreeMap<ProjectPath, Member>,
    pub(crate) bytes: u64,
}

pub(crate) fn open<R: Read + Seek>(
    mut reader: R,
    limits: &ArchiveLimits,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<IndexedArchive<R>> {
    let (count, bytes) = preflight(&mut reader, limits, check)?;
    check()?;
    let mut zip = ZipArchive::new(reader).map_err(zip_error)?;
    if zip.len() != count
        || zip.offset() != 0
        || zip.has_overlapping_entries().map_err(zip_error)?
    {
        return Err(Error::Package(
            "duplicate or overlapping ZIP entries".into(),
        ));
    }
    let mut members = BTreeMap::new();
    for index in 0..zip.len() {
        check()?;
        let entry = zip.by_index_raw(index).map_err(zip_error)?;
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| Error::Package("non-UTF-8 ZIP name".into()))?;
        let name = ProjectPath::new(name)?;
        if !entry.is_file()
            || entry.encrypted()
            || entry
                .unix_mode()
                .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000) || mode & 0o7000 != 0)
            || !matches!(
                entry.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(Error::Package(format!("unsupported ZIP member {name}")));
        }
        if entry.compression() == CompressionMethod::Stored
            && entry.compressed_size() != entry.size()
        {
            return Err(Error::Integrity(format!(
                "inconsistent stored size for {name}"
            )));
        }
        let ratio_bound = entry
            .compressed_size()
            .saturating_mul(limits.max_compression_ratio);
        check_limit("ZIP expansion ratio", entry.size(), ratio_bound)?;
        check_limit("ZIP member bytes", entry.size(), limits.max_member_bytes)?;
        if members
            .insert(
                name,
                Member {
                    bytes: entry.size(),
                    index,
                    compression: entry.compression(),
                },
            )
            .is_some()
        {
            return Err(Error::Package("duplicate ZIP entries".into()));
        }
    }
    unique_paths(members.keys())?;
    Ok(IndexedArchive {
        zip,
        members,
        bytes,
    })
}

pub(crate) fn zip_error(error: zip::result::ZipError) -> Error {
    Error::Package(error.to_string())
}
