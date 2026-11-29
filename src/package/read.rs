use super::{
    CAD_PACKAGE_VERSION, INVENTORY_ENTRY, Inventory, MANIFEST_ENTRY, Operation, PACKAGE_FORMAT,
    PACKAGE_VERSION, archive_error, limit_for, members, package_version, path, read_bounded,
};
use crate::{
    Error, Limits, Manifest, ProjectPath, Result, archive, decode_document, decode_manifest,
    document::verify_registered_cad_with,
    engineering::EngineeringIndex,
    error::{check_limit, io},
    integrity::transfer_with,
    json,
    manifest::check_version,
};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, Write},
};
use zip::ZipArchive;

struct Archive<R> {
    zip: ZipArchive<R>,
    inventory: Inventory,
    locations: BTreeMap<ProjectPath, usize>,
}

impl<R: Read + Seek> Archive<R> {
    fn open(reader: R, limits: &Limits, operation: &mut Operation<'_>) -> Result<Self> {
        let archive::IndexedArchive {
            mut zip,
            members: index,
            ..
        } = archive::open(
            reader,
            &archive::ArchiveLimits {
                max_archive_bytes: limits.max_archive_bytes,
                max_directory_bytes: limits.max_directory_bytes,
                max_members: (limits.max_resources as u64).saturating_add(2),
                max_member_bytes: limits.max_json_bytes.max(limits.max_asset_bytes),
                max_compression_ratio: limits.max_compression_ratio,
                strict: false,
            },
            &mut || operation.check(None, 0),
        )?;
        let locations: BTreeMap<_, _> = index
            .into_iter()
            .map(|(name, member)| (name, member.index))
            .collect();
        let index = *locations
            .get(&path(INVENTORY_ENTRY))
            .ok_or_else(|| Error::Missing(INVENTORY_ENTRY.into()))?;
        let inventory_size = zip.by_index_raw(index).map_err(archive_error)?.size();
        check_limit(
            "inventory bytes",
            inventory_size,
            limits.max_json_bytes.min(limits.max_total_bytes),
        )?;
        operation.check(Some(INVENTORY_ENTRY), 0)?;
        let inventory_bytes = read_bounded(
            zip.by_index(index).map_err(archive_error)?,
            inventory_size,
            INVENTORY_ENTRY,
            |bytes| operation.check(Some(INVENTORY_ENTRY), bytes),
        )?;
        if inventory_bytes.len() as u64 != inventory_size {
            return Err(Error::Integrity("inventory byte count".into()));
        }
        let inventory: Inventory = json::read(&inventory_bytes, limits)?;
        check_version(
            "package",
            &inventory.format,
            PACKAGE_FORMAT,
            &inventory.format_version,
            if inventory.format_version == CAD_PACKAGE_VERSION {
                CAD_PACKAGE_VERSION
            } else {
                PACKAGE_VERSION
            },
        )?;
        if inventory.algorithm != "sha256" {
            return Err(Error::Integrity("unsupported inventory algorithm".into()));
        }
        if inventory.entries.len() != locations.len().saturating_sub(1)
            || inventory.entries.contains_key(&path(INVENTORY_ENTRY))
            || inventory
                .entries
                .keys()
                .any(|name| !locations.contains_key(name))
        {
            return Err(Error::Integrity(
                "inventory membership differs from archive".into(),
            ));
        }
        let mut total = inventory_size;
        for (name, expected) in &inventory.entries {
            operation.check(None, 0)?;
            let entry = zip.by_index_raw(locations[name]).map_err(archive_error)?;
            if entry.size() != expected.bytes {
                return Err(Error::Integrity(format!("size of {name}")));
            }
            total = total.saturating_add(expected.bytes);
            check_limit("total expanded ZIP bytes", total, limits.max_total_bytes)?;
        }
        Ok(Self {
            zip,
            inventory,
            locations,
        })
    }

    fn read(
        &mut self,
        name: &ProjectPath,
        writer: impl Write,
        limit: u64,
        operation: &mut Operation<'_>,
    ) -> Result<()> {
        operation.check(Some(name.as_str()), 0)?;
        let expected = self
            .inventory
            .entries
            .get(name)
            .ok_or_else(|| Error::Missing(name.to_string()))?;
        check_limit("declared ZIP member bytes", expected.bytes, limit)?;
        let entry = self
            .zip
            .by_index(self.locations[name])
            .map_err(archive_error)?;
        let (bytes, sha256) =
            transfer_with(entry, writer, expected.bytes, name.as_str(), |bytes| {
                operation.check(Some(name.as_str()), bytes)
            })?;
        if bytes != expected.bytes || sha256 != expected.sha256 {
            return Err(Error::Integrity(name.to_string()));
        }
        Ok(())
    }
}

