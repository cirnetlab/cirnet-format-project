use cirnet_format_project::{CodecRegistry, Document, DocumentEntry, Limits, ProjectPath};
use serde_json::{Value, json};

#[test]
fn checked_decoding_records_only_validated_bytes_at_the_exact_revision() {
    use cirnet_format_project::{
        Digest, Manifest,
        engineering::{CheckedEngineeringBytes, EngineeringDocument, EngineeringIndex},
    };

    let limits = Limits::default();
    let entry = entry("schematic", "cirnet-schematic-1.0", "cirsch");
    let bytes = Document::new(&entry, schematic())
        .to_bytes(&limits)
        .unwrap();
    let mut manifest = Manifest::new("sample", "Sample", vec!["electronics".into()]);
    manifest.documents.push(entry.clone());
    let mut index = EngineeringIndex::new();
    let tight = Limits {
        max_json_bytes: 1,
        ..limits
    };
    assert!(
        index
            .observe_decoded(&entry, CheckedEngineeringBytes::new(&bytes), &tight)
            .is_err()
    );
    let checked = CheckedEngineeringBytes::new(&bytes);
    assert_eq!(checked.revision(), &Digest::of(&bytes));
    let observed = index.observe_decoded(&entry, checked, &limits).unwrap();
    assert_eq!(
        observed,
        Some(EngineeringDocument::decode(&entry, &bytes, &limits).unwrap())
    );
    assert!(
        index
            .validate(&manifest, &limits, |_| Ok(Digest::of(b"different bytes")))
            .is_err()
    );
    index
        .validate(&manifest, &limits, |_| Ok(Digest::of(&bytes)))
        .unwrap();
}

#[test]
fn legacy_library_terminals_do_not_increase_project_reference_budget() {
    use cirnet_format_project::{Digest, Manifest, engineering::EngineeringIndex};

    let limits = Limits {
        max_json_nodes: 750,
        ..Limits::default()
    };
    let terminals: Vec<_> = (0..40).map(|n| json!({"id":format!("t{n}")})).collect();
    let pads: Vec<_> = (0..40)
        .map(|n| json!({"id":format!("p{n}"),"at_nm":[n,0]}))
        .collect();
    let mappings: Vec<_> = (0..40)
        .map(|n| json!({"pad":format!("p{n}"),"terminal":format!("t{n}")}))
        .collect();
    let data = json!({
        "namespace":"sample.library","version":"1","name":"Legacy",
        "symbols":[], "footprints":[{"id":"fp","pads":pads}],
        "components":[{"id":"part","revision":"r1","name":"Part","pins":[],
            "variants":[{"id":"default","units":[],"package":{
                "footprint":"fp","terminals":terminals,"pads":mappings
            }}]}]
    });
    let mut index = EngineeringIndex::new();
    let mut manifest = Manifest::new("legacy", "Legacy", vec!["electronics".into()]);
    let mut digests = std::collections::HashMap::new();
    for n in 0..30 {
        let mut entry = entry("library", "cirnet-library-1.0", "cirlib");
        entry.id = format!("library-{n}");
        entry.path = ProjectPath::new(format!("library-{n}.cirlib")).unwrap();
        let bytes = Document::new(&entry, data.clone())
            .to_bytes(&limits)
            .unwrap();
        index.observe(&entry, &bytes, &limits).unwrap();
        digests.insert(entry.id.clone(), Digest::of(&bytes));
        manifest.documents.push(entry);
    }
    index
        .validate(&manifest, &limits, |resource| {
            Ok(digests[resource.id()].clone())
        })
        .unwrap();
}

