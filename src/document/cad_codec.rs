use super::{CodecRegistry, DocumentCapabilities};
use crate::{
    DocumentEntry, Error, Limits, Result,
    cad::{CadLimits, CadReader},
    error::io,
    manifest::check_token,
};
use std::io::{Read, Seek, SeekFrom};

/// A bounded container's seekable source supplied to an owner validator.
pub trait CadReadSeek: Read + Seek {}
impl<R: Read + Seek + ?Sized> CadReadSeek for R {}

/// Exact representation and owner schema supported by a CAD codec.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct CadCodecKey {
    pub container_version: String,
    pub schema_format: String,
    pub schema_version: String,
}

pub type CadDomainValidator = fn(&DocumentEntry, &mut dyn CadReadSeek) -> Result<()>;

#[derive(Clone, Debug)]
pub struct CadCodecRegistration {
    pub key: CadCodecKey,
    pub validate: CadDomainValidator,
    pub writable: bool,
    pub migratable: bool,
}

pub type CadMigrationValidator =
    fn(&DocumentEntry, &mut dyn CadReadSeek, &DocumentEntry, &mut dyn CadReadSeek) -> Result<()>;

/// Directed owner-approved transition between exact known container and schema keys.
#[derive(Clone, Debug)]
pub struct CadMigration {
    pub source: CadCodecKey,
    pub target: CadCodecKey,
    pub validate_transition: CadMigrationValidator,
}

pub(crate) struct VerifiedCad {
    key: Option<CadCodecKey>,
    preservation_only: bool,
}

pub(crate) fn verify_registered_cad(
    entry: &DocumentEntry,
    source: impl Read + Seek,
    limits: &Limits,
) -> Result<VerifiedCad> {
    verify_registered_cad_with(entry, source, limits, || Ok(()))
}

pub(crate) fn verify_registered_cad_with(
    entry: &DocumentEntry,
    mut source: impl Read + Seek,
    limits: &Limits,
    mut check: impl FnMut() -> Result<()>,
) -> Result<VerifiedCad> {
    if !entry.is_cad_container() {
        return Err(Error::Validation(format!(
            "{} is not a registered CAD container",
            entry.id
        )));
    }
    source
        .seek(SeekFrom::Start(0))
        .map_err(|e| io(&entry.id, e))?;
    let mut cad_limits = CadLimits::from(limits);
    cad_limits.max_archive_bytes = cad_limits.max_archive_bytes.min(limits.max_asset_bytes);
    let mut reader = CadReader::open_with(source, &cad_limits, &mut check)?;
    let inspection = reader.inspect();
    let preservation_only = inspection.preservation_only;
    let key = inspection.metadata.as_ref().map(|meta| CadCodecKey {
        container_version: inspection.container_version.clone(),
        schema_format: meta.schema.format.clone(),
        schema_version: meta.schema.version.clone(),
    });
    if key
        .as_ref()
        .is_some_and(|key| key.schema_version != entry.schema_version)
    {
        return Err(Error::Validation(format!(
            "CAD schema version differs from registration for {}",
            entry.id
        )));
    }
    reader.verify_for_transfer_with(|_| check())?;
    Ok(VerifiedCad {
        key,
        preservation_only,
    })
}

#[cfg(feature = "native")]
pub(crate) fn require_supported_cad(
    entry: &DocumentEntry,
    source: impl Read + Seek,
    limits: &Limits,
) -> Result<()> {
    if verify_registered_cad(entry, source, limits)?.key.is_none() {
        return Err(unsupported("CAD adoption", entry));
    }
    Ok(())
}

