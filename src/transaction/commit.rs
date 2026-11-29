use super::{
    ChangeSet, ResourceChange, ResourceChangeKind, TransactionOutcome, TransactionRejection,
    WriteMode, planner,
    recovery::{self, ANCHOR_STAGE, Journal, JournalFile},
    revision::{verify_expected, verify_expected_excluding, verify_revision},
};
use crate::storage::{
    Project, ensure_manifest_path, no_link_metadata, open_regular, read_bounded, read_file,
    resolve, write_lock,
};
use crate::{
    Digest, DocumentEntry, Error, Manifest, Resource, Result, decode_document,
    document::{CadReadSeek, require_supported_cad, verify_registered_cad},
    engineering::ProposedBytes,
    error::io,
    hash_reader,
    integrity::transfer,
    validate_document_transition,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::Path,
};

pub(crate) struct Publication {
    pub manifest: Option<(Manifest, Digest)>,
    pub outcome: TransactionOutcome,
}

type Validate<'a> =
    dyn FnMut(WriteMode, &DocumentEntry, &[u8], &crate::DocumentRead<'_>) -> Result<()> + 'a;

pub(crate) fn execute<R: Read>(
    project: &Project,
    changes: ChangeSet<R>,
    registry: &crate::CodecRegistry,
    mut validate: impl FnMut(WriteMode, &DocumentEntry, &[u8], &crate::DocumentRead<'_>) -> Result<()>,
) -> std::result::Result<Publication, TransactionRejection> {
    planner::check_limits(&changes, project.limits())?;
    if &changes.revision != project.revision() {
        return Err(Error::Conflict("manifest revision".into()).into());
    }

    let _lock = write_lock(project.root())?;
    execute_locked(project, changes, registry, &mut validate)
        .map_err(|cause| TransactionRejection::locked(cause, project.ensure_no_pending()))
}

fn execute_locked<R: Read>(
    project: &Project,
    mut changes: ChangeSet<R>,
    registry: &crate::CodecRegistry,
    validate: &mut Validate<'_>,
) -> Result<Publication> {
    project.ensure_no_pending()?;
    project.check_revision()?;
    if let Some(next) = changes.manifest.take() {
        let bytes = next.to_bytes(project.limits())?;
        ensure_manifest_path(&next, project.manifest_path())?;
        planner::check_identity(project.manifest(), &next)?;
        let digest = Digest::of(&bytes);
        if &digest != project.revision() {
            return manifest_change(project, changes, next, bytes, digest, registry, validate);
        }
    }
    in_place(project, changes, registry, validate)
}

fn in_place<R: Read>(
    project: &Project,
    mut changes: ChangeSet<R>,
    registry: &crate::CodecRegistry,
    validate: &mut Validate<'_>,
) -> Result<Publication> {
    let Some(entry) = planner::in_place(&changes, |id| project.resource(id))? else {
        verify_expected(project, &changes.expected, None)?;
        return Ok(Publication {
            manifest: None,
            outcome: TransactionOutcome::new(
                project.revision().clone(),
                false,
                vec![],
                None,
                false,
            ),
        });
    };
    let write = changes.writes.pop().expect("in-place write selected");
    let before = &changes.expected[&entry.id];
    let destination = resolve(project.root(), &entry.path, false)?;
    if project.manifest().is_cad_document(entry) {
        let mut previous = project.open_cad_document(&entry.id)?;
        let (_, observed) = hash_reader(
            &mut previous,
            project
                .manifest()
                .document_byte_limit(entry, project.limits()),
        )?;
        verify_revision(observed, before, &entry.id)?;
        verify_expected(project, &changes.expected, Some(&entry.id))?;
        let parent = destination.parent().expect("project resource has parent");
        let mut stage = tempfile::NamedTempFile::new_in(parent)
            .map_err(|error| io(entry.path.as_str(), error))?;
        let limit = project
            .manifest()
            .document_byte_limit(entry, project.limits())
            .min(project.limits().max_total_bytes);
        let (_, digest) = transfer(write.reader, stage.as_file_mut(), limit, &entry.id)?;
        if &digest == before {
            verify_expected(project, &changes.expected, None)?;
            project.check_revision()?;
            return Ok(replacement_outcome(project, entry, digest, false, Ok(())));
        }
        registry.validate_cad_change(
            entry,
            stage.as_file_mut(),
            Some((entry, &mut previous)),
            false,
            project.limits(),
        )?;
        let engineering = crate::engineering::validate_candidate(
            project,
            project.manifest(),
            &HashMap::from([(&entry.path, ProposedBytes::Staged(stage.path(), &digest))]),
            true,
        )?;
        stage
            .as_file()
            .sync_all()
            .map_err(|error| io(entry.path.as_str(), error))?;
        drop(previous);
        verify_expected(project, &changes.expected, None)?;
        project.check_revision()?;
        let completion = crate::storage::replace_temp(stage, &destination)?;
        project.accept_engineering(engineering);
        return Ok(replacement_outcome(
            project, entry, digest, true, completion,
        ));
    }
    let previous = read_file(project.root(), &entry.path, project.limits().max_json_bytes)?;
    verify_revision(Digest::of(&previous), before, &entry.id)?;
    verify_expected(project, &changes.expected, Some(&entry.id))?;
    let current = read_bounded(
        write.reader,
        project
            .limits()
            .max_json_bytes
            .min(project.limits().max_total_bytes),
        entry.path.as_str(),
    )?;
    let digest = Digest::of(&current);
    let published = &digest != before;
    let completion = if !published {
        verify_expected(project, &changes.expected, None)?;
        project.check_revision()?;
        Ok(())
    } else {
        validate_document(
            project,
            entry,
            &current,
            Some((entry, &previous)),
            WriteMode::Replace,
            registry,
            validate,
        )?;
        let engineering = crate::engineering::validate_candidate(
            project,
            project.manifest(),
            &HashMap::from([(&entry.path, ProposedBytes::Buffered(&current, &digest))]),
            true,
        )?;
        let staging = crate::storage::temp_bytes(
            destination.parent().expect("project resource has parent"),
            &current,
        )?;
        verify_expected(project, &changes.expected, None)?;
        project.check_revision()?;
        let completion = crate::storage::replace_temp(staging, &destination)?;
        project.accept_engineering(engineering);
        completion
    };
    Ok(replacement_outcome(
        project, entry, digest, published, completion,
    ))
}

fn replacement_outcome(
    project: &Project,
    entry: &DocumentEntry,
    digest: Digest,
    published: bool,
    completion: Result<()>,
) -> Publication {
    let resources = if published {
        vec![ResourceChange {
            id: entry.id.clone(),
            kind: ResourceChangeKind::Replaced,
            revision: Some(digest),
        }]
    } else {
        vec![]
    };
    Publication {
        manifest: None,
        outcome: TransactionOutcome::new(
            project.revision().clone(),
            published,
            resources,
            completion.err(),
            false,
        ),
    }
}

fn manifest_change<R: Read>(
    project: &Project,
    changes: ChangeSet<R>,
    next: Manifest,
    manifest_bytes: Vec<u8>,
    digest: Digest,
    registry: &crate::CodecRegistry,
    validate: &mut Validate<'_>,
) -> Result<Publication> {
    let ChangeSet {
        expected,
        removals,
        writes,
        ..
    } = changes;
    let planner::ManifestPlan {
        previous,
        proposed,
        mut metadata,
    } = planner::manifest(project.manifest(), &next, &expected, &removals, &writes)?;
    // Authored replacements validate the exact source bytes immediately before
    // staging that resource. Hashing it separately here would repeat that read.
    let authored = writes
        .iter()
        .filter(|write| {
            matches!(write.mode, WriteMode::Replace | WriteMode::Migrate)
                && matches!(previous.get(write.id.as_str()), Some(Resource::Document(_)))
        })
        .map(|write| write.id.as_str())
        .collect::<HashSet<_>>();
    verify_expected_excluding(project, &expected, |id| authored.contains(id))?;
    for (&id, &resource) in &proposed {
        if previous
            .get(id)
            .is_some_and(|&old| planner::cad_promotion(old, resource, &next))
            && let Resource::Document(entry) = resource
        {
            let mut file = open_regular(project.root(), &entry.path)?;
            let (_, revision) =
                hash_reader(&mut file, next.document_byte_limit(entry, project.limits()))?;
            verify_revision(revision, &expected[id], id)?;
            require_supported_cad(entry, file, project.limits())?;
        }
    }

    let stage = recovery::begin(project.root())?;
    let result = (|| {
        let mut list = Vec::with_capacity(writes.len());
        let mut total = 0;
        for write in writes {
            let resource = proposed[write.id.as_str()];
            let previous_resource = previous.get(write.id.as_str()).copied();
            let old_document = match (write.mode, previous_resource) {
                (WriteMode::Replace | WriteMode::Migrate, Some(Resource::Document(old)))
                    if !project.manifest().is_cad_document(old) =>
                {
                    let bytes =
                        read_file(project.root(), &old.path, project.limits().max_json_bytes)?;
                    verify_revision(Digest::of(&bytes), &expected[&write.id], &old.id)?;
                    Some((old, bytes))
                }
                _ => None,
            };
            let file = stage.join(recovery::data_name(list.len()));
            let (sha256, size) = stage_resource(
                project,
                &file,
                write.reader,
                resource,
                &next,
                project.limits().max_total_bytes - total,
            )?;
            total += size;
            if write.mode == WriteMode::Relocate {
                if expected.get(&write.id) != Some(&sha256) {
                    return Err(Error::Validation(format!(
                        "relocation changed the bytes of {}",
                        write.id
                    )));
                }
                if let Resource::Document(entry) = resource {
                    if next.is_cad_document(entry) {
                        verify_registered_cad(entry, staged_file(&file)?, project.limits())?;
                    } else {
                        decode_document(
                            entry,
                            &read_staged(&file, project.limits().max_json_bytes)?,
                            project.limits(),
                        )?;
                    }
                }
            } else if let Resource::Document(entry) = resource {
                if next.is_cad_document(entry) {
                    let mut current = staged_file(&file)?;
                    let mut previous = match previous_resource {
                        Some(Resource::Document(old)) => {
                            let mut input = project.open_cad_document(&old.id)?;
                            let (_, digest) = hash_reader(
                                &mut input,
                                project
                                    .manifest()
                                    .document_byte_limit(old, project.limits()),
                            )?;
                            verify_revision(digest, &expected[&write.id], &old.id)?;
                            Some((old, input))
                        }
                        _ => None,
                    };
                    registry.validate_cad_change(
                        entry,
                        &mut current,
                        previous
                            .as_mut()
                            .map(|(old, input)| (*old, input as &mut dyn CadReadSeek)),
                        write.mode == WriteMode::Migrate,
                        project.limits(),
                    )?;
                } else {
                    let current = read_staged(&file, project.limits().max_json_bytes)?;
                    let previous = old_document
                        .as_ref()
                        .map(|(old, bytes)| (*old, bytes.as_slice()));
                    validate_document(
                        project, entry, &current, previous, write.mode, registry, validate,
                    )?;
                }
            }
            metadata.push(ResourceChange {
                id: write.id,
                kind: match write.mode {
                    WriteMode::Create => ResourceChangeKind::Created,
                    WriteMode::Replace => ResourceChangeKind::Replaced,
                    WriteMode::Relocate => ResourceChangeKind::Relocated,
                    WriteMode::Migrate => ResourceChangeKind::Migrated,
                },
                revision: Some(sha256.clone()),
            });
            list.push(JournalFile {
                path: write.path,
                digest: sha256,
                bytes: size,
            });
        }
        let staged_paths: Vec<_> = (0..list.len())
            .map(|index| stage.join(recovery::data_name(index)))
            .collect();
        let staged = list
            .iter()
            .zip(&staged_paths)
            .map(|(file, path)| {
                (
                    &file.path,
                    ProposedBytes::Staged(path.as_path(), &file.digest),
                )
            })
            .collect();
        let engineering = crate::engineering::validate_candidate(project, &next, &staged, true)?;
        let anchor_stage = stage.join(ANCHOR_STAGE);
        let mut file = recovery::create_file(&anchor_stage)?;
        file.write_all(&manifest_bytes)
            .and_then(|_| file.sync_all())
            .map_err(|error| io("staged manifest", error))?;
        drop(file);
        let journal = Journal {
            version: 1,
            manifest: project.manifest_path().clone(),
            before: project.revision().clone(),
            after: digest.clone(),
            files: list,
        };
        recovery::write_journal(&stage, &journal)?;
        verify_expected(project, &expected, None)?;
        for (index, file) in journal.files.iter().enumerate() {
            let destination = resolve(project.root(), &file.path, true)?;
            if no_link_metadata(&destination)?.is_some() {
                return Err(Error::Conflict(file.path.to_string()));
            }
            let source = stage.join(recovery::data_name(index));
            crate::storage::publish_new_resource(&source, &destination, file.bytes)?;
        }
        verify_expected(project, &expected, None)?;
        project.check_revision()?;
        let completion = crate::storage::replace_staged(
            &anchor_stage,
            &project.root().join(project.manifest_path().as_path()),
        )?;
        project.accept_engineering(engineering);
        Ok(completion)
    })();
    let mut completion = match result {
        Ok(completion) => completion,
        Err(error) => {
            // Retain evidence after the durable journal has been installed.
            if matches!(
                recovery::inspect(project.root(), project.manifest_path(), project.limits()),
                Ok(super::RecoveryState::Staging)
            ) {
                let _ = recovery::cleanup(project.root(), project.limits().max_resources);
            }
            return Err(error);
        }
    };
    if completion.is_ok()
        && let Err(source) = recovery::cleanup(project.root(), project.limits().max_resources)
    {
        completion = Err(Error::PublishedCleanup(Box::new(source)));
    }
    let recovery_required = completion.is_err() && project.ensure_no_pending().is_err();
    Ok(Publication {
        manifest: Some((next, digest.clone())),
        outcome: TransactionOutcome::new(
            digest,
            true,
            metadata,
            completion.err(),
            recovery_required,
        ),
    })
}

fn stage_resource(
    project: &Project,
    path: &Path,
    input: impl Read,
    resource: Resource<'_>,
    manifest: &Manifest,
    remaining: u64,
) -> Result<(Digest, u64)> {
    let limit = match resource {
        Resource::Document(entry) => manifest.document_byte_limit(entry, project.limits()),
        _ => project.limits().max_asset_bytes,
    };
    let mut file = recovery::create_file(path)?;
    let (count, digest) = transfer(input, &mut file, limit.min(remaining), resource.id())?;
    file.sync_all()
        .map_err(|error| io(path.display().to_string(), error))?;
    Ok((digest, count))
}

fn staged_file(file: &Path) -> Result<fs::File> {
    fs::File::open(file).map_err(|error| io(file.display().to_string(), error))
}

fn read_staged(file: &Path, limit: u64) -> Result<Vec<u8>> {
    read_bounded(staged_file(file)?, limit, "staged document")
}

fn validate_document(
    project: &Project,
    entry: &DocumentEntry,
    current: &[u8],
    previous: Option<(&DocumentEntry, &[u8])>,
    mode: WriteMode,
    registry: &crate::CodecRegistry,
    validate: &mut Validate<'_>,
) -> Result<()> {
    let decoded = registry.inspect(entry, current, project.limits())?.document;
    if matches!(decoded, crate::DocumentRead::Opaque(_)) {
        return Err(Error::Unsupported {
            domain: "document write",
            version: entry.schema_version.clone(),
        });
    }
    if let Some((old, old_bytes)) = previous {
        let previous = registry.inspect(old, old_bytes, project.limits())?;
        if mode == WriteMode::Migrate {
            registry.validate_decoded_transition(
                (old, old_bytes, &previous.document),
                (entry, current, &decoded),
            )?;
        } else {
            validate_document_transition(entry, &previous.document, &decoded)?;
        }
    }
    validate(mode, entry, current, &decoded)
}
