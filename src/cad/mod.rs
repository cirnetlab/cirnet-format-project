//! Seekable storage and exact-byte verification for CIRNET CAD containers.
//!
//! The design JSON and binary encodings belong to a CAD owner. This module
//! interprets the storage directory, required payload references and cache keys.
mod writer;

pub use writer::{BlobSource, CacheSource, CadDesign, write};

use crate::{
    Digest, Error, Limits, ProjectPath, Result, archive,
    error::{check_limit, io},
    integrity::{transfer, transfer_with},
    json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::{Read, Seek, SeekFrom, Write},
};

pub const CONTAINER_FORMAT: &str = "cirnet.cad-container";
pub const CONTAINER_VERSION: &str = "1.0";
pub const CONTAINER_ENTRY: &str = "container.json";
pub const DOCUMENT_ENTRY: &str = "document.json";

/// Separately configurable bounds for the inner CAD container and its contents.
#[derive(Clone, Copy, Debug)]
pub struct CadLimits {
    pub max_archive_bytes: u64,
    pub max_directory_bytes: u64,
    pub max_members: u64,
    pub max_expanded_bytes: u64,
    pub max_compression_ratio: u64,
    pub max_container_metadata_bytes: u64,
    pub max_document_bytes: u64,
    pub max_blob_bytes: u64,
    pub max_cache_metadata_bytes: u64,
    pub max_cache_bytes: u64,
    pub max_json_depth: usize,
    pub max_json_nodes: usize,
}

impl Default for CadLimits {
    fn default() -> Self {
        Self::from(&Limits::default())
    }
}

impl From<&Limits> for CadLimits {
    fn from(limits: &Limits) -> Self {
        Self {
            max_archive_bytes: limits.max_archive_bytes,
            max_directory_bytes: limits.max_directory_bytes,
            max_members: (limits.max_resources as u64).saturating_add(2),
            max_expanded_bytes: limits.max_total_bytes,
            max_compression_ratio: limits.max_compression_ratio,
            max_container_metadata_bytes: limits.max_json_bytes.min(4 * 1024 * 1024),
            max_document_bytes: limits.max_asset_bytes.min(32 * 1024 * 1024),
            max_blob_bytes: limits.max_asset_bytes,
            max_cache_metadata_bytes: limits.max_json_bytes.min(1024 * 1024),
            max_cache_bytes: limits.max_asset_bytes.min(64 * 1024 * 1024),
            max_json_depth: limits.max_json_depth,
            max_json_nodes: limits.max_json_nodes,
        }
    }
}

impl CadLimits {
    fn json(&self, max_json_bytes: u64) -> Limits {
        Limits {
            max_json_bytes,
            max_json_depth: self.max_json_depth,
            max_json_nodes: self.max_json_nodes,
            ..Limits::default()
        }
    }

    fn maximum_part_bytes(&self) -> u64 {
        self.max_blob_bytes
            .max(self.max_document_bytes)
            .max(self.max_container_metadata_bytes)
            .max(self.max_cache_metadata_bytes)
            .max(self.max_cache_bytes)
    }
}

/// Owner-controlled identifier and version of the exact design in document.json.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CadSchema {
    pub format: String,
    pub version: String,
}

/// Exact uncompressed bytes and encoding; the pair identifies one ZIP member.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BlobRef {
    pub sha256: Digest,
    pub encoding: String,
    pub bytes: u64,
}

impl BlobRef {
    pub fn member_path(&self) -> Result<ProjectPath> {
        let encoding = self.encoding.as_bytes();
        if !(1..=31).contains(&encoding.len())
            || !token_byte(encoding[0])
            || !encoding
                .iter()
                .all(|&byte| token_byte(byte) || matches!(byte, b'-' | b'_'))
        {
            return Err(Error::Validation(format!(
                "invalid CAD blob encoding {:?}",
                self.encoding
            )));
        }
        ProjectPath::new(format!("blobs/{}.{}", self.sha256, self.encoding))
    }
}

fn token_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CadMetadata {
    pub schema: CadSchema,
    pub document_sha256: Digest,
    pub required_blobs: Vec<BlobRef>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CadInspection {
    pub container_version: String,
    /// Available when Format Core supports the storage version.
    pub metadata: Option<CadMetadata>,
    pub unknown_members: Vec<ProjectPath>,
    /// Rebuild the container only when the storage representation is fully understood.
    pub preservation_only: bool,
}

/// Independent optional evaluated model and visualization preview channels.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CacheKind {
    Model,
    Preview,
}

impl CacheKind {
    fn member_paths(self) -> (&'static str, &'static str) {
        match self {
            Self::Model => ("cache/model.json", "cache/bodies.bin"),
            Self::Preview => ("cache/preview.json", "cache/preview.bin"),
        }
    }

