use super::{
    ComponentReference, EngineeringDocument, EngineeringSchema, Id, PinnedResource, shared::invalid,
};
use crate::{
    Digest, Document, DocumentEntry, DocumentRead, Error, Limits, Manifest, Relationship, Resource,
    ResourceOwner, Result,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// Reference validation for a project snapshot. Supply documents and digests from the same
/// immutable read context. Format Core never resolves a missing dependency over the network.
#[derive(Default)]
pub struct EngineeringIndex {
    observed: HashMap<String, Arc<Observation>>,
    order: Vec<String>,
    facts: usize,
}

struct Observation {
    schema: EngineeringSchema,
    revision: Digest,
    understood: bool,
    facts: DocumentFacts,
}

#[derive(Default)]
struct DocumentFacts {
    library: Option<LibraryFacts>,
    schematic: HashMap<Id, usize>,
    requirements: Vec<Requirement>,
    count: usize,
}

struct LibraryFacts {
    version: Id,
    variants: HashMap<(Id, Id, Id), VariantFacts>,
    board_contacts: HashMap<(Id, Id), HashSet<Id>>,
    packages: HashMap<(Id, Id), PackageFacts>,
    profiles: HashMap<(Id, Id), ProfileFacts>,
}

struct PackageFacts {
    component: Id,
    component_revision: Id,
    variant: Id,
}

struct ProfileFacts {
    package: Id,
    package_revision: Id,
    geometry_revision: Id,
    exits: HashSet<Id>,
    max_controls: Option<u32>,
}

#[derive(Default)]
struct VariantFacts {
    units: HashMap<(Id, Id), HashMap<Id, Id>>,
    parameters: HashMap<Id, super::ElectricalUnit>,
    terminals: HashSet<Id>,
    writable_inputs: HashSet<Id>,
    controls: HashMap<Id, u32>,
}

enum Requirement {
    Asset(PinnedResource),
    Model(PinnedResource),
    Library(super::LibraryReference),
    Schematic(super::InstanceReference, Option<Box<ComponentReference>>),
    Component(Box<ComponentUse>),
    Board(Box<BoardUse>),
    Physical(Box<super::PhysicalPart>, Option<Box<MountFacts>>),
    Input(Box<ComponentReference>, Id),
    Control(Box<ComponentReference>, Id, u32),
}

struct MountFacts {
    terminals: Vec<Id>,
    leads: Vec<(Id, usize)>,
}

struct BoardUse {
    reference: super::BoardReference,
    contacts: Vec<Id>,
}

struct ComponentUse {
    component: ComponentReference,
    units: Vec<(Id, Id)>,
    pins: Vec<((Id, Id), Id, Id)>,
    parameters: Vec<(Id, super::ElectricalUnit)>,
}

/// Immutable bytes together with the digest computed by Format Core.
#[derive(Debug)]
pub struct CheckedEngineeringBytes<'a> {
    bytes: &'a [u8],
    revision: Digest,
}

