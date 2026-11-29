use super::{EngineeringIndex, EngineeringSchema};
use crate::{
    Digest, Error, Manifest, ProjectPath, Resource, Result, decode_document,
    error::{check_limit, io},
    hash_reader,
    storage::{Project, open_regular, read_bounded, read_file},
};
use std::{collections::HashMap, fs::File, path::Path};

pub(crate) enum ProposedBytes<'a> {
    Staged(&'a Path, &'a Digest),
    Buffered(&'a [u8], &'a Digest),
}

impl ProposedBytes<'_> {
    fn revision(&self) -> &Digest {
        match self {
            Self::Staged(_, revision) | Self::Buffered(_, revision) => revision,
        }
    }
}

/// Observe the proposed anchor using staged bytes in preference to working files.
pub(crate) fn validate_candidate(
    project: &Project,
    manifest: &Manifest,
    staged: &HashMap<&ProjectPath, ProposedBytes<'_>>,
    reuse: bool,
) -> Result<EngineeringIndex> {
    let limits = project.limits();
    let mut index = EngineeringIndex::new();
    let prior = reuse.then(|| project.engineering_cache());
    let mut revisions = HashMap::new();
    let mut total = 0u64;
    for entry in &manifest.documents {
        if EngineeringSchema::for_entry(entry).is_none() || manifest.is_cad_document(entry) {
            continue;
        }
        let stored;
        let (bytes, revision) = match staged.get(&entry.path) {
            Some(ProposedBytes::Buffered(bytes, revision)) => (*bytes, (*revision).clone()),
            proposed => {
                stored = if let Some(ProposedBytes::Staged(path, _)) = proposed {
                    let file = File::open(path).map_err(|error| io(entry.path.as_str(), error))?;
                    read_bounded(file, limits.max_json_bytes, entry.path.as_str())?
                } else {
                    read_file(project.root(), &entry.path, limits.max_json_bytes)?
                };
                let revision = Digest::of(&stored);
                if proposed.is_some_and(|value| value.revision() != &revision) {
                    return Err(Error::Conflict(entry.id.clone()));
                }
                (stored.as_slice(), revision)
            }
        };
        total = total.saturating_add(bytes.len() as u64);
        check_limit("engineering document bytes", total, limits.max_total_bytes)?;
        if !prior.as_ref().map_or(Ok(false), |prior| {
            index.reuse(prior, entry, &revision, limits)
        })? {
            let decoded = decode_document(entry, bytes, limits)?;
            index.observe_read(entry, decoded, limits, || revision.clone())?;
        }
        revisions.insert(&entry.path, revision);
    }
    index.validate(manifest, limits, |resource| {
        let path = resource
            .path()
            .ok_or_else(|| Error::Missing(resource.id().into()))?;
        if let Some(proposed) = staged.get(path) {
            return Ok(proposed.revision().clone());
        }
        if let Some(revision) = revisions.get(path) {
            return Ok(revision.clone());
        }
        let limit = match resource {
            Resource::Document(entry) => manifest.document_byte_limit(entry, limits),
            _ => limits.max_asset_bytes,
        };
        let (bytes, revision) = hash_reader(open_regular(project.root(), path)?, limit)?;
        total = total.saturating_add(bytes);
        check_limit(
            "engineering dependency bytes",
            total,
            limits.max_total_bytes,
        )?;
        Ok(revision)
    })?;
    Ok(index)
}