#[cfg(feature = "native")]
#[test]
fn reused_engineering_validation_agrees_with_a_cold_read_after_external_edits() {
    use cirnet_format_project::{Manifest, storage::Project};
    use std::fs;

    let area = tempfile::tempdir().unwrap();
    let limits = Limits::default();
    let drawing = entry("schematic", "cirnet-schematic-1.0", "cirsch");
    let drawing_path = area.path().join(drawing.path.as_path());
    let valid = Document::new(&drawing, schematic())
        .to_bytes(&limits)
        .unwrap();
    fs::write(&drawing_path, &valid).unwrap();
    let mut manifest = Manifest::new("demo", "Demo", vec!["electronics".into()]);
    manifest.documents.push(drawing.clone());
    let project = Project::create(area.path().join("demo.cirproj"), manifest, limits).unwrap();
    project.validate_engineering().unwrap();
    project.validate_engineering_full().unwrap();
    let mut payload = schematic();
    payload["wires"][1]["net"] = json!("power");
    fs::write(
        &drawing_path,
        Document::new(&drawing, payload).to_bytes(&limits).unwrap(),
    )
    .unwrap();
    for result in [
        project.validate_engineering(),
        project.validate_engineering_full(),
    ] {
        assert!(matches!(
            result,
            Err(cirnet_format_project::Error::Validation(_))
        ));
    }
    fs::write(&drawing_path, valid).unwrap();
    project.validate_engineering().unwrap();
    project.validate_engineering_full().unwrap();
}

#[test]
fn shipped_schemas_match_the_typed_wire_contracts() {
    use cirnet_format_project::engineering::EngineeringSchema;

    let spec = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/engineering");
    for schema in EngineeringSchema::ALL {
        let file = spec.join(format!("{}.schema.json", schema.version()));
        let published: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(published, schema.payload_schema());
    }
}

fn entry(kind: &str, version: &str, extension: &str) -> DocumentEntry {
    DocumentEntry {
        id: kind.into(),
        kind: kind.into(),
        schema_version: version.into(),
        path: ProjectPath::new(format!("{kind}.{extension}")).unwrap(),
        title: None,
        links: vec![],
        extensions: Default::default(),
    }
}

fn schematic() -> Value {
    json!({
        "sheets": [{"id":"root","name":"Main"}],
        "instances": [],
        "points": [
            {"id":"a","sheet":"root","position_nm":[-1000,0],"kind":"junction"},
            {"id":"b","sheet":"root","position_nm":[1000,0],"kind":"junction"},
            {"id":"c","sheet":"root","position_nm":[0,-1000],"kind":"open"},
            {"id":"d","sheet":"root","position_nm":[0,1000],"kind":"open"}
        ],
        "nets": [{"id":"power","points":["a","b"]}],
        "wires": [
            {"id":"w1","sheet":"root","start":"a","end":"b","net":"power"},
            {"id":"w2","sheet":"root","start":"c","end":"d"}
        ]
    })
}

