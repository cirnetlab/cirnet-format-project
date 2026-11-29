#![cfg(feature = "native")]

use cirnet_format_project::{
    AssetEntry, CAD_MANIFEST_FORMAT_VERSION, CodecRegistry, Digest, DocumentEntry, Limits,
    Manifest, ProjectPath,
    cad::{self, BlobRef, BlobSource, CadDesign, CadLimits, CadReader, CadSchema},
    package::{self, Compression},
    storage::Project,
    transaction::{ChangeSet, PublicationStatus, ResourceWrite, WriteMode},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::Path,
    process::Command,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

type Parts = BTreeMap<String, Vec<u8>>;
type PartIndex = BTreeMap<String, BlobRef>;
type FixtureResult<T> = Result<T, Box<dyn Error>>;
const PIN: &str = "e4b5b7f515939909d9eb6460c81b57c97b9451f6";
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";
const MAX_FIXTURE_BYTES: usize = 2 * 1024 * 1024;
const DERIVED: &[&str] = &[
    "cache/model.json",
    "cache/bodies.bin",
    "cache/preview.json",
    "cache/preview.bin",
    "cache/thumbnail.json",
    "cache/thumbnail.png",
];

fn read_parts(input: &[u8]) -> FixtureResult<Parts> {
    // Only use this helper for the pinned local fixtures and the generated test inputs.
    if input.len() > MAX_FIXTURE_BYTES {
        return Err("archive exceeds the qualification fixture budget".into());
    }
    let mut zip = ZipArchive::new(Cursor::new(input))?;
    if zip.len() > 128 {
        return Err("too many fixture members".into());
    }
    let mut expanded = 0;
    let mut parts = Parts::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index)?;
        let name = entry.name()?.into_owned();
        ProjectPath::new(&name)?;
        if !entry.is_file()
            || !matches!(
                entry.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(format!("unsupported fixture member {name}").into());
        }
        let mut bytes = Vec::new();
        entry
            .take((MAX_FIXTURE_BYTES - expanded + 1) as u64)
            .read_to_end(&mut bytes)?;
        expanded += bytes.len();
        if expanded > MAX_FIXTURE_BYTES || parts.insert(name.clone(), bytes).is_some() {
            return Err(format!("fixture budget or duplicate violation at {name}").into());
        }
    }
    Ok(parts)
}

fn write_parts(parts: &Parts) -> FixtureResult<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )?;
        zip.write_all(bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}

fn schema(document: &[u8]) -> FixtureResult<CadSchema> {
    let value: Value = serde_json::from_slice(document)?;
    let (format, version) = match value.as_object().ok_or("non-object design")?.get("format") {
        None => ("solidcraft-untagged", "1"),
        Some(Value::String(tag)) => tag.split_once('/').ok_or("invalid schema tag")?,
        Some(_) => return Err("invalid schema tag".into()),
    };
    if !matches!(format, "solidcraft" | "solvecraft" | "solidcraft-untagged")
        || !version.parse::<u32>().is_ok_and(|n| n > 0)
        || (format == "solidcraft-untagged" && value.get("format").is_some())
    {
        return Err("unsupported schema tag".into());
    }
    Ok(CadSchema {
        format: format.into(),
        version: version.into(),
    })
}

fn collect_blob_paths(value: &Value, paths: &mut BTreeSet<String>) {
    match value {
        Value::String(s) if s.starts_with("blobs/") => {
            paths.insert(s.clone());
        }
        Value::Array(items) => items
            .iter()
            .for_each(|item| collect_blob_paths(item, paths)),
        Value::Object(map) => map
            .values()
            .for_each(|item| collect_blob_paths(item, paths)),
        _ => {}
    }
}

fn blob(encoding: &str, bytes: &[u8]) -> BlobRef {
    BlobRef {
        sha256: Digest::of(bytes),
        encoding: encoding.into(),
        bytes: bytes.len() as u64,
    }
}

