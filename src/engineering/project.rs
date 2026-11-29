use super::{
    ComponentReference, EngineeringDocument, EngineeringSchema, Id, PinnedResource, shared::invalid,
};
use crate::{
    Digest, Document, DocumentEntry, DocumentRead, Error, Limits, Manifest, Relationship, Resource,
    ResourceOwner, Result,
};
use std::collections::HashMap;

/// Reference validation for a project snapshot. Supply documents and digests from the same
/// immutable read context. Format Core never resolves a missing dependency over the network.
#[derive(Default)]
pub struct EngineeringIndex {
    libraries: HashMap<String, LibraryFacts>,
    schematics: HashMap<String, HashMap<Id, ComponentReference>>,
    requirements: Vec<(String, Requirement)>,
    observed: HashMap<String, (EngineeringSchema, Option<Digest>)>,
    facts: usize,
}

struct LibraryFacts {
    version: Id,
    variants: HashMap<(Id, Id, Id), VariantFacts>,
}

#[derive(Default)]
struct VariantFacts {
    units: HashMap<(Id, Id), HashMap<Id, Id>>,
    parameters: HashMap<Id, super::ElectricalUnit>,
}

enum Requirement {
    Asset(PinnedResource),
    Model(PinnedResource),
    Library(super::LibraryReference),
    Schematic(super::InstanceReference, Option<Box<ComponentReference>>),
    Component(Box<ComponentUse>),
}

struct ComponentUse {
    component: ComponentReference,
    units: Vec<(Id, Id)>,
    pins: Vec<((Id, Id), Id, Id)>,
    parameters: Vec<(Id, super::ElectricalUnit)>,
}