#[test]
fn one_logical_pin_cannot_be_assigned_to_two_nets_through_symbol_aliases() {
    use cirnet_format_project::Digest;

    let mut payload = schematic();
    payload["instances"] = json!([{"id":"part","reference":"U1","component":{
        "library":{"library":{"resource":"library","sha256":Digest::of(b"fixture")},"version":"1"},
        "component":"part","revision":"r1","variant":"main"},
        "units":[
            {"id":"one","sheet":"root","symbol":"device","unit":"first","position_nm":[0,0],"orientation":"0"},
            {"id":"two","sheet":"root","symbol":"device","unit":"second","position_nm":[0,0],"orientation":"0"}
        ]
    }]);
    for (point, unit) in [(0, "one"), (2, "two")] {
        payload["points"][point]["kind"] = json!("pin");
        payload["points"][point]["pin"] =
            json!({"instance":"part","placement":unit,"symbol_pin":"ground","logical_pin":"GND"});
    }
    let entry = entry("schematic", "cirnet-schematic-1.0", "cirsch");
    let limits = Limits::default();
    let registry = CodecRegistry::new();
    let bytes = Document::new(&entry, payload.clone())
        .to_bytes(&limits)
        .unwrap();
    registry.validate_write(&entry, &bytes, &limits).unwrap();

    payload["nets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"wrong","points":["c","d"]}));
    payload["wires"][1]["net"] = json!("wrong");
    let bytes = Document::new(&entry, payload).to_bytes(&limits).unwrap();
    assert!(matches!(
        registry.validate_write(&entry, &bytes, &limits),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[test]
fn assembly_rejects_nonfinite_composed_configuration() {
    let payload = json!({
        "name":"Example",
        "instances":[
            {"id":"parent","transform":{"translation_mm":[0,0,0],"rotation_xyzw":[0,0,0,1],"scale":[1e150,1,1]}},
            {"id":"child","parent":"parent","transform":{"translation_mm":[0,0,0],"rotation_xyzw":[0,0,0,1],"scale":[1,1,1]}}
        ],
        "configurations":[{"id":"overflow","overrides":[{"instance":"child",
            "transform":{"translation_mm":[0,0,0],"rotation_xyzw":[0,0,0,1],"scale":[1e200,1,1]}
        }]}]
    });
    let entry = entry("assembly", "cirnet-assembly-1.0", "cir3d");
    let limits = Limits::default();
    let bytes = Document::new(&entry, payload).to_bytes(&limits).unwrap();
    assert!(matches!(
        CodecRegistry::new().validate_write(&entry, &bytes, &limits),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[test]
fn engineering_schema_can_be_an_explicit_migration_target() {
    use cirnet_format_project::{
        CodecKey, CodecRegistration, DocumentKind, DocumentMigration, EnvelopeVersion,
    };

    let previous = entry("schematic", "owner-1", "cirsch");
    let target = entry("schematic", "cirnet-schematic-1.0", "cirsch");
    let key = |schema_version: &str| CodecKey {
        kind: DocumentKind::Schematic,
        envelope_version: EnvelopeVersion::V1,
        schema_version: schema_version.into(),
    };
    let mut registry = CodecRegistry::new();
    registry
        .register(CodecRegistration {
            key: key(&previous.schema_version),
            validate: |_, _| Ok(()),
            writable: true,
            migratable: true,
        })
        .unwrap();
    let limits = Limits::default();
    let from = Document::new(&previous, json!({"legacy":true}))
        .to_bytes(&limits)
        .unwrap();
    let to = Document::new(&target, schematic())
        .to_bytes(&limits)
        .unwrap();
    assert!(
        registry
            .validate_transition(&previous, &from, &target, &to, &limits)
            .is_err()
    );
    registry
        .register_migration(DocumentMigration {
            source: key(&previous.schema_version),
            target: key(&target.schema_version),
            validate_transition: |_, _, _, _| Ok(()),
        })
        .unwrap();
    registry
        .validate_transition(&previous, &from, &target, &to, &limits)
        .unwrap();

    let authored = entry("schematic", "cirnet-schematic-1.1", "cirsch");
    let upgraded = Document::new(&authored, json!({"schematic":schematic()}))
        .to_bytes(&limits)
        .unwrap();
    let validate = |registry: &CodecRegistry, bytes: &[u8]| {
        registry.validate_transition(&target, &to, &authored, bytes, &limits)
    };
    assert!(validate(&registry, &upgraded).is_err());
    registry
        .register_migration(DocumentMigration {
            source: key(&target.schema_version),
            target: key(&authored.schema_version),
            validate_transition: |_, previous, _, proposed| {
                let previous: Document = serde_json::from_slice(previous)?;
                let proposed: Document = serde_json::from_slice(proposed)?;
                if previous.payload != proposed.payload["schematic"] {
                    return Err(cirnet_format_project::Error::Validation(
                        "migration changed authored schematic".into(),
                    ));
                }
                Ok(())
            },
        })
        .unwrap();
    validate(&registry, &upgraded).unwrap();
    let mut changed = schematic();
    changed["description"] = json!("different authored data");
    let changed = Document::new(&authored, json!({"schematic":changed}))
        .to_bytes(&limits)
        .unwrap();
    assert!(matches!(
        validate(&registry, &changed),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[cfg(feature = "native")]
#[test]
fn native_project_rejects_an_update_that_breaks_a_cross_document_lock() {
    use cirnet_format_project::{
        Digest, Link, Manifest, Relationship,
        engineering::{EngineeringDocument, Id},
        package::{self, Compression},
        storage::Project,
        transaction::{ChangeSet, ResourceWrite, WriteMode},
    };
    use std::{fs, io::Cursor};

    let limits = Limits::default();
    let registry = CodecRegistry::new();
    let area = tempfile::tempdir().unwrap();
    let path = area.path().join("job.cirproj");
    let mut manifest = Manifest::new("demo", "Demo", vec!["electronics".into()]);
    let mut project = Project::create(&path, manifest.clone(), limits).unwrap();

    let library = entry("library", "cirnet-library-1.0", "cirlib");
    let mut drawing = entry("schematic", "cirnet-schematic-1.0", "cirsch");
    let mut assembly = entry("assembly", "cirnet-assembly-1.0", "cir3d");
    let library_bytes = Document::new(&library, json!({
        "namespace":"demo.parts","version":"1.0.0","name":"Demo parts","footprints":[],
        "symbols":[{"id":"resistor","units":[{"id":"main","pins":[{"id":"one","at_nm":[0,0]}]}]}],
        "components":[{"id":"r","revision":"r1","name":"Resistor","pins":[{"id":"A","function":"passive"}],
          "variants":[{"id":"default","units":[{"symbol":"resistor","unit":"main","pins":[{"symbol_pin":"one","logical_pin":"A"}]}]}]}]
    })).to_bytes(&limits).unwrap();
    let component = json!({
        "library":{"library":{"resource":"library","sha256":Digest::of(&library_bytes)},"version":"1.0.0"},
        "component":"r","revision":"r1","variant":"default"
    });
    drawing.links.push(Link {
        relationship: Relationship::Library,
        target: library.id.clone(),
    });
    let mut payload = schematic();
    payload["instances"] = json!([{"id":"resistor","reference":"R1","component":component,
        "units":[{"id":"placement","sheet":"root","symbol":"resistor","unit":"main","position_nm":[-1000,0],"orientation":"90"}]}]);
    payload["points"][0]["kind"] = json!("pin");
    payload["points"][0]["pin"] =
        json!({"instance":"resistor","placement":"placement","symbol_pin":"one","logical_pin":"A"});
    payload["extensions"] = json!({"fixture.notes":{"stored":true}});
    let drawing_bytes = Document::new(&drawing, payload.clone())
        .to_bytes(&limits)
        .unwrap();
    assembly.links.extend([
        Link {
            relationship: Relationship::Reference,
            target: drawing.id.clone(),
        },
        Link {
            relationship: Relationship::Library,
            target: library.id.clone(),
        },
    ]);
    let assembly_bytes = Document::new(&assembly, json!({
        "name":"Demo",
        "instances":[{
            "id":"resistor","schematic":{"document":{"resource":"schematic","sha256":Digest::of(&drawing_bytes)},"instance":"resistor"},
            "component":component,
            "transform":{"translation_mm":[10,5,0],"rotation_xyzw":[0,0,0,1],"scale":[1,1,1]}
        }]
    })).to_bytes(&limits).unwrap();

    let mut batch = ChangeSet::new(project.revision().clone());
    for (entry, bytes) in [
        (&drawing, &drawing_bytes),
        (&assembly, &assembly_bytes),
        (&library, &library_bytes),
    ] {
        batch.write(ResourceWrite::new(
            &entry.id,
            entry.path.clone(),
            WriteMode::Create,
            Cursor::new(bytes),
        ));
        manifest.documents.push(entry.clone());
    }
    batch.set_manifest(manifest);
    project.apply(batch, &registry).unwrap();
    project.validate_engineering().unwrap();

    let archive = package::export(Cursor::new(Vec::new()), &project, Compression::Stored).unwrap();
    let mut staged =
        package::verify(Cursor::new(archive.into_inner()), area.path(), limits).unwrap();
    let imported = staged
        .publish_retryable(area.path().join("import"), |_| {
            std::ops::ControlFlow::Continue(())
        })
        .unwrap();
    let observed = imported.project.read_document("schematic").unwrap();
    assert_eq!(observed.bytes, drawing_bytes);
    let (EngineeringDocument::Schematic(typed), _) =
        EngineeringDocument::decode(&drawing, &observed.bytes, &limits).unwrap()
    else {
        panic!("expected typed schematic")
    };
    let netlist = typed.netlist().unwrap();
    assert_eq!(
        netlist[&Id::new("power").unwrap()][0].logical_pin.as_str(),
        "A"
    );
    assert_eq!(
        typed.extensions.unwrap().values()["fixture.notes"],
        json!({"stored":true})
    );

    let original = project.read_document("schematic").unwrap();
    payload["description"] = json!("new drawing revision");
    let changed = Document::new(&drawing, payload).to_bytes(&limits).unwrap();
    let mut update = ChangeSet::new(project.revision().clone());
    update.expect(&drawing.id, original.revision);
    update.expect(&library.id, Digest::of(&library_bytes));
    update.write(ResourceWrite::new(
        &drawing.id,
        drawing.path.clone(),
        WriteMode::Replace,
        Cursor::new(changed),
    ));
    assert!(matches!(
        project.apply(update, &registry),
        Err(cirnet_format_project::Error::Conflict(_))
    ));
    assert_eq!(
        fs::read(area.path().join(drawing.path.as_path())).unwrap(),
        drawing_bytes
    );
}

#[test]
fn schematic_codec_checks_explicit_connectivity_at_crossings() {
    let limits = Limits::default();
    let entry = entry("schematic", "cirnet-schematic-1.0", "cirsch");
    let registry = CodecRegistry::new();
    let bytes = Document::new(&entry, schematic())
        .to_bytes(&limits)
        .unwrap();
    registry.validate_write(&entry, &bytes, &limits).unwrap();
    let mut broken = schematic();
    broken["wires"][1]["net"] = json!("power");
    let bytes = Document::new(&entry, broken).to_bytes(&limits).unwrap();
    assert!(matches!(
        registry.validate_write(&entry, &bytes, &limits),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[test]
fn assembly_codec_rejects_cycles() {
    let limits = Limits::default();
    let entry = entry("assembly", "cirnet-assembly-1.0", "cir3d");
    let registry = CodecRegistry::new();
    let mut payload = json!({
        "name":"Example",
        "instances":[
            {"id":"first","transform":{
                "translation_mm":[10,0,0],"rotation_xyzw":[0,0,0,1],"scale":[1,1,1]
            }},
            {"id":"second","parent":"first","transform":{
                "translation_mm":[0,5,0],"rotation_xyzw":[0,0,0,1],"scale":[1,1,1]
            }}
        ]
    });
    let bytes = Document::new(&entry, payload.clone())
        .to_bytes(&limits)
        .unwrap();
    registry.validate_write(&entry, &bytes, &limits).unwrap();
    payload["instances"][0]["parent"] = json!("second");
    let bytes = Document::new(&entry, payload).to_bytes(&limits).unwrap();
    assert!(matches!(
        registry.validate_write(&entry, &bytes, &limits),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[test]
fn library_codec_checks_footprint_pad_mappings() {
    let limits = Limits::default();
    let entry = entry("library", "cirnet-library-1.0", "cirlib");
    let registry = CodecRegistry::new();
    let mut payload = json!({
        "namespace":"example.passives", "version":"1.0.0", "name":"Synthetic library",
        "symbols": [{"id":"resistor","units":[{"id":"main","pins":[{"id":"one","at_nm":[0,0]}]}]}],
        "footprints": [{"id":"demo","pads":[{"id":"1","at_nm":[0,0]}]}],
        "components": [{"id":"r","revision":"r1","name":"Resistor",
            "pins":[{"id":"A","function":"passive"}],
            "variants":[{"id":"default","units":[{"symbol":"resistor","unit":"main","pins":[{"symbol_pin":"one","logical_pin":"A"}]}],
                "package":{"footprint":"demo","terminals":[{"id":"terminal-1","logical_pin":"A"}],
                    "pads":[{"pad":"1","terminal":"terminal-1"}]}}]}]
    });
    let bytes = Document::new(&entry, payload.clone())
        .to_bytes(&limits)
        .unwrap();
    registry.validate_write(&entry, &bytes, &limits).unwrap();
    payload["components"][0]["variants"][0]["package"]["pads"][0]["terminal"] = json!("missing");
    let bytes = Document::new(&entry, payload).to_bytes(&limits).unwrap();
    assert!(matches!(
        registry.validate_write(&entry, &bytes, &limits),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[cfg(feature = "package")]
#[test]
fn package_rejects_a_stale_assembly_model_lock() {
    use cirnet_format_project::{
        AssetEntry, Digest, Link, Manifest, Relationship, Result,
        package::{self, Compression, PackageSource},
    };
    use std::{collections::BTreeMap, io::Cursor};

    struct Source(BTreeMap<ProjectPath, Vec<u8>>);
    impl PackageSource for Source {
        type Reader<'a> = Cursor<&'a [u8]>;

        fn open(&self, path: &ProjectPath) -> Result<Self::Reader<'_>> {
            Ok(Cursor::new(self.0[path].as_slice()))
        }
    }

    let limits = Limits::default();
    let mut manifest = Manifest::new("demo", "Demo", vec!["mechanical".into()]);
    let asset = AssetEntry {
        id: "model".into(),
        path: ProjectPath::new("model.glb").unwrap(),
        media_type: "model/gltf-binary".into(),
        extensions: Default::default(),
    };
    let mut assembly = entry("assembly", "cirnet-assembly-1.0", "cir3d");
    assembly.links.push(Link {
        relationship: Relationship::Dependency,
        target: asset.id.clone(),
    });
    let bytes = Document::new(
        &assembly,
        json!({
            "name":"Demo",
            "instances":[{
                "id":"model-instance","model":{"resource":"model","sha256":Digest::of(b"original")},
                "transform":{"translation_mm":[0,0,0],"rotation_xyzw":[0,0,0,1],"scale":[1,1,1]}
            }]
        }),
    )
    .to_bytes(&limits)
    .unwrap();
    let mut source = Source(BTreeMap::from([
        (assembly.path.clone(), bytes),
        (asset.path.clone(), b"original".to_vec()),
    ]));
    manifest.documents.push(assembly);
    manifest.assets.push(asset.clone());
    let export = |source: &Source| {
        package::export_from(
            Cursor::new(Vec::new()),
            &manifest,
            source,
            Compression::Stored,
            limits,
        )
    };
    let mut original = export(&source).unwrap();
    original.set_position(0);
    assert_eq!(package::verify_only(original, limits).unwrap(), manifest);
    source.0.insert(asset.path, b"mutated".to_vec());
    assert!(matches!(
        export(&source),
        Err(cirnet_format_project::Error::Conflict(_))
    ));
}

#[cfg(feature = "native")]
#[test]
fn file_export_detects_an_out_of_band_asset_change_before_publication() {
    use cirnet_format_project::{
        AssetEntry, Manifest,
        package::{self, Compression},
        storage::Project,
    };
    use std::{fs, ops::ControlFlow};

    let area = tempfile::tempdir().unwrap();
    let asset = area.path().join("model.bin");
    fs::write(&asset, b"old bytes").unwrap();
    let mut manifest = Manifest::new("test", "Test", vec!["engineering".into()]);
    manifest.assets.push(AssetEntry {
        id: "model".into(),
        path: ProjectPath::new("model.bin").unwrap(),
        media_type: "application/octet-stream".into(),
        extensions: Default::default(),
    });
    let project = Project::create(
        area.path().join("test.cirproj"),
        manifest,
        Limits::default(),
    )
    .unwrap();
    let destination = area.path().join("work.cirpkg");
    let mut changed = false;
    let result = package::export_file_with_progress(
        &destination,
        &project,
        Compression::Stored,
        |progress| {
            if progress.member == Some("model.bin") && progress.bytes == 9 && !changed {
                changed = true;
                fs::write(&asset, b"new bytes").unwrap();
            }
            ControlFlow::Continue(())
        },
    );
    assert!(changed);
    assert!(matches!(
        result,
        Err(cirnet_format_project::Error::Conflict(_))
    ));
    assert!(!destination.exists());
}