impl CodecRegistry {
    pub fn register_cad(&mut self, registration: CadCodecRegistration) -> Result<()> {
        let key = &registration.key;
        check_token(&key.container_version, "CAD container version")?;
        check_token(&key.schema_format, "CAD schema format")?;
        check_token(&key.schema_version, "CAD schema version")?;
        match self.cad_registrations.entry(key.clone()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(registration);
                Ok(())
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                Err(Error::Validation("duplicate CAD codec registration".into()))
            }
        }
    }

    pub fn register_cad_migration(&mut self, migration: CadMigration) -> Result<()> {
        let CadMigration {
            source,
            target,
            validate_transition,
        } = migration;
        if source == target
            || !self
                .cad_registrations
                .get(&source)
                .is_some_and(|codec| codec.migratable)
            || !self
                .cad_registrations
                .get(&target)
                .is_some_and(|codec| codec.writable)
        {
            return Err(Error::Validation("invalid CAD migration endpoints".into()));
        }
        match self.cad_migrations.entry((source, target)) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(validate_transition);
                Ok(())
            }
            std::collections::hash_map::Entry::Occupied(_) => Err(Error::Validation(
                "duplicate CAD migration registration".into(),
            )),
        }
    }

    /// Verify required container content and describe the available owner capability.
    /// Call [Self::validate_cad_domain] before relying on domain semantics.
    pub fn inspect_cad(
        &self,
        entry: &DocumentEntry,
        source: &mut dyn CadReadSeek,
        limits: &Limits,
    ) -> Result<DocumentCapabilities> {
        let verified = verify_registered_cad(entry, source, limits)?;
        let codec = verified
            .key
            .as_ref()
            .filter(|_| !verified.preservation_only)
            .and_then(|key| self.cad_registrations.get(key));
        Ok(DocumentCapabilities {
            structural_read: verified.key.is_some(),
            domain_support: codec.is_some(),
            byte_preservation: true,
            writable: codec.is_some_and(|codec| codec.writable),
            migratable: verified.key.is_some_and(|key| {
                codec.is_some_and(|codec| codec.migratable)
                    && self.cad_migrations.keys().any(|(from, _)| from == &key)
            }),
        })
    }

    pub fn validate_cad_domain(
        &self,
        entry: &DocumentEntry,
        source: &mut dyn CadReadSeek,
        limits: &Limits,
    ) -> Result<()> {
        let key = verified_key(entry, source, limits)?;
        let codec = self
            .cad_registrations
            .get(&key)
            .ok_or_else(|| unsupported("CAD domain", entry))?;
        validate_with(codec, entry, source)
    }

    #[cfg(feature = "native")]
    pub(crate) fn validate_cad_change(
        &self,
        entry: &DocumentEntry,
        current: &mut dyn CadReadSeek,
        previous: Option<(&DocumentEntry, &mut dyn CadReadSeek)>,
        migrate: bool,
        limits: &Limits,
    ) -> Result<()> {
        let key = verified_key(entry, current, limits)?;
        let codec = self
            .cad_registrations
            .get(&key)
            .filter(|codec| codec.writable)
            .ok_or_else(|| unsupported("CAD write", entry))?;
        if let Some((old, old_source)) = previous {
            let old_key = verified_key(old, old_source, limits)?;
            if migrate {
                let ((source_key, _), transition) = self
                    .cad_migrations
                    .get_key_value(&(old_key, key.clone()))
                    .ok_or_else(|| unsupported("CAD migration", entry))?;
                let source_codec = self
                    .cad_registrations
                    .get(source_key)
                    .filter(|codec| codec.migratable)
                    .ok_or_else(|| unsupported("CAD migration source", old))?;
                validate_with(source_codec, old, old_source)?;
                rewind(old_source, old)?;
                rewind(current, entry)?;
                transition(old, old_source, entry, current)?;
            } else if old_key != key {
                return Err(unsupported(
                    "CAD update requires an explicit migration",
                    entry,
                ));
            }
        }
        validate_with(codec, entry, current)
    }
}

fn verified_key(
    entry: &DocumentEntry,
    source: &mut dyn CadReadSeek,
    limits: &Limits,
) -> Result<CadCodecKey> {
    let verified = verify_registered_cad(entry, source, limits)?;
    verified
        .key
        .filter(|_| !verified.preservation_only)
        .ok_or_else(|| unsupported("CAD representation", entry))
}

fn validate_with(
    codec: &CadCodecRegistration,
    entry: &DocumentEntry,
    source: &mut dyn CadReadSeek,
) -> Result<()> {
    rewind(source, entry)?;
    (codec.validate)(entry, source)
}

fn rewind(source: &mut dyn CadReadSeek, entry: &DocumentEntry) -> Result<()> {
    source
        .seek(SeekFrom::Start(0))
        .map_err(|error| io(&entry.id, error))?;
    Ok(())
}

fn unsupported(domain: &'static str, entry: &DocumentEntry) -> Error {
    Error::Unsupported {
        domain,
        version: entry.schema_version.clone(),
    }
}