impl<'a> CheckedEngineeringBytes<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            revision: Digest::of(bytes),
        }
    }

    pub fn revision(&self) -> &Digest {
        &self.revision
    }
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
        self.observe_payload(entry, read, limits, revision)
            .map(|_| ())
    }

    /// Collect reference facts and return the same validated typed document and extensions.
    ///
    /// The caller may compare the checked byte digest with its expected revision before
    /// calling. Envelope identity, schema and limits are checked here. Cross-document
    /// references still require [Self::validate] against a coherent manifest and digest provider.
    /// An unknown schema or opaque envelope returns no typed document.
    pub fn observe_decoded(
        &mut self,
        entry: &DocumentEntry,
        input: CheckedEngineeringBytes<'_>,
        limits: &Limits,
    ) -> Result<Option<(EngineeringDocument, crate::Extensions)>> {
        let read = crate::decode_document(entry, input.bytes, limits)?;
        self.observe_payload(entry, read, limits, || input.revision)
    }

    fn observe_payload(
        &mut self,
        entry: &DocumentEntry,
        read: DocumentRead<'_>,
        limits: &Limits,
        revision: impl FnOnce() -> Digest,
    ) -> Result<Option<(EngineeringDocument, crate::Extensions)>> {
        let Some(schema) = EngineeringSchema::for_entry(entry) else {
            return Ok(None);
        };
        let mut facts = DocumentFacts::default();
        let decoded = if let DocumentRead::Envelope(Document {
            payload,
            extensions,
            ..
        }) = read
        {
            let domain = schema.parse(payload)?;
            facts.observe_domain(&domain, limits)?;
            Some((domain, extensions))
        } else {
            None
        };
        self.insert(
            entry,
            Arc::new(Observation {
                schema,
                revision: revision(),
                understood: decoded.is_some(),
                facts,
            }),
            limits,
        )?;
        Ok(decoded)
    }

    #[cfg(feature = "native")]
    pub(crate) fn reuse(
        &mut self,
        previous: &Self,
        entry: &DocumentEntry,
        revision: &Digest,
        limits: &Limits,
    ) -> Result<bool> {
        if let Some(value) = previous.observed.get(&entry.id)
            && Some(value.schema) == EngineeringSchema::for_entry(entry)
            && &value.revision == revision
        {
            self.insert(entry, Arc::clone(value), limits)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn insert(
        &mut self,
        entry: &DocumentEntry,
        value: Arc<Observation>,
        limits: &Limits,
    ) -> Result<()> {
        if self.observed.contains_key(&entry.id) {
            return Err(invalid(format!("document {} observed twice", entry.id)));
        }
        let count = self.facts.saturating_add(value.facts.count);
        check_facts(count, limits)?;
        self.facts = count;
        self.order.push(entry.id.clone());
        self.observed.insert(entry.id.clone(), value);
        Ok(())
    }
}

impl DocumentFacts {
    fn schematic_component(&self, id: &Id) -> Option<&ComponentReference> {
        let index = *self.schematic.get(id)?;
        let Requirement::Component(usage) = &self.requirements[index] else {
            unreachable!("schematic instance indexes a component requirement");
        };
        Some(&usage.component)
    }

    fn observe_domain(&mut self, domain: &EngineeringDocument, limits: &Limits) -> Result<()> {
        match domain {
            EngineeringDocument::Library(library) => self.library(library, limits)?,
            EngineeringDocument::Schematic(schematic) => self.schematic(schematic, limits)?,
            EngineeringDocument::Assembly(assembly) => {
                self.assembly(assembly, limits, &HashMap::new())?
            }
            EngineeringDocument::AuthoredLibrary(library) => {
                self.authored_library(library, limits)?
            }
            EngineeringDocument::AuthoredSchematic(schematic) => {
                self.schematic(&schematic.schematic, limits)?;
                for memory in schematic.memory.iter().flatten() {
                    if let Some(asset) = &memory.asset {
                        self.require(Requirement::Asset(asset.clone()), limits)?;
                    }
                }
                for input in schematic.initial_inputs.iter().flatten() {
                    let component = self
                        .schematic_component(&input.instance)
                        .expect("collected instances");
                    self.require(
                        Requirement::Input(Box::new(component.clone()), input.pin.clone()),
                        limits,
                    )?;
                }
                for input in schematic.initial_controls.iter().flatten() {
                    let component = self
                        .schematic_component(&input.instance)
                        .expect("collected instances");
                    self.require(
                        Requirement::Control(
                            Box::new(component.clone()),
                            input.control.clone(),
                            super::authored::word_bits(&input.value)
                                .expect("validated control value"),
                        ),
                        limits,
                    )?;
                }
            }
            EngineeringDocument::AuthoredAssembly(assembly) => {
                self.authored_assembly(assembly, limits)?
            }
        }
        Ok(())
    }

    fn library(&mut self, library: &super::Library, limits: &Limits) -> Result<()> {
        let mut facts = LibraryFacts {
            version: library.version.clone(),
            variants: HashMap::new(),
            board_contacts: HashMap::new(),
            packages: HashMap::new(),
            profiles: HashMap::new(),
        };
        for definition in library.dependencies.iter().flatten() {
            self.require(Requirement::Library(definition.clone()), limits)?;
        }
        for symbol in &library.symbols {
            if let Some(asset) = &symbol.artwork {
                self.require(Requirement::Asset(asset.clone()), limits)?;
            }
        }
        for footprint in &library.footprints {
            if let Some(asset) = &footprint.artwork {
                self.require(Requirement::Asset(asset.clone()), limits)?;
            }
        }
        for component in &library.components {
            for datasheet in component.datasheets.iter().flatten() {
                self.require(Requirement::Asset(datasheet.clone()), limits)?;
            }
            for variant in &component.variants {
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
                for unit in &variant.units {
                    self.charge(unit.pins.len(), limits)?;
                    fact.units.insert(
                        (unit.symbol.clone(), unit.unit.clone()),
                        unit.pins
                            .iter()
                            .map(|p| (p.symbol_pin.clone(), p.logical_pin.clone()))
                            .collect(),
                    );
                }
                facts.variants.insert(
                    (
                        component.id.clone(),
                        component.revision.clone(),
                        variant.id.clone(),
                    ),
                    fact,
                );
                for model in variant.models.iter().flatten() {
                    self.require(Requirement::Model(model.model.clone()), limits)?;
                }
                for simulation in variant.simulation.iter().flatten() {
                    self.require(Requirement::Asset(simulation.model.clone()), limits)?;
                }
            }
        }
        self.library = Some(facts);
        Ok(())
    }

    fn schematic(&mut self, schematic: &super::Schematic, limits: &Limits) -> Result<()> {
        let mut uses = HashMap::with_capacity(schematic.instances.len());
        self.schematic.reserve(schematic.instances.len());
        for instance in &schematic.instances {
            let units: HashMap<_, _> = instance
                .units
                .iter()
                .map(|place| (&place.id, (&place.symbol, &place.unit)))
                .collect();
            let parameters: Vec<_> = instance
                .parameters
                .iter()
                .flatten()
                .map(|p| (p.id.clone(), p.unit))
                .collect();
            self.charge(1 + units.len() + parameters.len(), limits)?;
            uses.insert(
                &instance.id,
                (
                    units,
                    ComponentUse {
                        component: instance.component.clone(),
                        units: vec![],
                        pins: vec![],
                        parameters,
                    },
                ),
            );
        }
        for pin in schematic
            .points
            .iter()
            .filter_map(|point| point.pin.as_ref())
        {
            self.charge(1, limits)?;
            let (units, usage) = uses.get_mut(&pin.instance).expect("validated pin instance");
            let (symbol, unit) = units[&pin.placement];
            usage.pins.push((
                (symbol.clone(), unit.clone()),
                pin.symbol_pin.clone(),
                pin.logical_pin.clone(),
            ));
        }
        for instance in &schematic.instances {
            let (units, mut usage) = uses.remove(&instance.id).expect("collected instance");
            usage.units = units
                .into_values()
                .map(|(symbol, unit)| (symbol.clone(), unit.clone()))
                .collect();
            usage.units.sort_unstable();
            let index = self.requirements.len();
            self.require(Requirement::Component(Box::new(usage)), limits)?;
            self.schematic.insert(instance.id.clone(), index);
        }
        Ok(())
    }

    fn assembly(
        &mut self,
        assembly: &super::Assembly,
        limits: &Limits,
        part_components: &HashMap<&super::Id, &ComponentReference>,
    ) -> Result<()> {
        for instance in &assembly.instances {
            if let Some(model) = &instance.model {
                self.require(Requirement::Model(model.clone()), limits)?;
            }
            let component = instance
                .component
                .as_ref()
                .or_else(|| part_components.get(&instance.id).copied());
            if let Some(schematic) = &instance.schematic {
                self.require(
                    Requirement::Schematic(schematic.clone(), component.cloned().map(Box::new)),
                    limits,
                )?;
            }
            if let Some(component) = component {
                self.require(
                    Requirement::Component(Box::new(ComponentUse {
                        component: component.clone(),
                        units: vec![],
                        pins: vec![],
                        parameters: vec![],
                    })),
                    limits,
                )?;
            }
        }
        Ok(())
    }

    fn authored_library(
        &mut self,
        authored: &super::AuthoredLibrary,
        limits: &Limits,
    ) -> Result<()> {
        let physical: HashSet<_> = authored
            .packages
            .iter()
            .flatten()
            .map(|package| {
                (
                    &package.component,
                    &package.component_revision,
                    &package.variant,
                )
            })
            .collect();
        let mut terminals = HashMap::new();
        for component in &authored.library.components {
            for variant in &component.variants {
                if physical.contains(&(&component.id, &component.revision, &variant.id))
                    && let Some(package) = variant.package.as_ref()
                {
                    self.charge(package.terminals.len(), limits)?;
                    terminals.insert(
                        (
                            component.id.clone(),
                            component.revision.clone(),
                            variant.id.clone(),
                        ),
                        package
                            .terminals
                            .iter()
                            .map(|terminal| terminal.id.clone())
                            .collect(),
                    );
                }
            }
        }
        self.library(&authored.library, limits)?;
        let mut library = self.library.take().expect("collected library");
        for board in authored.boards.iter().flatten() {
            self.charge(1 + board.contacts.len(), limits)?;
            library.board_contacts.insert(
                (board.id.clone(), board.revision.clone()),
                board
                    .contacts
                    .iter()
                    .map(|contact| contact.id.clone())
                    .collect(),
            );
            if let Some(model) = &board.model {
                self.require(Requirement::Model(model.clone()), limits)?;
            }
            if let Some(insertion) = &board.insertion {
                self.require(Requirement::Asset(insertion.clone()), limits)?;
            }
        }
        for package in authored.packages.iter().flatten() {
            self.charge(1, limits)?;
            if let Some(model) = &package.geometry {
                self.require(Requirement::Model(model.clone()), limits)?;
            }
            library.packages.insert(
                (package.id.clone(), package.revision.clone()),
                PackageFacts {
                    component: package.component.clone(),
                    component_revision: package.component_revision.clone(),
                    variant: package.variant.clone(),
                },
            );
        }
        for profile in authored.mechanics.iter().flatten() {
            self.charge(1 + profile.exits.len(), limits)?;
            if let Some(model) = &profile.geometry {
                self.require(Requirement::Model(model.clone()), limits)?;
            }
            library.profiles.insert(
                (profile.id.clone(), profile.revision.clone()),
                ProfileFacts {
                    package: profile.package.clone(),
                    package_revision: profile.package_revision.clone(),
                    geometry_revision: profile.geometry_revision.clone(),
                    max_controls: profile.max_controls,
                    exits: profile
                        .exits
                        .iter()
                        .map(|item| item.terminal.clone())
                        .collect(),
                },
            );
        }
        let ports: HashMap<_, _> = authored
            .ports
            .iter()
            .flatten()
            .map(|set| {
                let inputs: HashSet<_> = set
                    .ports
                    .iter()
                    .filter(|port| {
                        port.width == 1
                            && port.direction != super::SignalDirection::Output
                            && matches!(
                                port.domain,
                                None | Some(
                                    super::SignalDomain::Digital | super::SignalDomain::Clock
                                )
                            )
                    })
                    .map(|port| port.pin.clone())
                    .collect();
                ((set.component.clone(), set.revision.clone()), inputs)
            })
            .collect();
        let controls: HashMap<_, HashMap<_, _>> = authored
            .controls
            .iter()
            .flatten()
            .map(|set| {
                (
                    (set.component.clone(), set.revision.clone()),
                    set.controls
                        .iter()
                        .map(|item| (item.id.clone(), item.width))
                        .collect(),
                )
            })
            .collect();
        for ((component, revision, variant_id), variant) in &mut library.variants {
            let key = (component.clone(), revision.clone());
            if let Some(ids) = terminals.remove(&(key.0.clone(), key.1.clone(), variant_id.clone()))
            {
                variant.terminals = ids;
            }
            if let Some(inputs) = ports.get(&key) {
                self.charge(inputs.len(), limits)?;
                variant.writable_inputs.clone_from(inputs);
            }
            if let Some(items) = controls.get(&key) {
                self.charge(items.len(), limits)?;
                variant.controls.clone_from(items);
            }
        }
        self.library = Some(library);
        Ok(())
    }

    fn authored_assembly(
        &mut self,
        authored: &super::AuthoredAssembly,
        limits: &Limits,
    ) -> Result<()> {
        let mut by_board: HashMap<_, Vec<_>> = HashMap::new();
        let mut by_part = HashMap::new();
        for mount in authored.mounts.iter().flatten() {
            self.charge(
                mount.contacts.len() + mount.leads.as_ref().map_or(0, Vec::len),
                limits,
            )?;
            by_board
                .entry(mount.board.clone())
                .or_default()
                .extend(mount.contacts.iter().map(|binding| binding.contact.clone()));
            by_part.insert(
                mount.instance.clone(),
                MountFacts {
                    terminals: mount
                        .contacts
                        .iter()
                        .map(|binding| binding.terminal.clone())
                        .collect(),
                    leads: mount
                        .leads
                        .iter()
                        .flatten()
                        .map(|lead| (lead.terminal.clone(), lead.control_points_mm.len()))
                        .collect(),
                },
            );
        }
        for jumper in authored.jumpers.iter().flatten() {
            for endpoint in [&jumper.start, &jumper.end] {
                self.charge(1, limits)?;
                by_board
                    .entry(endpoint.board.clone())
                    .or_default()
                    .push(endpoint.contact.clone());
            }
        }
        for board in authored.boards.iter().flatten() {
            self.require(
                Requirement::Board(Box::new(BoardUse {
                    contacts: by_board.remove(&board.instance).unwrap_or_default(),
                    reference: board.board.clone(),
                })),
                limits,
            )?;
        }
        let parts = authored.parts.as_deref().unwrap_or_default();
        let part_components: HashMap<_, _> = parts
            .iter()
            .map(|part| (&part.instance, &part.component))
            .collect();
        self.assembly(&authored.assembly, limits, &part_components)?;
        for part in parts {
            let mount = by_part.remove(&part.instance).map(Box::new);
            self.require(Requirement::Physical(Box::new(part.clone()), mount), limits)?;
        }
        Ok(())
    }

    fn require(&mut self, requirement: Requirement, limits: &Limits) -> Result<()> {
        self.charge(1, limits)?;
        self.requirements.push(requirement);
        Ok(())
    }

    fn charge(&mut self, amount: usize, limits: &Limits) -> Result<()> {
        self.count = self.count.saturating_add(amount);
        check_facts(self.count, limits)
    }
}

fn check_facts(count: usize, limits: &Limits) -> Result<()> {
    crate::error::check_limit(
        "project engineering reference records",
        count as u64,
        limits.max_json_nodes as u64,
    )
}

impl EngineeringIndex {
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
            let value = self
                .observed
                .get(&entry.id)
                .ok_or_else(|| Error::Missing(format!("engineering document {}", entry.id)))?;
            if schema != value.schema {
                return Err(invalid(format!("observed schema differs for {}", entry.id)));
            }
            if value.understood {
                check(Resource::Document(entry), &value.revision)?;
            }
            count += 1;
        }
        if count != self.observed.len() {
            return Err(invalid("engineering index contains unregistered documents"));
        }
        if self.facts == 0 {
            return Ok(());
        }
        let graph = manifest.resource_graph(limits)?;
        let mut edges = HashMap::new();
        for (owner, requirement) in self.order.iter().flat_map(|owner| {
            self.observed[owner]
                .facts
                .requirements
                .iter()
                .map(move |requirement| (owner, requirement))
        }) {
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
                Requirement::Board(usage) => {
                    (Relationship::Library, &usage.reference.library.library)
                }
                Requirement::Physical(part, _) => {
                    (Relationship::Library, &part.component.library.library)
                }
                Requirement::Input(component, _) | Requirement::Control(component, _, _) => {
                    (Relationship::Library, &component.library.library)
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
                    let (_, variant) = self.variant(id, component)?;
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
                Requirement::Board(usage) => {
                    let reference = &usage.reference;
                    let library = self.library(id, &reference.library.version)?;
                    let contacts = library
                        .board_contacts
                        .get(&(reference.board.clone(), reference.revision.clone()))
                        .ok_or_else(|| {
                            Error::Missing(format!(
                                "board {}/{} in {id}",
                                reference.board, reference.revision
                            ))
                        })?;
                    if let Some(contact) = usage
                        .contacts
                        .iter()
                        .find(|contact| !contacts.contains(*contact))
                    {
                        return Err(Error::Missing(format!(
                            "contact {contact} on board {}",
                            reference.board
                        )));
                    }
                }
                Requirement::Physical(part, mount) => {
                    let (library, variant) = self.variant(id, &part.component)?;
                    let package = library
                        .packages
                        .get(&(part.package.clone(), part.package_revision.clone()))
                        .ok_or_else(|| {
                            Error::Missing(format!(
                                "package {}/{} in {id}",
                                part.package, part.package_revision
                            ))
                        })?;
                    if package.component != part.component.component
                        || package.component_revision != part.component.revision
                        || package.variant != part.component.variant
                    {
                        return Err(invalid(
                            "physical package is incompatible with the component revision or variant",
                        ));
                    }
                    if let (Some(profile), Some(revision)) = (&part.profile, &part.profile_revision)
                    {
                        let definition = library
                            .profiles
                            .get(&(profile.clone(), revision.clone()))
                            .ok_or_else(|| {
                                Error::Missing(format!(
                                    "mechanical profile {profile}/{revision} in {id}"
                                ))
                            })?;
                        if definition.package != part.package
                            || definition.package_revision != part.package_revision
                            || Some(&definition.geometry_revision)
                                != part.geometry_revision.as_ref()
                        {
                            return Err(invalid(
                                "physical part selects an incompatible profile or geometry revision",
                            ));
                        }
                        if let Some(mount) = mount
                            && mount.leads.iter().any(|(terminal, controls)| {
                                definition
                                    .max_controls
                                    .is_some_and(|limit| *controls > limit as usize)
                                    || !definition.exits.contains(terminal)
                            })
                        {
                            return Err(invalid(
                                "lead route exceeds its mechanical profile or lacks an exit",
                            ));
                        }
                    }
                    if mount.as_ref().is_some_and(|mount| {
                        mount
                            .terminals
                            .iter()
                            .any(|terminal| !variant.terminals.contains(terminal))
                    }) {
                        return Err(invalid(
                            "mount refers to a terminal absent from the exact variant",
                        ));
                    }
                }
                Requirement::Input(component, pin) => {
                    let (_, variant) = self.variant(id, component)?;
                    if !variant.writable_inputs.contains(pin) {
                        return Err(invalid(format!(
                            "authored input {pin} requires a single-bit digital or clock input port"
                        )));
                    }
                }
                Requirement::Control(component, control, bits) => {
                    let (_, variant) = self.variant(id, component)?;
                    if variant
                        .controls
                        .get(control)
                        .is_none_or(|width| bits > width)
                    {
                        return Err(invalid(format!(
                            "authored control {control} is absent or its value exceeds the declared width"
                        )));
                    }
                }
                Requirement::Schematic(reference, component) => {
                    let actual = self
                        .observed
                        .get(id)
                        .and_then(|value| value.facts.schematic_component(&reference.instance))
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
            .observed
            .get(id)
            .and_then(|value| value.facts.library.as_ref())
            .ok_or_else(|| Error::Missing(format!("typed library {id}")))?;
        if &facts.version != version {
            return Err(Error::Conflict(format!("library {id} version {version}")));
        }
        Ok(facts)
    }

    fn variant(
        &self,
        id: &str,
        component: &ComponentReference,
    ) -> Result<(&LibraryFacts, &VariantFacts)> {
        let library = self.library(id, &component.library.version)?;
        let key = (
            component.component.clone(),
            component.revision.clone(),
            component.variant.clone(),
        );
        let variant = library.variants.get(&key).ok_or_else(|| {
            Error::Missing(format!("component {}/{}/{} in {id}", key.0, key.1, key.2))
        })?;
        Ok((library, variant))
    }
}
