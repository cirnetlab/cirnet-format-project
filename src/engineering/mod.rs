//! Typed versioned CIRNET library, schematic and assembly documents.

mod assembly;
mod authored;
mod library;
#[cfg(feature = "native")]
mod native;
mod project;
mod schematic;
mod shared;
mod wire;

pub use assembly::*;
pub use authored::*;
pub use library::*;
#[cfg(feature = "native")]
pub(crate) use native::{ProposedBytes, validate_candidate};
pub use project::{CheckedEngineeringBytes, EngineeringIndex};
pub use schematic::*;
pub use shared::{Id, Properties};

use crate::{
    Digest, Document, DocumentEntry, DocumentRead, Error, Limits, Result, decode_document,
};
use serde::Deserialize;
use serde_json::{Number, Value};
use wire::{Wire, choices, record};

pub const LIBRARY_V1: &str = "cirnet-library-1.0";
pub const SCHEMATIC_V1: &str = "cirnet-schematic-1.0";
pub const ASSEMBLY_V1: &str = "cirnet-assembly-1.0";
pub const LIBRARY_V1_1: &str = "cirnet-library-1.1";
pub const SCHEMATIC_V1_1: &str = "cirnet-schematic-1.1";
pub const ASSEMBLY_V1_1: &str = "cirnet-assembly-1.1";

record! {
    /// A manifest resource locked to the SHA-256 of its exact authored bytes.
    PinnedResource { resource: Id, sha256: Digest; }
}

record! {
    /// An exact dependency on a project-registered engineering library.
    LibraryReference { library: PinnedResource, version: Id; }
}

record! {
    /// Exact library, component revision and variant identity.
    ComponentReference { library: LibraryReference, component: Id, revision: Id, variant: Id; }
}

choices! {
    /// Canonical electrical units. Decimal numbers are retained without binary rounding.
    ElectricalUnit {
        Ohm = "ohm", Farad = "farad", Henry = "henry", Volt = "volt", Ampere = "ampere",
        Watt = "watt", Hertz = "hertz", Celsius = "celsius", Ratio = "ratio", Second = "second"
    }
}

record! {
    ElectricalValue { id: Id, value: Number, unit: ElectricalUnit; tolerance_ppm: u32 }
}

/// Selection follows the document kind and exact independent schema version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EngineeringSchema {
    LibraryV1,
    SchematicV1,
    AssemblyV1,
    LibraryV1_1,
    SchematicV1_1,
    AssemblyV1_1,
}

impl EngineeringSchema {
    pub const ALL: [Self; 6] = [
        Self::LibraryV1,
        Self::SchematicV1,
        Self::AssemblyV1,
        Self::LibraryV1_1,
        Self::SchematicV1_1,
        Self::AssemblyV1_1,
    ];

