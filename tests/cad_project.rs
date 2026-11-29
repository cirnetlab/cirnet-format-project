use cirnet_format_project::{
    CAD_MANIFEST_FORMAT_VERSION, DocumentEntry, Limits, Manifest, ProjectPath, decode_manifest,
};

fn entry(path: &str, schema: &str) -> DocumentEntry {
    let mut entry = DocumentEntry {
        id: "cad".into(),
        kind: "cad".into(),
        schema_version: schema.into(),
        path: ProjectPath::new(path).unwrap(),
        title: None,
        links: vec![],
        extensions: Default::default(),
    };
    entry.declare_cad_container();
    entry
}

#[test]
fn registered_cad_requires_the_explicit_new_manifest_profile() {
    let limits = Limits::default();
    let mut manifest = Manifest::new("project", "CAD project", vec!["mechanical".into()]);
    assert_eq!(manifest.format_version, "1.0");
    manifest.documents.push(entry("design.circad", "1"));
    let legacy = decode_manifest(&manifest.to_bytes(&limits).unwrap(), &limits).unwrap();
    assert!(!legacy.is_cad_document(&legacy.documents[0]));
    manifest.format_version = CAD_MANIFEST_FORMAT_VERSION.into();
    let decoded = decode_manifest(&manifest.to_bytes(&limits).unwrap(), &limits).unwrap();
    assert!(decoded.is_cad_document(&decoded.documents[0]));
    manifest.documents[0].kind = "schematic".into();
    assert!(manifest.to_bytes(&limits).is_err());
    manifest.documents[0] = entry("design.CIRCAD", "1");
    assert!(manifest.to_bytes(&limits).is_err());
}

#[cfg(feature = "package")]
#[test]
fn package_and_manifest_profiles_must_match() {
    use cirnet_format_project::{Digest, package};
    use serde_json::json;
    #[path = "support/archive.rs"]
    mod archive;

    let limits = Limits::default();
    let mut manifest = Manifest::new("project", "CAD project", vec!["mechanical".into()]);
    manifest.format_version = CAD_MANIFEST_FORMAT_VERSION.into();
    let bytes = manifest.to_bytes(&limits).unwrap();
    let inventory = |profile| {
        serde_json::to_vec(&json!({
            "format": "cirnet.package",
            "format_version": profile,
            "algorithm": "sha256",
            "entries": { "project.cirproj": { "bytes": bytes.len(), "sha256": Digest::of(&bytes) } }
        }))
        .unwrap()
    };
    let wrong = archive::with_inventory(&bytes, &inventory(package::PACKAGE_VERSION));
    assert!(package::verify_only(wrong, limits).is_err());
    let right = archive::with_inventory(&bytes, &inventory(package::CAD_PACKAGE_VERSION));
    assert_eq!(package::verify_only(right, limits).unwrap(), manifest);
}

#[cfg(feature = "native")]
mod native {
    use super::*;
    use cirnet_format_project::{
        AssetEntry, CodecRegistry, Digest, Error,
        cad::{self, BlobRef, BlobSource, CadDesign, CadLimits, CadSchema},
        document::{CadCodecKey, CadCodecRegistration, CadMigration, CadReadSeek},
        package::{self, Compression},
        storage::Project,
        transaction::{ChangeSet, PublicationStatus, ResourceWrite, WriteMode},
    };
    use std::io::Cursor;

    fn design(schema_version: &str, content: &[u8]) -> Vec<u8> {
        let schema = CadSchema {
            format: "synthetic".into(),
            version: schema_version.into(),
        };
        let payload = b"native B-rep bytes with no evaluated-kernel claims";
        let reference = BlobRef {
            sha256: Digest::of(payload),
            encoding: "brep".into(),
            bytes: payload.len() as u64,
        };
        let mut payload = payload.as_slice();
        let mut blobs = [BlobSource {
            reference,
            bytes: &mut payload,
        }];
        cad::write(
            Cursor::new(Vec::new()),
            CadDesign {
                schema: &schema,
                document: content,
                blobs: &mut blobs,
                caches: &mut [],
            },
            &CadLimits::from(&Limits::default()),
        )
        .unwrap()
        .into_inner()
    }

