use cirnet_format_project::engineering::EngineeringSchema;
use std::{fs, io::Write, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: engineering_schemas OUTPUT_DIRECTORY")?;
    fs::create_dir_all(&path)?;
    for schema in EngineeringSchema::ALL {
        let mut file = fs::File::create(path.join(format!("{}.schema.json", schema.version())))?;
        serde_json::to_writer_pretty(&mut file, &schema.payload_schema())?;
        file.write_all(b"\n")?;
    }
    Ok(())
}
