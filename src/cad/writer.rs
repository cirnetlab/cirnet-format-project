use super::{
    BlobRef, CONTAINER_ENTRY, CONTAINER_FORMAT, CONTAINER_VERSION, CacheIdentity, CacheKind,
    CacheMetadata, CadLimits, CadMetadata, CadSchema, ContainerMetadata, DOCUMENT_ENTRY,
    validate_blob_size, validate_document, validate_schema,
};
use crate::{
    Digest, Error, ProjectPath, Result, archive,
    error::{check_limit, io},
    integrity::transfer,
    json,
};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    io::{Read, Seek, SeekFrom, Write},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// A source for one declared required blob. Digests and lengths are checked as
/// the writer streams each distinct payload. Duplicate references use the first
/// source that declares that digest and encoding.
pub struct BlobSource<'a> {
    pub reference: BlobRef,
    pub bytes: &'a mut dyn Read,
}

/// Optional owner-derived data. Format Core generates both storage bindings and
/// the sidecar; the caller supplies the expected payload digest and identity.
pub struct CacheSource<'a> {
    pub kind: CacheKind,
    pub identity: CacheIdentity,
    pub sha256: Digest,
    pub length: u64,
    pub bytes: &'a mut dyn Read,
}

pub struct CadDesign<'a> {
    pub schema: &'a CadSchema,
    pub document: &'a [u8],
    pub blobs: &'a mut [BlobSource<'a>],
    pub caches: &'a mut [CacheSource<'a>],
}

/// Write a deterministic stored ZIP32 to an empty seekable target.
/// Use a staged target and discard it on error.
pub fn write<W: Write + Seek>(
    mut target: W,
    design: CadDesign<'_>,
    limits: &CadLimits,
) -> Result<W> {
    check_limit("CAD ZIP expansion ratio", 1, limits.max_compression_ratio)?;
    validate_schema(design.schema)?;
    validate_document(design.document, limits)?;
    let blobs = select_blobs(design.blobs, limits)?;
    let metadata = CadMetadata {
        schema: design.schema.clone(),
        document_sha256: Digest::of(design.document),
        required_blobs: blobs
            .values()
            .map(|&index| design.blobs[index].reference.clone())
            .collect(),
    };
    let container = json::write(
        &ContainerMetadata {
            format: CONTAINER_FORMAT,
            format_version: CONTAINER_VERSION,
            metadata: &metadata,
        },
        &limits.json(limits.max_container_metadata_bytes),
    )?;
    let caches = select_caches(design.caches, &metadata, limits)?;

    let mut budget = WriteBudget::default();
    budget.add(CONTAINER_ENTRY, container.len() as u64);
    budget.add(DOCUMENT_ENTRY, design.document.len() as u64);
    for (name, &index) in &blobs {
        budget.add(name.as_str(), design.blobs[index].reference.bytes);
    }
    for (kind, (index, sidecar)) in &caches {
        let (name, payload) = kind.member_paths();
        budget.add(name, sidecar.len() as u64);
        budget.add(payload, design.caches[*index].length);
    }
    budget.check(limits)?;

    if target
        .seek(SeekFrom::End(0))
        .map_err(|error| io("CAD container target", error))?
        != 0
    {
        return Err(Error::Conflict("CAD container target is not empty".into()));
    }
    let mut zip = ZipWriter::new(target);
    write_metadata(&mut zip, CONTAINER_ENTRY, &container)?;
    write_metadata(&mut zip, DOCUMENT_ENTRY, design.document)?;
    for (name, index) in blobs {
        let source = &mut design.blobs[index];
        write_payload(
            &mut zip,
            name.as_str(),
            &mut *source.bytes,
            source.reference.bytes,
            &source.reference.sha256,
        )?;
    }
    for (kind, (index, sidecar)) in caches {
        let source = &mut design.caches[index];
        let (name, payload) = kind.member_paths();
        write_metadata(&mut zip, name, &sidecar)?;
        write_payload(
            &mut zip,
            payload,
            &mut *source.bytes,
            source.length,
            &source.sha256,
        )?;
    }
    let mut target = zip.finish().map_err(archive::zip_error)?;
    let size = target
        .seek(SeekFrom::End(0))
        .map_err(|error| io("CAD container size", error))?;
    check_limit(
        "CAD ZIP bytes",
        size,
        limits.max_archive_bytes.min(archive::ZIP32_MAX_BYTES),
    )?;
    Ok(target)
}