    #[test]
    fn profile_switch_cannot_reinterpret_a_preexisting_json_document() {
        let area = tempfile::tempdir().unwrap();
        let path = area.path().join("bench.cirproj");
        let limits = Limits::default();
        let mut manifest = Manifest::new("project", "CAD project", vec!["mechanical".into()]);
        let registered = entry("custom.circad", "1");
        let json = cirnet_format_project::Document::new(
            &registered,
            serde_json::json!({"owner": "original"}),
        )
        .to_bytes(&limits)
        .unwrap();
        let file = area.path().join(registered.path.as_path());
        std::fs::write(&file, &json).unwrap();
        manifest.documents.push(registered);
        let mut project = Project::create(&path, manifest.clone(), limits).unwrap();
        assert_eq!(project.read_document("cad").unwrap().bytes, json);
        assert!(project.open_cad_document("cad").is_err());
        let mut next = manifest;
        next.name = "Updated JSON project".into();
        let mut edit = ChangeSet::<&[u8]>::new(project.revision().clone());
        edit.set_manifest(next.clone());
        project.apply_report(edit, &CodecRegistry::new()).unwrap();
        assert_eq!(project.read_document("cad").unwrap().bytes, json);

        let mut upgrade = ChangeSet::<&[u8]>::new(project.revision().clone());
        upgrade
            .include_read_set(&project.read_revisions(&["cad"]).unwrap())
            .unwrap();
        next.format_version = CAD_MANIFEST_FORMAT_VERSION.into();
        upgrade.set_manifest(next);
        let rejected = project
            .apply_report(upgrade, &CodecRegistry::new())
            .unwrap_err();
        assert!(matches!(rejected.cause, Error::Validation(_)));
        assert_eq!(project.manifest().format_version, "1.0");
        assert_eq!(std::fs::read(file).unwrap(), json);
    }

    fn codec_key(version: &str) -> CadCodecKey {
        CadCodecKey {
            container_version: "1.0".into(),
            schema_format: "synthetic".into(),
            schema_version: version.into(),
        }
    }

    fn test_validator(
        _: &DocumentEntry,
        _: &mut dyn CadReadSeek,
    ) -> cirnet_format_project::Result<()> {
        Ok(())
    }