fn index_parts(parts: &Parts) -> FixtureResult<PartIndex> {
    let mut references = BTreeSet::new();
    let mut index = PartIndex::new();
    for (name, bytes) in parts {
        let reference = if let Some(filename) = name.strip_prefix("blobs/") {
            let (claimed_hash, encoding) =
                filename.split_once('.').ok_or("missing blob encoding")?;
            let reference = blob(encoding, bytes);
            if reference.sha256.as_str() != claimed_hash
                || reference.member_path()?.as_str() != name
            {
                return Err(format!("blob path or SHA-256 mismatch at {name}").into());
            }
            reference
        } else if name == "container.json" {
            let value: Value = serde_json::from_slice(bytes)?;
            // Headers with extra owner data or with drawing/unknown versions use opaque preservation.
            if value != serde_json::json!({"format": "solidcraft-container/1"})
                && value != serde_json::json!({"format": "solvecraft-container/1"})
            {
                return Err("unqualified SolidCraft container header".into());
            }
            blob("solidcraft-header", bytes)
        } else if name == "document.json" || DERIVED.contains(&name.as_str()) {
            if name == "document.json" {
                collect_blob_paths(&serde_json::from_slice(bytes)?, &mut references);
            }
            continue;
        } else if name.starts_with("drawings/") && name.ends_with(".json") {
            collect_blob_paths(&serde_json::from_slice(bytes)?, &mut references);
            blob("solidcraft-drawing", bytes)
        } else if name.starts_with("plugins/") {
            blob("solidcraft-plugin-part", bytes)
        } else {
            return Err(format!("unqualified SolidCraft part {name}").into());
        };
        index.insert(name.clone(), reference);
    }
    if !index.contains_key("container.json")
        || !references.iter().all(|path| index.contains_key(path))
    {
        return Err("missing SolidCraft header or referenced blob".into());
    }
    Ok(index)
}

fn transfer_through_project(bytes: &[u8], schema: &CadSchema) -> FixtureResult<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let manifest_path = dir.path().join("bench.cirproj");
    let original = ProjectPath::new("source.circad")?;
    let relocated = ProjectPath::new("moved.circad")?;
    fs::write(dir.path().join(original.as_path()), bytes)?;
    let mut manifest = Manifest::new(
        "project",
        "SolidCraft storage probe",
        vec!["mechanical".into()],
    );
    manifest.assets.push(AssetEntry {
        id: "design".into(),
        path: original.clone(),
        media_type: "application/octet-stream".into(),
        extensions: Default::default(),
    });
    let limits = Limits::default();
    let registry = CodecRegistry::new();
    let mut project = Project::create(&manifest_path, manifest, limits)?;
    let mut next = project.manifest().clone();
    next.format_version = CAD_MANIFEST_FORMAT_VERSION.into();
    next.assets.clear();
    let mut entry = DocumentEntry {
        id: "design".into(),
        kind: "cad".into(),
        schema_version: schema.version.clone(),
        path: original,
        title: None,
        links: vec![],
        extensions: Default::default(),
    };
    entry.declare_cad_container();
    next.documents.push(entry);
    let mut promotion = ChangeSet::<&[u8]>::new(project.revision().clone());
    promotion.include_read_set(&project.read_revisions(&["design"])?)?;
    promotion.set_manifest(next);
    assert_eq!(
        project.apply_report(promotion, &registry)?.publication,
        PublicationStatus::Published
    );
    let revision = project.resource_revision("design")?;
    assert_eq!(revision, Digest::of(bytes));
    let mut next = project.manifest().clone();
    next.documents[0].path = relocated.clone();
    let mut change = ChangeSet::new(project.revision().clone());
    change.include_read_set(&project.read_revisions(&["design"])?)?;
    change.set_manifest(next);
    change.write(ResourceWrite::new(
        "design",
        relocated.clone(),
        WriteMode::Relocate,
        bytes,
    ));
    assert_eq!(
        project.apply_report(change, &registry)?.publication,
        PublicationStatus::Published
    );
    assert_eq!(project.resource_revision("design")?, revision);
    let package_path = dir.path().join("bench.cirpkg");
    package::export_file(&package_path, &project, Compression::Deflate)?;
    let imported = package::verify(File::open(package_path)?, dir.path(), limits)?
        .publish(dir.path().join("imported"))?;
    let reopened = Project::open(imported.root().join("project.cirproj"), limits)?;
    assert_eq!(reopened.manifest().documents[0].path, relocated);
    assert_eq!(reopened.resource_revision("design")?, revision);
    Ok(reopened.read_document("design")?.bytes)
}