impl EngineeringIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inspect a bounded document and remember the reference facts for supported schemas.
    /// Unsupported documents can still be transported as opaque content.
    pub fn observe(&mut self, entry: &DocumentEntry, bytes: &[u8], limits: &Limits) -> Result<()> {
        let read = crate::decode_document(entry, bytes, limits)?;
        self.observe_read(entry, read, limits, || Digest::of(bytes))
    }

    pub(crate) fn observe_read(
        &mut self,
        entry: &DocumentEntry,
        read: DocumentRead<'_>,
        limits: &Limits,
        revision: impl FnOnce() -> Digest,
    ) -> Result<()> {
        let Some(schema) = EngineeringSchema::for_entry(entry) else {
            return Ok(());
        };
        if self.observed.contains_key(&entry.id) {
            return Err(invalid(format!("document {} observed twice", entry.id)));
        }
        let Some(payload) = (match read {
            DocumentRead::Envelope(Document { payload, .. }) => Some(payload),
            _ => None,
        }) else {
            self.observed.insert(entry.id.clone(), (schema, None));
            return Ok(());
        };
        let domain = schema.parse(payload)?;
        let requirements = self.requirements.len();
        let facts = self.facts;
        if let Err(error) = self.observe_domain(&entry.id, domain, limits) {
            self.requirements.truncate(requirements);
            self.facts = facts;
            return Err(error);
        }
        self.observed
            .insert(entry.id.clone(), (schema, Some(revision())));
        Ok(())
    }

    fn observe_domain(
        &mut self,
        id: &str,
        domain: EngineeringDocument,
        limits: &Limits,
    ) -> Result<()> {
        match domain {
            EngineeringDocument::Library(library) => {
                let mut facts = LibraryFacts {
                    version: library.version,
                    variants: HashMap::new(),
                };
                for definition in library.dependencies.into_iter().flatten() {
                    self.require(id, Requirement::Library(definition), limits)?;
                }
                for symbol in library.symbols {
                    if let Some(asset) = symbol.artwork {
                        self.require(id, Requirement::Asset(asset), limits)?;
                    }
                }
                for footprint in library.footprints {
                    if let Some(asset) = footprint.artwork {
                        self.require(id, Requirement::Asset(asset), limits)?;
                    }
                }
                for component in library.components {
                    for datasheet in component.datasheets.into_iter().flatten() {
                        self.require(id, Requirement::Asset(datasheet), limits)?;
                    }
                    for variant in component.variants {
                        let parameters: HashMap<_, _> = component
                            .parameters
                            .iter()
                            .flatten()
                            .map(|p| (p.id.clone(), p.unit))
                            .collect();
                        let mut fact = VariantFacts {
                            parameters,
                            ..VariantFacts::default()
                        };
                        self.charge(1 + fact.parameters.len() + variant.units.len(), limits)?;
                        for unit in variant.units {
                            self.charge(unit.pins.len(), limits)?;
                            fact.units.insert(
                                (unit.symbol, unit.unit),
                                unit.pins
                                    .into_iter()
                                    .map(|p| (p.symbol_pin, p.logical_pin))
                                    .collect(),
                            );
                        }
                        facts.variants.insert(
                            (component.id.clone(), component.revision.clone(), variant.id),
                            fact,
                        );
                        for model in variant.models.into_iter().flatten() {
                            self.require(id, Requirement::Model(model.model), limits)?;
                        }
                        for simulation in variant.simulation.into_iter().flatten() {
                            self.require(id, Requirement::Asset(simulation.model), limits)?;
                        }
                    }
                }
                self.libraries.insert(id.into(), facts);
            }
            EngineeringDocument::Schematic(schematic) => {
                let mut facts = HashMap::new();
                let mut uses = HashMap::new();
                let mut ordered = Vec::new();
                for instance in schematic.instances {
                    let units: HashMap<_, _> = instance
                        .units
                        .into_iter()
                        .map(|place| (place.id, (place.symbol, place.unit)))
                        .collect();
                    let parameters: Vec<_> = instance
                        .parameters
                        .into_iter()
                        .flatten()
                        .map(|p| (p.id, p.unit))
                        .collect();
                    self.charge(1 + units.len() + parameters.len(), limits)?;
                    facts.insert(instance.id.clone(), instance.component.clone());
                    ordered.push(instance.id.clone());
                    uses.insert(
                        instance.id,
                        (
                            units,
                            ComponentUse {
                                component: instance.component,
                                units: vec![],
                                pins: vec![],
                                parameters,
                            },
                        ),
                    );
                }
                for pin in schematic.points.into_iter().filter_map(|point| point.pin) {
                    self.charge(1, limits)?;
                    let (units, usage) =
                        uses.get_mut(&pin.instance).expect("validated pin instance");
                    usage.pins.push((
                        units[&pin.placement].clone(),
                        pin.symbol_pin,
                        pin.logical_pin,
                    ));
                }
                for instance in ordered {
                    let (units, mut usage) = uses.remove(&instance).expect("collected instance");
                    usage.units = units.into_values().collect();
                    usage.units.sort_unstable();
                    self.require(id, Requirement::Component(Box::new(usage)), limits)?;
                }
                self.schematics.insert(id.into(), facts);
            }
            EngineeringDocument::Assembly(assembly) => {
                for instance in assembly.instances {
                    if let Some(model) = instance.model {
                        self.require(id, Requirement::Model(model), limits)?;
                    }
                    if let Some(schematic) = instance.schematic {
                        self.require(
                            id,
                            Requirement::Schematic(
                                schematic,
                                instance.component.clone().map(Box::new),
                            ),
                            limits,
                        )?;
                    }
                    if let Some(component) = instance.component {
                        self.require(
                            id,
                            Requirement::Component(Box::new(ComponentUse {
                                component,
                                units: vec![],
                                pins: vec![],
                                parameters: vec![],
                            })),
                            limits,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Resolve and verify exact references against a validated manifest and byte digest provider.
    /// The provider is called at most once per relevant local resource.
    pub fn validate(
        &self,
        manifest: &Manifest,
        limits: &Limits,
        mut digest: impl FnMut(Resource<'_>) -> Result<Digest>,
    ) -> Result<()> {
        let mut verified = HashMap::new();
        let mut check = |resource: Resource<'_>, expected: &Digest| {
            let id = resource.id().to_owned();
            let actual = match verified.entry(id) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => entry.insert(digest(resource)?),
            };
            if actual != expected {
                return Err(Error::Conflict(format!(
                    "engineering resource revision {}",
                    resource.id()
                )));
            }
            Ok(())
        };
        let mut count = 0;
        for (entry, schema) in manifest
            .documents
            .iter()
            .filter_map(|entry| EngineeringSchema::for_entry(entry).map(|schema| (entry, schema)))
        {
            let (observed_schema, revision) = self
                .observed
                .get(&entry.id)
                .ok_or_else(|| Error::Missing(format!("engineering document {}", entry.id)))?;
            if schema != *observed_schema {
                return Err(invalid(format!("observed schema differs for {}", entry.id)));
            }
            if let Some(revision) = revision {
                check(Resource::Document(entry), revision)?;
            }
            count += 1;
        }
        if count != self.observed.len() {
            return Err(invalid("engineering index contains unregistered documents"));
        }
        if self.requirements.is_empty() {
            return Ok(());
        }
        let graph = manifest.resource_graph(limits)?;
        let mut edges = HashMap::new();
        for (owner, requirement) in &self.requirements {
            let registered = edges.entry(owner).or_insert_with(|| {
                graph
                    .outgoing(ResourceOwner::Document(owner))
                    .iter()
                    .map(|edge| ((edge.link.relationship, edge.target.id()), edge.target))
                    .collect::<HashMap<_, _>>()
            });
            let (relationship, pin) = match requirement {
                Requirement::Asset(pin) | Requirement::Model(pin) => {
                    (Relationship::Dependency, pin)
                }
                Requirement::Library(library) => (Relationship::Library, &library.library),
                Requirement::Schematic(reference, _) => {
                    (Relationship::Reference, &reference.document)
                }
                Requirement::Component(usage) => {
                    (Relationship::Library, &usage.component.library.library)
                }
            };
            let target = *registered
                .get(&(relationship, pin.resource.as_str()))
                .ok_or_else(|| {
                    Error::Missing(format!(
                        "{owner} requires {relationship:?} link to {}",
                        pin.resource
                    ))
                })?;
            let id = target.id();
            match requirement {
                Requirement::Asset(_) if !matches!(target, Resource::Asset(_)) => {
                    return Err(invalid(format!("{id} must be an asset")));
                }
                Requirement::Model(_)
                    if !matches!(target, Resource::Asset(_))
                        && !matches!(target, Resource::Document(entry) if manifest.is_cad_document(entry)) =>
                {
                    return Err(invalid(format!(
                        "{id} must be an asset or registered CAD document"
                    )));
                }
                Requirement::Library(library) => {
                    self.library(id, &library.version)?;
                }
                Requirement::Component(usage) => {
                    let component = &usage.component;
                    let library = self.library(id, &component.library.version)?;
                    let key = (
                        component.component.clone(),
                        component.revision.clone(),
                        component.variant.clone(),
                    );
                    let variant = library.variants.get(&key).ok_or_else(|| {
                        Error::Missing(format!("component {}/{}/{} in {id}", key.0, key.1, key.2))
                    })?;
                    if usage
                        .units
                        .iter()
                        .any(|unit| !variant.units.contains_key(unit))
                        || usage.pins.iter().any(|(unit, symbol, logical)| {
                            variant.units.get(unit).and_then(|pins| pins.get(symbol))
                                != Some(logical)
                        })
                        || usage.parameters.iter().any(|(id, unit)| {
                            variant
                                .parameters
                                .get(id)
                                .is_some_and(|declared| declared != unit)
                        })
                    {
                        return Err(invalid(format!(
                            "component use disagrees with pinned library {id}"
                        )));
                    }
                }
                Requirement::Schematic(reference, component) => {
                    let actual = self
                        .schematics
                        .get(id)
                        .and_then(|items| items.get(&reference.instance))
                        .ok_or_else(|| {
                            Error::Missing(format!(
                                "schematic instance {id}/{}",
                                reference.instance
                            ))
                        })?;
                    if component
                        .as_deref()
                        .is_some_and(|component| component != actual)
                    {
                        return Err(invalid(format!(
                            "assembly association disagrees with {id}/{}",
                            reference.instance
                        )));
                    }
                }
                _ => (),
            }
            check(target, &pin.sha256)?;
        }
        Ok(())
    }

    fn library(&self, id: &str, version: &Id) -> Result<&LibraryFacts> {
        let facts = self
            .libraries
            .get(id)
            .ok_or_else(|| Error::Missing(format!("typed library {id}")))?;
        if &facts.version != version {
            return Err(Error::Conflict(format!("library {id} version {version}")));
        }
        Ok(facts)
    }

    fn require(&mut self, owner: &str, requirement: Requirement, limits: &Limits) -> Result<()> {
        self.charge(1, limits)?;
        self.requirements.push((owner.into(), requirement));
        Ok(())
    }

    fn charge(&mut self, amount: usize, limits: &Limits) -> Result<()> {
        self.facts = self.facts.saturating_add(amount);
        crate::error::check_limit(
            "project engineering reference records",
            self.facts as u64,
            limits.max_json_nodes as u64,
        )
    }
}