    #[test]
    fn asset_promotion_is_explicit_revision_bound_and_exact() {
        let area = tempfile::tempdir().unwrap();
        let path = area.path().join("bench.cirproj");
        let file = area.path().join("design.circad");
        let bytes = design("1", br#"{"features":[{"value":1.200}],"future":true}"#);
        std::fs::write(&file, &bytes).unwrap();
        let mut manifest = Manifest::new("project", "CAD project", vec!["mechanical".into()]);
        manifest.assets.push(AssetEntry {
            id: "cad".into(),
            path: ProjectPath::new("design.circad").unwrap(),
            media_type: "application/octet-stream".into(),
            extensions: [("fixture.keep".into(), serde_json::json!(true))].into(),
        });
        let limits = Limits::default();
        let mut project = Project::create(&path, manifest.clone(), limits).unwrap();
        let registry = CodecRegistry::new();
        let revision = project.read_revisions(&["cad"]).unwrap();
        let mut next = manifest;
        next.format_version = CAD_MANIFEST_FORMAT_VERSION.into();
        let asset = next.assets.pop().unwrap();
        let mut registered = entry("design.circad", "1");
        registered.extensions.extend(asset.extensions);
        next.documents.push(registered);
        let promote = |with_revision| {
            let mut change = ChangeSet::<&[u8]>::new(project.revision().clone());
            if with_revision {
                change.include_read_set(&revision).unwrap();
            }
            change.set_manifest(next.clone());
            change
        };
        let missing = promote(false);
        let valid = promote(true);
        assert!(project.apply_report(missing, &registry).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        let accepted = project.apply_report(valid, &registry).unwrap();
        assert_eq!(accepted.publication, PublicationStatus::Published);
        assert_eq!(
            project.resource_revision("cad").unwrap(),
            Digest::of(&bytes)
        );
        let cap = project.inspect_cad_document("cad", &registry).unwrap();
        assert!(
            cap.structural_read && cap.byte_preservation && !cap.writable && !cap.domain_support
        );

        let output = area.path().join("bench.cirpkg");
        package::export_file(&output, &project, Compression::Deflate).unwrap();
        let imported = package::verify(std::fs::File::open(output).unwrap(), area.path(), limits)
            .unwrap()
            .publish(area.path().join("copy"))
            .unwrap();
        assert_eq!(imported.read_document("cad").unwrap().bytes, bytes);
        assert_eq!(
            imported.manifest().documents[0].extensions["fixture.keep"],
            true
        );
    }

    #[test]
    fn authoring_and_schema_migration_require_exact_owner_registration() {
        let area = tempfile::tempdir().unwrap();
        let path = area.path().join("bench.cirproj");
        let limits = Limits::default();
        let mut manifest = Manifest::new("project", "CAD project", vec!["mechanical".into()]);
        manifest.format_version = CAD_MANIFEST_FORMAT_VERSION.into();
        let mut project = Project::create(&path, manifest, limits).unwrap();
        let mut registry = CodecRegistry::new();
        let first = design("1", br#"{"features":[1]}"#);
        let mut next = project.manifest().clone();
        let original = entry("design.circad", "1");
        next.documents.push(original.clone());
        let create = || {
            let mut write = ChangeSet::new(project.revision().clone());
            write.set_manifest(next.clone());
            write.write(ResourceWrite::new(
                "cad",
                original.path.clone(),
                WriteMode::Create,
                first.as_slice(),
            ));
            write
        };
        let blocked = create();
        let allowed = create();
        let rejected = project.apply_report(blocked, &registry).unwrap_err();
        assert!(matches!(rejected.cause, Error::Unsupported { .. }));
        assert!(!area.path().join("design.circad").exists());
        for version in ["1", "2"] {
            registry
                .register_cad(CadCodecRegistration {
                    key: codec_key(version),
                    validate: test_validator,
                    writable: true,
                    migratable: true,
                })
                .unwrap();
        }
        project.apply_report(allowed, &registry).unwrap();
        assert!(
            project
                .inspect_cad_document("cad", &registry)
                .unwrap()
                .writable
        );
        project.validate_cad_document("cad", &registry).unwrap();

        let second = design("2", br#"{"features":[1],"upgraded":true}"#);
        let mut next = project.manifest().clone();
        next.documents[0] = entry("upgraded.circad", "2");
        let reads = project.read_revisions(&["cad"]).unwrap();
        let migration = || {
            let mut change = ChangeSet::new(reads.manifest_revision().clone());
            change.include_read_set(&reads).unwrap();
            change.set_manifest(next.clone());
            change.write(ResourceWrite::new(
                "cad",
                next.documents[0].path.clone(),
                WriteMode::Migrate,
                second.as_slice(),
            ));
            change
        };
        assert!(project.apply_report(migration(), &registry).is_err());
        assert!(!area.path().join("upgraded.circad").exists());
        registry
            .register_cad_migration(CadMigration {
                source: codec_key("1"),
                target: codec_key("2"),
                validate_transition: |old, _, new, _| {
                    assert_eq!(old.id, new.id);
                    assert_eq!((&*old.schema_version, &*new.schema_version), ("1", "2"));
                    Ok(())
                },
            })
            .unwrap();
        assert_eq!(
            project
                .apply_report(migration(), &registry)
                .unwrap()
                .publication,
            PublicationStatus::Published
        );
        assert_eq!(project.read_document("cad").unwrap().bytes, second);
        assert_eq!(
            std::fs::read(area.path().join("design.circad")).unwrap(),
            first
        );
    }
}

#[cfg(feature = "package")]
#[test]
fn seeded_container_mutations_keep_validation_and_raw_transfer_bounded() {
    use cirnet_format_project::{
        Digest,
        cad::{self, BlobRef, BlobSource, CadDesign, CadLimits, CadReader, CadSchema},
    };
    use std::io::Cursor;

    let schema = CadSchema {
        format: "fixture".into(),
        version: "1".into(),
    };
    let document = br#"{"features":[{"value":12.345678901234567890}],"unknown":{"keep":true}}"#;
    let payload = [0x5a; 4096];
    let mut input = payload.as_slice();
    let mut blobs = [BlobSource {
        reference: BlobRef {
            sha256: Digest::of(&payload),
            encoding: "brep".into(),
            bytes: payload.len() as u64,
        },
        bytes: &mut input,
    }];
    let limits = CadLimits::default();
    let original = cad::write(
        Cursor::new(Vec::new()),
        CadDesign {
            schema: &schema,
            document,
            blobs: &mut blobs,
            caches: &mut [],
        },
        &limits,
    )
    .unwrap()
    .into_inner();
    let mut state = 0x6a09_e667_u32;
    let mut accepted = 0;
    let mut rejected = 0;
    for case in 0..384 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let mut sample = original.clone();
        let offset = state as usize % sample.len();
        match case % 4 {
            0 => sample[offset] ^= 1 << ((state >> 12) % 8),
            1 => sample.truncate(offset),
            2 => {
                sample.insert(offset, (state >> 16) as u8);
            }
            _ => sample[offset] = (state >> 16) as u8,
        }
        let result = CadReader::open(Cursor::new(&sample), &limits);
        let mut reader = match result {
            Ok(reader) => reader,
            Err(_) => {
                rejected += 1;
                continue;
            }
        };
        if reader.verify_required().is_err() {
            rejected += 1;
            continue;
        }
        let mut copy = Vec::new();
        let (len, digest) = reader.copy_original(&mut copy).unwrap();
        assert_eq!(copy, sample);
        assert_eq!(len, sample.len() as u64);
        assert_eq!(digest, Digest::of(&sample));
        accepted += 1;
    }
    assert!(accepted > 0 && rejected > 0);
    eprintln!("CAD mutation seed 0x6a09e667: {accepted} verified, {rejected} rejected");
}