fn copy_blob(
    reader: &mut CadReader<Cursor<Vec<u8>>>,
    reference: &BlobRef,
) -> FixtureResult<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.copy_blob(reference, &mut bytes)?;
    Ok(bytes)
}

fn qualify(name: &str, original: &[u8]) -> FixtureResult<()> {
    let zipped = original.starts_with(ZIP_MAGIC);
    let parts = if zipped {
        read_parts(original)?
    } else {
        Parts::new()
    };
    let document = if zipped {
        parts.get("document.json").ok_or("no design document")?
    } else {
        original
    };
    let schema = schema(document)?;
    let index = if zipped {
        index_parts(&parts)?
    } else {
        PartIndex::new()
    };
    let index_json = serde_json::to_vec(&index)?;
    let index_ref = blob("solidcraft-part-index", &index_json);
    let source_ref = blob("solidcraft-source-file", original);

    let mut payloads: Vec<_> = index
        .iter()
        .map(|(path, reference)| (reference.clone(), parts[path].as_slice()))
        .collect();
    payloads.push((index_ref, index_json.as_slice()));
    payloads.push((source_ref, original));
    let mut blobs: Vec<_> = payloads
        .iter_mut()
        .map(|(reference, bytes)| BlobSource {
            reference: reference.clone(),
            bytes,
        })
        .collect();
    let limits = CadLimits::default();
    let circad = cad::write(
        Cursor::new(Vec::new()),
        CadDesign {
            schema: &schema,
            document,
            blobs: &mut blobs,
            caches: &mut [],
        },
        &limits,
    )?
    .into_inner();
    let received = transfer_through_project(&circad, &schema)?;
    assert_eq!(received, circad);
    let mut reader = CadReader::open(Cursor::new(received), &limits)?;
    reader.verify_required()?;

    let metadata = reader.inspect().metadata.as_ref().unwrap();
    assert_eq!(metadata.schema, schema);
    let role = |encoding| {
        let mut references = metadata
            .required_blobs
            .iter()
            .filter(|blob| blob.encoding == encoding);
        let reference = references.next().unwrap().clone();
        assert!(references.next().is_none());
        reference
    };
    let index_ref = role("solidcraft-part-index");
    let source_ref = role("solidcraft-source-file");
    let recovered_document = reader.document_bytes().unwrap().to_vec();
    assert_eq!(recovered_document, document);
    let recovered_index: PartIndex = serde_json::from_slice(&copy_blob(&mut reader, &index_ref)?)?;
    assert_eq!(recovered_index, index);
    let retained_source = copy_blob(&mut reader, &source_ref)?;
    assert_eq!(retained_source, original);
    if zipped {
        let mut recovered = Parts::new();
        recovered.insert("document.json".into(), recovered_document);
        for (path, reference) in &recovered_index {
            recovered.insert(path.clone(), copy_blob(&mut reader, reference)?);
        }
        let reconstructed = read_parts(&write_parts(&recovered)?)?;
        let expected: Parts = parts
            .iter()
            .filter(|(name, _)| !DERIVED.contains(&name.as_str()))
            .map(|(name, bytes)| (name.clone(), bytes.clone()))
            .collect();
        assert_eq!(reconstructed, expected);
        assert_eq!(index_parts(&reconstructed)?, index);
    }
    println!(
        "PASS {name} input={} document={} schema={}/{} authoritative_parts={} derived_omitted={}",
        Digest::of(original),
        Digest::of(document),
        schema.format,
        schema.version,
        index.len(),
        parts
            .keys()
            .filter(|path| DERIVED.contains(&path.as_str()))
            .count()
    );
    for (path, reference) in &index {
        println!(
            "  {path} {} {} {}",
            reference.encoding, reference.bytes, reference.sha256
        );
    }
    Ok(())
}