    const ALL: [Self; 2] = [Self::Model, Self::Preview];
}

/// Exact cache identity required from its owner. Use the evaluation input
/// digest to pin settings, dependencies and environment outside the design.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheIdentity {
    pub format: String,
    pub version: String,
    pub producer: String,
    pub producer_version: String,
    pub encoding: String,
    pub encoding_version: String,
    pub kernel: String,
    pub evaluation_source: String,
    pub evaluation_inputs: Digest,
}

impl CacheIdentity {
    fn validate(&self) -> bool {
        [
            &self.format,
            &self.version,
            &self.producer,
            &self.producer_version,
            &self.encoding,
            &self.encoding_version,
            &self.kernel,
            &self.evaluation_source,
        ]
        .into_iter()
        .all(|field| valid_identifier(field, 256))
    }
}

#[derive(Deserialize)]
struct Header {
    format: String,
    format_version: String,
}

#[derive(Serialize)]
struct ContainerMetadata<'a> {
    format: &'static str,
    format_version: &'static str,
    #[serde(flatten)]
    metadata: &'a CadMetadata,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CacheMetadata {
    identity: CacheIdentity,
    schema: CadSchema,
    document_sha256: Digest,
    required_blobs: Vec<BlobRef>,
    payload_sha256: Digest,
    payload_bytes: u64,
}

/// Inspect the bounded archive table and design metadata without streaming blobs.
pub fn inspect(source: impl Read + Seek, limits: &CadLimits) -> Result<CadInspection> {
    Ok(CadReader::open(source, limits)?.inspection)
}

/// A seekable view of one CAD container. Metadata is retained from inspection,
/// allowing required payloads to be visited without retaining them in memory.
pub struct CadReader<R> {
    archive: archive::IndexedArchive<R>,
    limits: CadLimits,
    inspection: CadInspection,
    document: Option<Vec<u8>>,
    required_verified: bool,
}

impl<R: Read + Seek> CadReader<R> {
    pub fn open(source: R, limits: &CadLimits) -> Result<Self> {
        Self::open_with(source, limits, || Ok(()))
    }

    /// Inspect with cooperative cancellation during archive and metadata reads.
    pub fn open_with(
        source: R,
        limits: &CadLimits,
        mut check: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        let archive = archive::open(
            source,
            &archive::ArchiveLimits {
                max_archive_bytes: limits.max_archive_bytes,
                max_directory_bytes: limits.max_directory_bytes,
                max_members: limits.max_members,
                max_member_bytes: limits.maximum_part_bytes(),
                max_compression_ratio: limits.max_compression_ratio,
                strict: true,
            },
            &mut check,
        )?;
        let total = archive.members.values().map(|member| member.bytes).sum();
        check_limit("CAD expanded ZIP bytes", total, limits.max_expanded_bytes)?;
        let mut reader = Self {
            archive,
            limits: *limits,
            inspection: CadInspection {
                container_version: String::new(),
                metadata: None,
                unknown_members: Vec::new(),
                preservation_only: true,
            },
            document: None,
            required_verified: false,
        };
        reader.load_metadata(&mut check)?;
        Ok(reader)
    }

    fn load_metadata(&mut self, check: &mut impl FnMut() -> Result<()>) -> Result<()> {
        let (bytes, _) = self.read_member(
            CONTAINER_ENTRY,
            self.limits.max_container_metadata_bytes,
            check,
        )?;
        let raw: Value = json::read(
            &bytes,
            &self.limits.json(self.limits.max_container_metadata_bytes),
        )?;
        let header: Header = Header::deserialize(&raw)?;
        if header.format != CONTAINER_FORMAT {
            return Err(Error::Unsupported {
                domain: "CAD container",
                version: format!("{} {}", header.format, header.format_version),
            });
        }
        if !valid_container_version(&header.format_version) {
            return Err(Error::Validation("malformed CAD container version".into()));
        }
        self.inspection.container_version = header.format_version;
        let mut known = BTreeSet::from([ProjectPath::new(CONTAINER_ENTRY)?]);
        if self.inspection.container_version == CONTAINER_VERSION {
            let unknown_fields = has_unknown_fields(&raw);
            let mut metadata: CadMetadata = serde_json::from_value(raw)?;
            validate_schema(&metadata.schema)?;
            let (document, document_digest) =
                self.read_member(DOCUMENT_ENTRY, self.limits.max_document_bytes, check)?;
            validate_document(&document, &self.limits)?;
            if document_digest != metadata.document_sha256 {
                return Err(Error::Integrity(DOCUMENT_ENTRY.into()));
            }
            known.insert(ProjectPath::new(DOCUMENT_ENTRY)?);
            for reference in &metadata.required_blobs {
                check()?;
                validate_blob_size(reference, &self.limits)?;
                let path = reference.member_path()?;
                let member = self
                    .archive
                    .members
                    .get(&path)
                    .ok_or_else(|| Error::Missing(path.to_string()))?;
                if member.bytes != reference.bytes {
                    return Err(Error::Integrity(format!("size of {path}")));
                }
                if !known.insert(path.clone()) {
                    return Err(Error::Validation(format!(
                        "duplicate required CAD blob {path}"
                    )));
                }
            }
            sort_references(&mut metadata.required_blobs);
            for kind in CacheKind::ALL {
                let (metadata, payload) = kind.member_paths();
                known.insert(ProjectPath::new(metadata)?);
                known.insert(ProjectPath::new(payload)?);
            }
            self.document = Some(document);
            self.inspection.metadata = Some(metadata);
            self.inspection.preservation_only = unknown_fields;
        }
        for (name, member) in &self.archive.members {
            check()?;
            if !known.contains(name) {
                check_limit(
                    "CAD opaque member bytes",
                    member.bytes,
                    self.limits.max_blob_bytes,
                )?;
                self.inspection.unknown_members.push(name.clone());
            }
        }
        self.inspection.preservation_only |= !self.inspection.unknown_members.is_empty();
        Ok(())
    }

