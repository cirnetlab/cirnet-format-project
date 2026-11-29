use cirnet_format_project::{
    CAD_MANIFEST_FORMAT_VERSION, CodecRegistry, DocumentEntry, Limits, Manifest, ProjectPath,
    cad::{self, BlobRef, BlobSource, CadDesign, CadLimits, CadReader, CadSchema},
    hash_reader,
    package::{self, Compression},
    storage::Project,
};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
    time::Instant,
};

fn timed<T>(name: &str, task: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = std::hint::black_box(task());
    println!("{name},{:.3}", start.elapsed().as_secs_f64() * 1000.0);
    result
}

fn main() {
    let Some(size) = std::env::args().nth(1) else {
        for size in [1, 16, 64] {
            workload(size);
        }
        return;
    };
    assert!(["1", "16", "64"].contains(&size.as_str()));
    workload(size.parse().unwrap());
}

fn workload(mib: u64) {
    let dir = tempfile::tempdir().unwrap();
    let written = dir.path().join("written.circad");
    let limits = Limits::default();
    let cad_limits = CadLimits::from(&limits);
    let bytes = mib * 1024 * 1024;
    let (_, sha256) = hash_reader(io::repeat(0x5a).take(bytes), bytes).unwrap();
    let schema = CadSchema {
        format: "synthetic".into(),
        version: "1".into(),
    };
    let reference = BlobRef {
        sha256,
        encoding: "brep".into(),
        bytes,
    };
    let doc = br#"{"parameters":{"length":12.3456789012345678901234},"features":[{"id":"body-1"},{"id":"derived-2"}],"persistent_names":["face-1"],"unknown":{"keep":true}}"#;
    println!("case_mib,{mib}");
    let mut left = io::repeat(0x5a).take(bytes);
    let mut right = io::repeat(0x5a).take(bytes);
    let mut blobs = [
        BlobSource {
            reference: reference.clone(),
            bytes: &mut left,
        },
        BlobSource {
            reference,
            bytes: &mut right,
        },
    ];
    timed("write_with_dedup", || {
        cad::write(
            File::create(&written).unwrap(),
            CadDesign {
                schema: &schema,
                document: doc,
                blobs: &mut blobs,
                caches: &mut [],
            },
            &cad_limits,
        )
        .unwrap();
    });
    let size = fs::metadata(&written).unwrap().len();
    assert!(size < bytes + 4096);
    println!("container_bytes,{size}");
    let mut reader = timed("metadata_inspect", || {
        CadReader::open(File::open(&written).unwrap(), &cad_limits).unwrap()
    });
    timed("stream_verify", || reader.verify_required().unwrap());
    drop(reader);

    for cad in [false, true] {
        let root = dir.path().join(if cad { "registered" } else { "opaque" });
        fs::create_dir(&root).unwrap();
        fs::copy(&written, root.join("model.circad")).unwrap();
        let mut manifest = Manifest::new("bench", "CAD bench", vec!["mechanical".into()]);
        let model = ProjectPath::new("model.circad").unwrap();
        manifest.assets.push(cirnet_format_project::AssetEntry {
            id: "model".into(),
            path: model.clone(),
            media_type: "application/octet-stream".into(),
            extensions: Default::default(),
        });
        let mut project =
            Project::create(root.join("bench.cirproj"), manifest.clone(), limits).unwrap();
        let reads = project.read_revisions(&["model"]).unwrap();
        if cad {
            let mut entry = DocumentEntry {
                id: "model".into(),
                kind: "cad".into(),
                schema_version: "1".into(),
                path: model,
                title: None,
                links: vec![],
                extensions: Default::default(),
            };
            entry.declare_cad_container();
            manifest.format_version = CAD_MANIFEST_FORMAT_VERSION.into();
            manifest.assets.clear();
            manifest.documents.push(entry);
        } else {
            manifest.name = "Updated CAD bench".into();
        }
        let mut change = cirnet_format_project::transaction::ChangeSet::<&[u8]>::new(
            reads.manifest_revision().clone(),
        );
        change.include_read_set(&reads).unwrap();
        change.set_manifest(manifest);
        timed(if cad { "cad_publish" } else { "opaque_publish" }, || {
            project.apply_report(change, &CodecRegistry::new()).unwrap()
        });
        timed(if cad { "cad_capture" } else { "opaque_capture" }, || {
            project.read_revisions(&["model"]).unwrap()
        });
        transfer(dir.path(), cad, &project);
    }
}

fn transfer(root: &Path, cad: bool, project: &Project) {
    let output = root.join(if cad {
        "registered.cirpkg"
    } else {
        "opaque.cirpkg"
    });
    timed(if cad { "cad_export" } else { "opaque_export" }, || {
        package::export_file(&output, project, Compression::Stored).unwrap()
    });
    timed(
        if cad {
            "cad_verify_package"
        } else {
            "opaque_verify_package"
        },
        || package::verify_only(File::open(&output).unwrap(), *project.limits()).unwrap(),
    );
    timed(if cad { "cad_import" } else { "opaque_import" }, || {
        package::verify(File::open(output).unwrap(), root, *project.limits())
            .unwrap()
            .publish(root.join(if cad { "import-cad" } else { "import-opaque" }))
            .unwrap()
    });
}