    pub fn kind(self) -> &'static str {
        match self {
            Self::LibraryV1 | Self::LibraryV1_1 => "library",
            Self::SchematicV1 | Self::SchematicV1_1 => "schematic",
            Self::AssemblyV1 | Self::AssemblyV1_1 => "assembly",
        }
    }

    pub fn version(self) -> &'static str {
        match self {
            Self::LibraryV1 => LIBRARY_V1,
            Self::SchematicV1 => SCHEMATIC_V1,
            Self::AssemblyV1 => ASSEMBLY_V1,
            Self::LibraryV1_1 => LIBRARY_V1_1,
            Self::SchematicV1_1 => SCHEMATIC_V1_1,
            Self::AssemblyV1_1 => ASSEMBLY_V1_1,
        }
    }

    pub fn for_entry(entry: &DocumentEntry) -> Option<Self> {
        Some(match (entry.kind.as_str(), entry.schema_version.as_str()) {
            ("library", LIBRARY_V1) => Self::LibraryV1,
            ("schematic", SCHEMATIC_V1) => Self::SchematicV1,
            ("assembly", ASSEMBLY_V1) => Self::AssemblyV1,
            ("library", LIBRARY_V1_1) => Self::LibraryV1_1,
            ("schematic", SCHEMATIC_V1_1) => Self::SchematicV1_1,
            ("assembly", ASSEMBLY_V1_1) => Self::AssemblyV1_1,
            _ => return None,
        })
    }

    /// Draft 2020-12 schema for the payload inside the shared JSON envelope.
    pub fn payload_schema(self) -> Value {
        let mut value = match self {
            Self::LibraryV1 => Library::schema(),
            Self::SchematicV1 => Schematic::schema(),
            Self::AssemblyV1 => Assembly::schema(),
            Self::LibraryV1_1 => AuthoredLibrary::schema(),
            Self::SchematicV1_1 => AuthoredSchematic::schema(),
            Self::AssemblyV1_1 => AuthoredAssembly::schema(),
        };
        value["$schema"] = "https://json-schema.org/draft/2020-12/schema".into();
        value["title"] = self.version().into();
        value
    }

    pub(super) fn parse(self, payload: Value) -> Result<EngineeringDocument> {
        self.deserialize(payload)
    }

    fn deserialize<'de>(
        self,
        payload: impl serde::Deserializer<'de, Error = serde_json::Error>,
    ) -> Result<EngineeringDocument> {
        let document = match self {
            Self::LibraryV1 => EngineeringDocument::Library(Deserialize::deserialize(payload)?),
            Self::SchematicV1 => EngineeringDocument::Schematic(Deserialize::deserialize(payload)?),
            Self::AssemblyV1 => EngineeringDocument::Assembly(Deserialize::deserialize(payload)?),
            Self::LibraryV1_1 => {
                EngineeringDocument::AuthoredLibrary(Deserialize::deserialize(payload)?)
            }
            Self::SchematicV1_1 => {
                EngineeringDocument::AuthoredSchematic(Deserialize::deserialize(payload)?)
            }
            Self::AssemblyV1_1 => {
                EngineeringDocument::AuthoredAssembly(Deserialize::deserialize(payload)?)
            }
        };
        document.validate()?;
        Ok(document)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineeringDocument {
    Library(Library),
    Schematic(Schematic),
    Assembly(Assembly),
    AuthoredLibrary(AuthoredLibrary),
    AuthoredSchematic(AuthoredSchematic),
    AuthoredAssembly(AuthoredAssembly),
}

impl EngineeringDocument {
    pub fn schema(&self) -> EngineeringSchema {
        match self {
            Self::Library(_) => EngineeringSchema::LibraryV1,
            Self::Schematic(_) => EngineeringSchema::SchematicV1,
            Self::Assembly(_) => EngineeringSchema::AssemblyV1,
            Self::AuthoredLibrary(_) => EngineeringSchema::LibraryV1_1,
            Self::AuthoredSchematic(_) => EngineeringSchema::SchematicV1_1,
            Self::AuthoredAssembly(_) => EngineeringSchema::AssemblyV1_1,
        }
    }

    /// Check invariants that can be decided without access to other documents.
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Library(value) => value.validate(),
            Self::Schematic(value) => value.validate(),
            Self::Assembly(value) => value.validate(),
            Self::AuthoredLibrary(value) => value.validate(),
            Self::AuthoredSchematic(value) => value.validate(),
            Self::AuthoredAssembly(value) => value.validate(),
        }
    }

    /// Parse a bounded envelope and return the typed payload and preserved envelope extensions.
    pub fn decode(
        entry: &DocumentEntry,
        bytes: &[u8],
        limits: &Limits,
    ) -> Result<(Self, crate::Extensions)> {
        let schema = EngineeringSchema::for_entry(entry).ok_or_else(|| unsupported(entry))?;
        let DocumentRead::Envelope(document) = decode_document(entry, bytes, limits)? else {
            return Err(unsupported(entry));
        };
        Ok((schema.parse(document.payload)?, document.extensions))
    }

    /// Encode through the existing deterministic envelope writer.
    pub fn encode(
        &self,
        entry: &DocumentEntry,
        extensions: crate::Extensions,
        limits: &Limits,
    ) -> Result<Vec<u8>> {
        if EngineeringSchema::for_entry(entry) != Some(self.schema()) {
            return Err(unsupported(entry));
        }
        self.validate()?;
        let payload = match self {
            Self::Library(value) => serde_json::to_value(value)?,
            Self::Schematic(value) => serde_json::to_value(value)?,
            Self::Assembly(value) => serde_json::to_value(value)?,
            Self::AuthoredLibrary(value) => serde_json::to_value(value)?,
            Self::AuthoredSchematic(value) => serde_json::to_value(value)?,
            Self::AuthoredAssembly(value) => serde_json::to_value(value)?,
        };
        let mut document = Document::new(entry, payload);
        document.extensions = extensions;
        document.to_bytes(limits)
    }
}

fn unsupported(entry: &DocumentEntry) -> Error {
    Error::Unsupported {
        domain: "engineering schema",
        version: entry.schema_version.clone(),
    }
}

/// Validate a supported engineering payload after the envelope was checked.
pub(crate) fn validate_decoded(entry: &DocumentEntry, read: &DocumentRead<'_>) -> Result<()> {
    if let (Some(schema), DocumentRead::Envelope(document)) =
        (EngineeringSchema::for_entry(entry), read)
    {
        schema.deserialize(&document.payload)?;
    }
    Ok(())
}

pub(crate) fn validate_registered(entry: &DocumentEntry, bytes: &[u8]) -> Result<()> {
    EngineeringDocument::decode(entry, bytes, &Limits::default()).map(|_| ())
}