fn select_blobs(
    blobs: &[BlobSource<'_>],
    limits: &CadLimits,
) -> Result<BTreeMap<ProjectPath, usize>> {
    let mut selected = BTreeMap::new();
    for (index, source) in blobs.iter().enumerate() {
        validate_blob_size(&source.reference, limits)?;
        let name = source.reference.member_path()?;
        match selected.entry(name) {
            Entry::Vacant(entry) => {
                entry.insert(index);
                check_limit(
                    "CAD ZIP members",
                    selected.len() as u64 + 2,
                    limits.max_members.min(archive::ZIP32_MAX_MEMBERS),
                )?;
            }
            Entry::Occupied(entry) => {
                if blobs[*entry.get()].reference != source.reference {
                    return Err(Error::Integrity(format!(
                        "conflicting duplicate source for {}",
                        entry.key()
                    )));
                }
            }
        }
    }
    Ok(selected)
}

fn select_caches(
    caches: &[CacheSource<'_>],
    metadata: &CadMetadata,
    limits: &CadLimits,
) -> Result<BTreeMap<CacheKind, (usize, Vec<u8>)>> {
    let mut selected = BTreeMap::new();
    for (index, source) in caches.iter().enumerate() {
        if !source.identity.validate() || selected.contains_key(&source.kind) {
            return Err(Error::Validation(format!(
                "invalid or duplicate CAD {:?} cache",
                source.kind
            )));
        }
        check_limit(
            "CAD cache payload bytes",
            source.length,
            limits.max_cache_bytes,
        )?;
        let sidecar = json::write(
            &CacheMetadata {
                identity: source.identity.clone(),
                schema: metadata.schema.clone(),
                required_blobs: metadata.required_blobs.clone(),
                document_sha256: metadata.document_sha256.clone(),
                payload_sha256: source.sha256.clone(),
                payload_bytes: source.length,
            },
            &limits.json(limits.max_cache_metadata_bytes),
        )?;
        selected.insert(source.kind, (index, sidecar));
    }
    Ok(selected)
}

fn options() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .unix_permissions(0o644)
        .last_modified_time(zip::DateTime::default())
}

fn write_metadata<W: Write + Seek>(zip: &mut ZipWriter<W>, name: &str, bytes: &[u8]) -> Result<()> {
    zip.start_file(name, options())
        .map_err(archive::zip_error)?;
    zip.write_all(bytes).map_err(|error| io(name, error))
}

fn write_payload<W: Write + Seek>(
    zip: &mut ZipWriter<W>,
    name: &str,
    source: impl Read,
    expected_size: u64,
    expected_digest: &Digest,
) -> Result<()> {
    zip.start_file(name, options())
        .map_err(archive::zip_error)?;
    let (size, digest) = transfer(source, zip, expected_size, name)?;
    if size != expected_size || &digest != expected_digest {
        return Err(Error::Integrity(name.into()));
    }
    Ok(())
}

#[derive(Default)]
struct WriteBudget {
    members: u64,
    expanded_bytes: u64,
    local_headers: u64,
    directory_bytes: u64,
}

impl WriteBudget {
    fn add(&mut self, name: &str, bytes: u64) {
        self.members += 1;
        self.expanded_bytes = self.expanded_bytes.saturating_add(bytes);
        self.local_headers += 30 + name.len() as u64;
        self.directory_bytes += 46 + name.len() as u64;
    }

    fn check(&self, limits: &CadLimits) -> Result<()> {
        check_limit(
            "CAD ZIP members",
            self.members,
            limits.max_members.min(archive::ZIP32_MAX_MEMBERS),
        )?;
        check_limit(
            "CAD expanded ZIP bytes",
            self.expanded_bytes,
            limits.max_expanded_bytes,
        )?;
        check_limit(
            "CAD ZIP directory bytes",
            self.directory_bytes,
            limits.max_directory_bytes,
        )?;
        let bytes = self
            .expanded_bytes
            .saturating_add(self.directory_bytes + self.local_headers + 22);
        check_limit(
            "CAD ZIP bytes",
            bytes,
            limits.max_archive_bytes.min(archive::ZIP32_MAX_BYTES),
        )
    }
}