    pub fn inspect(&self) -> &CadInspection {
        &self.inspection
    }

    /// Exact authored JSON bytes; no parsing or reserialization of owner fields.
    pub fn document_bytes(&self) -> Option<&[u8]> {
        self.document.as_deref()
    }

    /// Verify every required binary member by streaming its exact uncompressed bytes.
    pub fn verify_required(&mut self) -> Result<()> {
        self.verify_required_with(|_| Ok(()))
    }

    /// Verify required blobs and report cumulative expanded bytes by chunk.
    pub fn verify_required_with(
        &mut self,
        mut progress: impl FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        self.required_verified = false;
        let Some(metadata) = self.inspection.metadata.as_ref() else {
            return Err(self.unsupported());
        };
        progress(0)?;
        let mut verified = 0;
        for reference in &metadata.required_blobs {
            let path = reference.member_path()?;
            copy_required(
                &mut self.archive,
                reference,
                &path,
                std::io::sink(),
                |bytes| progress(verified + bytes),
            )?;
            verified += reference.bytes;
        }
        self.required_verified = true;
        Ok(())
    }

    /// Known containers must pass required verification for adoption. A future
    /// version can be carried opaque after passing archive and identity checks.
    pub fn verify_for_transfer(&mut self) -> Result<()> {
        self.verify_for_transfer_with(|_| Ok(()))
    }

    /// Like verify_for_transfer, reporting cumulative bytes during required checks.
    pub fn verify_for_transfer_with(
        &mut self,
        mut progress: impl FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        if self.inspection.metadata.is_some() {
            self.verify_required_with(progress)
        } else {
            progress(0)
        }
    }

    /// Copy one declared blob to a sink. Discard sink output on error.
    pub fn copy_blob(&mut self, reference: &BlobRef, target: impl Write) -> Result<()> {
        let path = reference.member_path()?;
        let required = &self.metadata()?.required_blobs;
        if required
            .binary_search_by(|other| compare_references(other, reference))
            .ok()
            .is_none_or(|index| &required[index] != reference)
        {
            return Err(Error::Missing(path.to_string()));
        }
        copy_required(&mut self.archive, reference, &path, target, |_| Ok(()))
    }

    /// Return a validated optional payload after required content verification.
    /// An unusable cache, including mismatched owner identity, is a miss.
    pub fn read_cache(&mut self, kind: CacheKind, expected: &CacheIdentity) -> Option<Vec<u8>> {
        if !self.required_verified || self.inspection.preservation_only || !expected.validate() {
            return None;
        }
        let (sidecar, payload) = kind.member_paths();
        let (sidecar, _) = self
            .read_member(
                sidecar,
                self.limits.max_cache_metadata_bytes,
                &mut || Ok(()),
            )
            .ok()?;
        let raw: Value = json::read(
            &sidecar,
            &self.limits.json(self.limits.max_cache_metadata_bytes),
        )
        .ok()?;
        if has_unknown_binding_fields(&raw) {
            return None;
        }
        let sidecar: CacheMetadata = serde_json::from_value(raw).ok()?;
        let metadata = self.inspection.metadata.as_ref()?;
        if sidecar.identity != *expected
            || sidecar.schema != metadata.schema
            || sidecar.document_sha256 != metadata.document_sha256
            || sidecar.required_blobs != metadata.required_blobs
        {
            return None;
        }
        let (bytes, digest) = self
            .read_member(
                payload,
                self.limits.max_cache_bytes.min(sidecar.payload_bytes),
                &mut || Ok(()),
            )
            .ok()?;
        if bytes.len() as u64 != sidecar.payload_bytes || digest != sidecar.payload_sha256 {
            return None;
        }
        Some(bytes)
    }