pub(super) struct Inspected<R> {
    archive: Archive<R>,
    pub(super) manifest: Manifest,
    manifest_bytes: Vec<u8>,
}

impl<R: Read + Seek> Inspected<R> {
    pub(super) fn open(reader: R, limits: &Limits, operation: &mut Operation<'_>) -> Result<Self> {
        let mut archive = Archive::open(reader, limits, operation)?;
        let manifest_name = path(MANIFEST_ENTRY);
        let mut manifest_bytes = Vec::new();
        archive.read(
            &manifest_name,
            &mut manifest_bytes,
            limits.max_json_bytes,
            operation,
        )?;
        let manifest = decode_manifest(&manifest_bytes, limits)?;
        if archive.inventory.format_version != package_version(&manifest) {
            return Err(Error::Validation(
                "manifest and package profiles differ".into(),
            ));
        }
        let members = members(&manifest)?;
        if !members.keys().eq(archive.inventory.entries.keys()) {
            return Err(Error::Integrity(
                "manifest membership differs from inventory".into(),
            ));
        }
        for (name, doc) in members {
            operation.check(None, 0)?;
            check_limit(
                "declared ZIP member bytes",
                archive.inventory.entries[&name].bytes,
                limit_for(&manifest, &name, doc, limits),
            )?;
            if doc.is_some_and(|entry| manifest.is_cad_document(entry)) {
                let member = archive
                    .zip
                    .by_index_raw(archive.locations[&name])
                    .map_err(archive_error)?;
                if member.compression() != zip::CompressionMethod::Stored {
                    return Err(Error::Package(format!(
                        "CAD container {name} must be stored"
                    )));
                }
            }
        }
        Ok(Self {
            archive,
            manifest,
            manifest_bytes,
        })
    }

    pub(super) fn verify(
        self,
        limits: &Limits,
        stage: &mut impl Stage,
        operation: &mut Operation<'_>,
    ) -> Result<(Manifest, Inventory)> {
        let Self {
            mut archive,
            manifest,
            manifest_bytes,
        } = self;
        let manifest_name = path(MANIFEST_ENTRY);
        let mut engineering = EngineeringIndex::new();
        for (name, doc) in members(&manifest)? {
            let limit = limit_for(&manifest, &name, doc, limits);
            if name == manifest_name {
                stage.store(&name, &manifest_bytes)?;
            } else if let Some(entry) = doc.filter(|entry| manifest.is_cad_document(entry)) {
                operation.check(Some(name.as_str()), 0)?;
                let member = archive
                    .zip
                    .by_index_seek(archive.locations[&name])
                    .map_err(archive_error)?;
                verify_registered_cad_with(entry, member, limits, || operation.check(None, 0))?;
                let mut writer = stage.create(&name)?;
                archive.read(&name, &mut writer, limit, operation)?;
                stage.finish(&name, writer)?;
            } else if let Some(entry) = doc {
                let mut bytes = Vec::new();
                archive.read(&name, &mut bytes, limit, operation)?;
                let decoded = decode_document(entry, &bytes, limits)?;
                engineering.observe_read(entry, decoded, limits, || {
                    archive.inventory.entries[&name].sha256.clone()
                })?;
                stage.store(&name, &bytes)?;
            } else {
                let mut writer = stage.create(&name)?;
                archive.read(&name, &mut writer, limit, operation)?;
                stage.finish(&name, writer)?;
            }
        }
        engineering.validate(&manifest, limits, |resource| {
            resource
                .path()
                .and_then(|path| archive.inventory.entries.get(path))
                .map(|item| item.sha256.clone())
                .ok_or_else(|| Error::Missing(resource.id().into()))
        })?;
        operation.check(None, 0)?;
        Ok((manifest, archive.inventory))
    }
}

pub(super) trait Stage {
    type Writer: Write;

    fn create(&mut self, name: &ProjectPath) -> Result<Self::Writer>;
    fn finish(&mut self, name: &ProjectPath, writer: Self::Writer) -> Result<()>;

    fn store(&mut self, name: &ProjectPath, bytes: &[u8]) -> Result<()> {
        let mut writer = self.create(name)?;
        writer
            .write_all(bytes)
            .map_err(|error| io(name.as_str(), error))?;
        self.finish(name, writer)
    }
}

pub(super) struct Discard;

impl Stage for Discard {
    type Writer = std::io::Sink;

    fn create(&mut self, _: &ProjectPath) -> Result<Self::Writer> {
        Ok(std::io::sink())
    }

    fn finish(&mut self, _: &ProjectPath, _: Self::Writer) -> Result<()> {
        Ok(())
    }
}