fn preserve_opaque(name: &str, source: &[u8]) -> FixtureResult<()> {
    let dir = tempfile::tempdir()?;
    let source_path = ProjectPath::new("original.sc")?;
    fs::write(dir.path().join(source_path.as_path()), source)?;
    let mut manifest = Manifest::new(
        "project",
        "Opaque SolidCraft source",
        vec!["mechanical".into()],
    );
    manifest.assets.push(AssetEntry {
        id: "source".into(),
        path: source_path,
        media_type: "application/octet-stream".into(),
        extensions: Default::default(),
    });
    let limits = Limits::default();
    let project = Project::create(dir.path().join("bench.cirproj"), manifest, limits)?;
    let output = dir.path().join("bench.cirpkg");
    package::export_file(&output, &project, Compression::Deflate)?;
    let imported = package::verify(File::open(output)?, dir.path(), limits)?
        .publish(dir.path().join("imported"))?;
    let mut bytes = Vec::new();
    imported.open_asset("source")?.read_to_end(&mut bytes)?;
    assert_eq!(bytes, source);
    println!("PASS {name} opaque source={}", Digest::of(source));
    Ok(())
}

#[test]
fn synthetic_solidcraft_storage_mappings() -> FixtureResult<()> {
    qualify(
        "legacy alias",
        br#"{"format":"solvecraft/1","name":"Legacy alias","params":{"p":1.234567890123456789}}"#,
    )?;
    qualify(
        "untagged legacy",
        br#"{"name":"Legacy","units":"mm","features":[],"params":[],"next_id":1}"#,
    )?;
    let mut parts = Parts::new();
    parts.insert(
        "container.json".into(),
        br#"{"format":"solvecraft-container/1"}"#.to_vec(),
    );
    let mut fields = BTreeMap::new();
    for (field, encoding, bytes) in [
        (
            "step_blob",
            "step",
            b"ISO-10303-21;\nEND-ISO-10303-21;\n".as_slice(),
        ),
        (
            "mesh_blob",
            "mesh",
            b"SCMESH01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
        ),
        (
            "records_blob",
            "records",
            br#"{"test_only":true,"coordinate":0.1234567890123456789}"#,
        ),
        ("image_blob", "jpeg", b"\xff\xd8\xff\xd9"),
    ] {
        let path = blob(encoding, bytes).member_path()?.to_string();
        parts.insert(path.clone(), bytes.to_vec());
        fields.insert(field, path);
    }
    parts.insert(
        "document.json".into(),
        serde_json::to_vec(&serde_json::json!({
            "format": "solvecraft/1", "format_pending": ["fixture-pending"], "fixture_refs": fields,
        }))?,
    );
    qualify("synthetic payload encodings", &write_parts(&parts)?)?;
    parts.insert("cache/future.bin".into(), vec![0, 1, 2]);
    let unknown = write_parts(&parts)?;
    assert!(index_parts(&parts).is_err());
    preserve_opaque("unqualified sidecar", &unknown)?;
    parts.remove("cache/future.bin");
    parts.remove(&fields["records_blob"]);
    assert!(index_parts(&parts).is_err());
    preserve_opaque("missing required reference", &write_parts(&parts)?)?;
    Ok(())
}

#[test]
#[ignore = "requires the pinned local SolidCraft checkout via CIRNET_SOLIDCRAFT_CHECKOUT"]
fn pinned_solidcraft_storage_round_trips() -> FixtureResult<()> {
    let path = std::env::var_os("CIRNET_SOLIDCRAFT_CHECKOUT")
        .ok_or("missing CIRNET_SOLIDCRAFT_CHECKOUT")?;
    let path = Path::new(&path);
    let git = |args: &[&str]| -> FixtureResult<Vec<u8>> {
        let result = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).into_owned().into());
        }
        Ok(result.stdout)
    };
    assert_eq!(
        std::str::from_utf8(&git(&["rev-parse", "HEAD"])?)?.trim(),
        PIN
    );
    for name in [
        "crates/io/tests/fixtures/mixed-version/saved-by-main.sc",
        "crates/io/tests/fixtures/mixed-version/saved-again-by-0.45.0.sc",
        "crates/engine/src/tests/fixtures/revolve-360-cut.sc",
        "apps/solidcraft-cli/tests/corpus/joints-hinge.solidcraft",
        "tests/action_matrix/designs/pi-case-0.8.sc",
        "docs/screenshots/7452/revolve-edge-frame.solidcraft",
    ] {
        let canonical = git(&["show", &format!("{PIN}:{name}")])?;
        qualify(name, &canonical).unwrap_or_else(|error| panic!("{name}: {error}"));
    }
    Ok(())
}