    /// Copy the complete source verbatim and return its independent content revision.
    /// Treat the result as opaque unless required content has been verified separately.
    pub fn copy_original(self, target: impl Write) -> Result<(u64, Digest)> {
        let mut source = self.archive.zip.into_inner();
        source
            .seek(SeekFrom::Start(0))
            .map_err(|error| io("CAD container", error))?;
        let (bytes, digest) = transfer(source, target, self.archive.bytes, "CAD container")?;
        if bytes != self.archive.bytes {
            return Err(Error::Integrity("CAD container size changed".into()));
        }
        Ok((bytes, digest))
    }

    fn metadata(&self) -> Result<&CadMetadata> {
        self.inspection
            .metadata
            .as_ref()
            .ok_or_else(|| self.unsupported())
    }

    fn unsupported(&self) -> Error {
        Error::Unsupported {
            domain: "CAD container",
            version: self.inspection.container_version.clone(),
        }
    }

    fn read_member(
        &mut self,
        name: &'static str,
        limit: u64,
        check: &mut impl FnMut() -> Result<()>,
    ) -> Result<(Vec<u8>, Digest)> {
        check()?;
        let path = ProjectPath::new(name)?;
        let member = self
            .archive
            .members
            .get(&path)
            .ok_or_else(|| Error::Missing(name.into()))?;
        check_limit("CAD member bytes", member.bytes, limit)?;
        let mut contents = Vec::new();
        let entry = self
            .archive
            .zip
            .by_index(member.index)
            .map_err(archive::zip_error)?;
        let (count, digest) = transfer_with(entry, &mut contents, member.bytes, name, |_| check())?;
        if count != member.bytes {
            return Err(Error::Integrity(format!("size of {name}")));
        }
        Ok((contents, digest))
    }
}

fn copy_required<R: Read + Seek>(
    archive: &mut archive::IndexedArchive<R>,
    reference: &BlobRef,
    path: &ProjectPath,
    target: impl Write,
    progress: impl FnMut(u64) -> Result<()>,
) -> Result<()> {
    let member = &archive.members[path];
    let entry = archive
        .zip
        .by_index(member.index)
        .map_err(archive::zip_error)?;
    let (size, digest) = transfer_with(entry, target, reference.bytes, path.as_str(), progress)?;
    if size != reference.bytes || digest != reference.sha256 {
        return Err(Error::Integrity(path.to_string()));
    }
    Ok(())
}

fn valid_container_version(version: &str) -> bool {
    version.split_once('.').is_some_and(|(major, minor)| {
        [major, minor].into_iter().all(|part| {
            part.bytes().all(|byte| byte.is_ascii_digit())
                && part.parse::<u32>().is_ok()
                && (part.len() == 1 || !part.starts_with('0'))
        })
    })
}

fn valid_identifier(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn validate_schema(schema: &CadSchema) -> Result<()> {
    if !valid_identifier(&schema.format, 128) || !valid_identifier(&schema.version, 128) {
        return Err(Error::Validation(
            "invalid CAD domain schema identifier or version".into(),
        ));
    }
    Ok(())
}

fn validate_blob_size(reference: &BlobRef, limits: &CadLimits) -> Result<()> {
    check_limit("CAD blob bytes", reference.bytes, limits.max_blob_bytes)
}

fn validate_document(document: &[u8], limits: &CadLimits) -> Result<()> {
    json::preflight_cad_design(document, &limits.json(limits.max_document_bytes))?;
    if document.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
        return Err(Error::Validation(
            "CAD design metadata must be a JSON object".into(),
        ));
    }
    Ok(())
}

fn sort_references(references: &mut [BlobRef]) {
    references.sort_unstable_by(compare_references);
}

fn compare_references(left: &BlobRef, right: &BlobRef) -> std::cmp::Ordering {
    (left.sha256.as_str(), &left.encoding).cmp(&(right.sha256.as_str(), &right.encoding))
}

fn has_unknown_fields(raw: &Value) -> bool {
    unknown_keys(
        raw,
        &[
            "format",
            "format_version",
            "schema",
            "document_sha256",
            "required_blobs",
        ],
    ) || has_unknown_binding_fields(raw)
}

fn has_unknown_binding_fields(raw: &Value) -> bool {
    unknown_keys(&raw["schema"], &["format", "version"])
        || raw["required_blobs"].as_array().is_some_and(|blobs| {
            blobs
                .iter()
                .any(|blob| unknown_keys(blob, &["sha256", "encoding", "bytes"]))
        })
}

fn unknown_keys(raw: &Value, recognized: &[&str]) -> bool {
    raw.as_object()
        .is_some_and(|fields| fields.keys().any(|key| !recognized.contains(&key.as_str())))
}
