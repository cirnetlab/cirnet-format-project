use cirnet_format_project::{CodecRegistry, Document, DocumentEntry, Limits, ProjectPath};
use serde_json::{Value, json};

fn validate(kind: &str, suffix: &str, payload: Value) -> cirnet_format_project::Result<()> {
    let entry = DocumentEntry {
        id: kind.into(),
        kind: kind.into(),
        schema_version: format!("cirnet-{kind}-1.1"),
        path: ProjectPath::new(format!("design.{suffix}")).unwrap(),
        title: None,
        links: vec![],
        extensions: Default::default(),
    };
    let limits = Limits::default();
    let bytes = Document::new(&entry, payload).to_bytes(&limits)?;
    CodecRegistry::new().validate_write(&entry, &bytes, &limits)
}

#[test]
fn authored_memory_words_match_the_declared_width_and_depth() {
    let mut payload = json!({
        "schematic":{
            "sheets":[{"id":"root","name":"Main"}],
            "instances":[{"id":"ram","reference":"U1","units":[],"component":{
                "library":{"library":{"resource":"library","sha256":"ab".repeat(32)},"version":"1"},
                "component":"ram","revision":"r1","variant":"default"
            }}],
            "points":[],"nets":[],"wires":[]
        },
        "memory":[{"instance":"ram","slot":"main","word_bits":64,"depth":2,"words":["0","ffffffffffffffff"]}]
    });
    validate("schematic", "cirsch", payload.clone()).unwrap();
    payload["memory"][0]["word_bits"] = json!(63);
    assert!(matches!(
        validate("schematic", "cirsch", payload.clone()),
        Err(cirnet_format_project::Error::Validation(_))
    ));
    payload["memory"][0]["word_bits"] = json!(64);
    payload["memory"][0]["depth"] = json!(1);
    assert!(matches!(
        validate("schematic", "cirsch", payload),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[test]
fn a_board_contact_belongs_to_at_most_one_intrinsic_node() {
    let mut payload = json!({
        "library":{"namespace":"test.boards","version":"1","name":"Boards","symbols":[],"footprints":[],"components":[]},
        "boards":[{
            "id":"trial-board","revision":"r1",
            "contacts":[{"id":"H1","position_mm":[0,0,0]},{"id":"H2","position_mm":[2.54,0,0]}],
            "nodes":[{"id":"row","contacts":["H1","H2"]}]
        }]
    });
    validate("library", "cirlib", payload.clone()).unwrap();
    payload["boards"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"duplicate","contacts":["H2"]}));
    assert!(matches!(
        validate("library", "cirlib", payload),
        Err(cirnet_format_project::Error::Validation(_))
    ));
}

#[cfg(feature = "native")]
#[test]
fn flexible_assembly_and_memory_round_trip_with_exact_reference_locks() {
    use cirnet_format_project::{
        AssetEntry, Digest, Error, Link, Manifest, Relationship,
        engineering::EngineeringDocument,
        package::{self, Compression},
        storage::Project,
    };
    use std::{fs, io::Cursor};

    let area = tempfile::tempdir().unwrap();
    let project_root = area.path().join("working");
    fs::create_dir(&project_root).unwrap();
    let mut manifest = Manifest::new("fixture", "Authored placement", vec!["electronics".into()]);
    let limits = Limits::default();
    let bytes = b"opaque synthetic model";
    manifest.assets.push(AssetEntry {
        id: "geometry".into(),
        path: ProjectPath::new("model.glb").unwrap(),
        media_type: "model/gltf-binary".into(),
        extensions: Default::default(),
    });
    fs::write(project_root.join("model.glb"), bytes).unwrap();
    let pin = json!({"resource":"geometry","sha256":Digest::of(bytes)});

    let fixture = |kind: &str, suffix: &str, links: Vec<Link>| DocumentEntry {
        id: kind.into(),
        kind: kind.into(),
        schema_version: format!("cirnet-{kind}-1.1"),
        path: ProjectPath::new(format!("{kind}.{suffix}")).unwrap(),
        title: None,
        links,
        extensions: Default::default(),
    };
    let dependency = Link {
        relationship: Relationship::Dependency,
        target: "geometry".into(),
    };
    let library_entry = fixture("library", "cirlib", vec![dependency]);
    let library = json!({
        "library":{"namespace":"example.parts","version":"r1","name":"Demo parts",
          "symbols":[{"id":"switch","units":[{"id":"main","pins":[{"id":"one","at_nm":[0,0]}]}]}],
          "footprints":[{"id":"demo","pads":[{"id":"1","at_nm":[0,0]}]}],
          "components":[{"id":"switch","revision":"r1","name":"Switch","pins":[{"id":"drive","function":"output"}],
              "variants":[{"id":"default","units":[{"symbol":"switch","unit":"main","pins":[{"symbol_pin":"one","logical_pin":"drive"}]}],
                "package":{"footprint":"demo","terminals":[{"id":"lead","logical_pin":"drive"}],"pads":[{"pad":"1","terminal":"lead"}]}}]}]},
        "ports":[{"component":"switch","revision":"r1","ports":[{"pin":"drive","direction":"output","width":1,"domain":"digital"}]}],
        "controls":[{"component":"switch","revision":"r1","controls":[{"id":"state","width":1}]}],
        "boards":[{"id":"board","revision":"b1","contacts":[{"id":"A1","position_mm":[0,0,0]},
            {"id":"B1","position_mm":[2.54,0,0]},{"id":"A2","position_mm":[0,0,2.54]}],
            "nodes":[{"id":"row1","contacts":["A1","B1"]}]}],
        "packages":[{"id":"radial","revision":"p1","component":"switch","component_revision":"r1","variant":"default","geometry":pin}],
        "mechanics":[{"id":"bent","revision":"m1","component":"switch","component_revision":"r1","variant":"default",
            "package":"radial","package_revision":"p1","geometry_revision":"g2","max_controls":2,"geometry":pin,
            "exits":[{"terminal":"lead","position_mm":[0,0,0],"direction":[0,-1,0]}]}]
    });
    let mut inconsistent_direction = library.clone();
    inconsistent_direction["ports"][0]["ports"][0]["direction"] = json!("input");
    assert!(matches!(
        validate("library", "cirlib", inconsistent_direction),
        Err(Error::Validation(_))
    ));
    let library_bytes = Document::new(&library_entry, library)
        .to_bytes(&limits)
        .unwrap();
    let library_ref = json!({"library":{"resource":"library","sha256":Digest::of(&library_bytes)},"version":"r1"});
    let component =
        json!({"library":library_ref,"component":"switch","revision":"r1","variant":"default"});
    let use_lib = Link {
        relationship: Relationship::Library,
        target: "library".into(),
    };
    let schematic_entry = fixture("schematic", "cirsch", vec![use_lib.clone()]);
    let schematic = json!({
        "schematic":{"sheets":[{"id":"root","name":"Main"}],"instances":[{"id":"source","reference":"SW1","component":component,
            "units":[{"id":"symbol","sheet":"root","symbol":"switch","unit":"main","position_nm":[9007199254740993i64,0],"orientation":"0"}]}],
            "points":[{"id":"signal","sheet":"root","position_nm":[0,0],"kind":"pin",
                "pin":{"instance":"source","placement":"symbol","symbol_pin":"one","logical_pin":"drive"}}],
            "nets":[{"id":"signal","points":["signal"]}],"wires":[],
            "extensions":{"example.precision":9007199254740993i64}},
        "memory":[{"instance":"source","slot":"pattern","word_bits":64,"depth":2,"words":["0","ffffffffffffffff"]}],
        "initial_controls":[{"instance":"source","control":"state","value":"1"}],
        "net_domains":[{"net":"signal","domain":"digital"}]
    });
    let schematic_bytes = Document::new(&schematic_entry, schematic)
        .to_bytes(&limits)
        .unwrap();
    let assembly_entry = fixture(
        "assembly",
        "cir3d",
        vec![
            use_lib,
            Link {
                relationship: Relationship::Reference,
                target: "schematic".into(),
            },
        ],
    );
    let transform = json!({"translation_mm":[0,0,0],"rotation_xyzw":[0,0,0,1],"scale":[1,1,1]});
    let mut assembly = json!({
        "assembly":{"name":"Bench","instances":[{"id":"board","transform":transform},
          {"id":"switch","parent":"board","transform":transform,"schematic":{
            "document":{"resource":"schematic","sha256":Digest::of(&schematic_bytes)},"instance":"source"}}]},
        "boards":[{"instance":"board","board":{"library":library_ref,"board":"board","revision":"b1"}}],
        "parts":[{"instance":"switch","component":component,"package":"radial","package_revision":"p1",
            "profile":"bent","profile_revision":"m1","geometry_revision":"g2"}],
        "mounts":[{"instance":"switch","board":"board","mode":"flexible","contacts":[{"terminal":"lead","contact":"A1"}],
            "leads":[{"terminal":"lead","control_points_mm":[[0,1,0],[0,2,0]]}]}],
        "jumpers":[{"id":"J1","start":{"board":"board","contact":"B1"},"end":{"board":"board","contact":"A2"},
           "color_rgb":[255,70,0],"diameter_mm":0.5,"mode":"free"}]
    });
    let assembly_bytes = Document::new(&assembly_entry, assembly.clone())
        .to_bytes(&limits)
        .unwrap();
    for (entry, data) in [
        (&library_entry, &library_bytes),
        (&schematic_entry, &schematic_bytes),
        (&assembly_entry, &assembly_bytes),
    ] {
        fs::write(project_root.join(entry.path.as_path()), data).unwrap();
        manifest.documents.push(entry.clone());
    }
    let mut project =
        Project::create(project_root.join("board.cirproj"), manifest, limits).unwrap();
    project.validate_engineering_full().unwrap();
    let (library, _) =
        EngineeringDocument::decode(&library_entry, &library_bytes, &limits).unwrap();
    let EngineeringDocument::AuthoredLibrary(library) = library else {
        panic!("typed library")
    };
    let boards = library.boards.unwrap();
    let nodes = boards[0].contact_nodes().unwrap();
    assert_eq!(nodes.iter().filter(|(_, group)| group.is_some()).count(), 2);
    let archive = package::export(Cursor::new(Vec::new()), &project, Compression::Stored).unwrap();
    let imported = package::verify(Cursor::new(archive.into_inner()), area.path(), limits)
        .unwrap()
        .publish(area.path().join("imported"))
        .unwrap();
    assert_eq!(
        imported.read_document("schematic").unwrap().bytes,
        schematic_bytes
    );
    assert_eq!(
        imported.read_document("assembly").unwrap().bytes,
        assembly_bytes
    );
    assert_eq!(fs::read(imported.root().join("model.glb")).unwrap(), bytes);

    use cirnet_format_project::transaction::{ChangeSet, ResourceWrite, WriteMode};
    let revisions = project
        .read_revisions(&["assembly", "library", "schematic", "geometry"])
        .unwrap();
    let relocated = ProjectPath::new("relocated.cir3d").unwrap();
    let mut next = project.manifest().clone();
    next.documents
        .iter_mut()
        .find(|entry| entry.id == "assembly")
        .unwrap()
        .path = relocated.clone();
    let mut update = ChangeSet::new(project.revision().clone());
    update.include_read_set(&revisions).unwrap();
    update.set_manifest(next);
    update.write(ResourceWrite::new(
        "assembly",
        relocated.clone(),
        WriteMode::Relocate,
        Cursor::new(&assembly_bytes),
    ));
    project.apply(update, &CodecRegistry::new()).unwrap();
    project.validate_engineering_full().unwrap();
    assert_eq!(
        project.read_document("assembly").unwrap().bytes,
        assembly_bytes
    );
    fs::write(project_root.join("model.glb"), b"changed model").unwrap();
    assert!(matches!(
        project.validate_engineering(),
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        project.validate_engineering_full(),
        Err(Error::Conflict(_))
    ));
    fs::write(project_root.join("model.glb"), bytes).unwrap();
    project.validate_engineering().unwrap();

    assembly["mounts"][0]["contacts"][0]["contact"] = json!("missing");
    let mut relocated_entry = assembly_entry;
    relocated_entry.path = relocated.clone();
    let rejected = Document::new(&relocated_entry, assembly)
        .to_bytes(&limits)
        .unwrap();
    let revisions = project
        .read_revisions(&["assembly", "library", "schematic", "geometry"])
        .unwrap();
    let mut change = ChangeSet::new(project.revision().clone());
    change.include_read_set(&revisions).unwrap();
    change.write(ResourceWrite::new(
        "assembly",
        relocated.clone(),
        WriteMode::Replace,
        Cursor::new(&rejected),
    ));
    assert!(matches!(
        project.apply(change, &CodecRegistry::new()),
        Err(Error::Missing(_))
    ));
    assert_eq!(
        project.read_document("assembly").unwrap().bytes,
        assembly_bytes
    );
    project.validate_engineering().unwrap();
    project.validate_engineering_full().unwrap();
    fs::write(project_root.join(relocated.as_path()), rejected).unwrap();
    assert!(matches!(
        project.validate_engineering(),
        Err(Error::Missing(_))
    ));
    assert!(matches!(
        project.validate_engineering_full(),
        Err(Error::Missing(_))
    ));
}
