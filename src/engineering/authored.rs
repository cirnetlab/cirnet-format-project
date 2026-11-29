//! Authored physical and electrical data for the 1.1 domain schemas.

use super::{
    Assembly, ComponentReference, Id, Library, LibraryReference, PinFunction, PinnedResource,
    Properties, Schematic,
    shared::{indexed, invalid},
    wire::{choices, record},
};
use crate::Result;
use std::collections::{HashMap, HashSet};

choices! {
    SignalDomain {
        Digital = "digital", Analog = "analog", Power = "power", Ground = "ground",
        Clock = "clock", Mixed = "mixed"
    }
}
choices! { SignalDirection { Input = "input", Output = "output", Inout = "inout" } }
record! {
    /// A port declaration tied to a logical pin in an exact component revision.
    SignalPort { pin: Id, direction: SignalDirection, width: u32; domain: SignalDomain }
}
record! { ComponentPorts { component: Id, revision: Id, ports: Vec<SignalPort>; } }
record! { ControlDefinition { id: Id, width: u32; } }
record! { ComponentControls { component: Id, revision: Id, controls: Vec<ControlDefinition>; } }
record! {
    /// Reusable authored topology. Contacts excluded from nodes are individually isolated.
    BoardDefinition { id: Id, revision: Id, contacts: Vec<BoardContact>, nodes: Vec<BoardNode>;
        model: PinnedResource, insertion: PinnedResource, extensions: Properties }
}
record! { BoardContact { id: Id, position_mm: [f64; 3]; } }
record! { BoardNode { id: Id, contacts: Vec<Id>; } }
record! { BoardReference { library: LibraryReference, board: Id, revision: Id; } }
record! {
    /// Exact physical representation of a component variant's terminal and footprint definitions.
    PhysicalPackage {
        id: Id, revision: Id, component: Id, component_revision: Id, variant: Id;
        geometry: PinnedResource, lead_section: LeadSection, extensions: Properties,
    }
}
choices! { LeadSectionKind { Round = "round", Rectangular = "rectangular", Stamped = "stamped" } }
record! {
    LeadSection { kind: LeadSectionKind, width_mm: f64, thickness_mm: f64;
        shoulder_width_mm: f64 }
}
record! {
    MechanicalProfile {
        id: Id, revision: Id, component: Id, component_revision: Id, variant: Id,
        package: Id, package_revision: Id, geometry_revision: Id, exits: Vec<LeadExit>;
        min_length_mm: f64, max_length_mm: f64, bend_radius_mm: f64, body_clearance_mm: f64,
        max_controls: u32, contact_stub_mm: f64, exit_straight_mm: f64, body_lift_mm: f64,
        preferred_bend_radius_mm: f64, geometry: PinnedResource, extensions: Properties,
    }
}
record! { LeadExit { terminal: Id, position_mm: [f64; 3]; direction: [f64; 3] } }
record! {
    /// Library 1.1 keeps the 1.0 definitions and adds reusable physical and port definitions.
    AuthoredLibrary {
        library: Library;
        ports: Vec<ComponentPorts>, boards: Vec<BoardDefinition>, packages: Vec<PhysicalPackage>,
        mechanics: Vec<MechanicalProfile>, controls: Vec<ComponentControls>,
    }
}

choices! { LogicLevel { Low = "low", High = "high" } }
record! { InitialInput { instance: Id, pin: Id, value: LogicLevel; } }
record! { InitialControl { instance: Id, control: Id, value: String; } }
record! {
    /// Memory initialization in ascending address order. Omit both sources for unspecified bytes.
    MemoryInitialization {
        instance: Id, slot: Id, word_bits: u32, depth: u32;
        words: Vec<String>, asset: PinnedResource,
    }
}
record! { NetDomain { net: Id, domain: SignalDomain; } }
record! {
    AnnotationStyle { annotation: Id; text_color_rgb: [u32; 3], background_rgb: [u32; 3],
        font_size_nm: u32, padding_nm: u32 }
}
record! {
    /// Schematic 1.1 preserves the existing authority for nets and adds persisted electrical intent.
    AuthoredSchematic {
        schematic: Schematic;
        memory: Vec<MemoryInitialization>, initial_inputs: Vec<InitialInput>, net_domains: Vec<NetDomain>,
        initial_controls: Vec<InitialControl>, annotation_styles: Vec<AnnotationStyle>,
    }
}

record! { BoardPlacement { instance: Id, board: BoardReference; } }
record! {
    PhysicalPart {
        instance: Id, component: ComponentReference, package: Id, package_revision: Id;
        profile: Id, profile_revision: Id, geometry_revision: Id,
    }
}
choices! { MountMode { Rigid = "rigid", Flexible = "flexible" } }
record! { ContactBinding { terminal: Id, contact: Id; } }
record! {
    /// A placed part's transform is board-local. The board instance is its parent.
    BoardMount {
        instance: Id, board: Id, mode: MountMode, contacts: Vec<ContactBinding>;
        leads: Vec<FlexibleLead>, routing_template: Id,
    }
}
record! { FlexibleLead { terminal: Id, control_points_mm: Vec<[f64; 3]>; } }
record! { ContactEndpoint { board: Id, contact: Id; } }
choices! { RouteMode { Free = "free", Orthogonal = "orthogonal", Auto = "auto" } }
record! { RoutingPoint { position_mm: [f64; 3]; frame: Id } }
record! {
    /// Authored placement and presentation of a jumper. Its electrical net remains in the schematic.
    Jumper {
        id: Id, start: ContactEndpoint, end: ContactEndpoint;
        mode: RouteMode, points: Vec<RoutingPoint>, color_rgb: [u32; 3], diameter_mm: f64,
        layer: u32, height_mm: f64, frame: Id, extensions: Properties,
    }
}
record! {
    /// Assembly 1.1 adds project-specific board placement and contact binding.
    AuthoredAssembly {
        assembly: Assembly;
        boards: Vec<BoardPlacement>, parts: Vec<PhysicalPart>, mounts: Vec<BoardMount>,
        jumpers: Vec<Jumper>,
    }
}

fn finite(position: &[f64; 3]) -> bool {
    position.iter().all(|number| number.is_finite())
}

fn rgb(color: [u32; 3]) -> bool {
    color.into_iter().all(|channel| channel <= 255)
}

pub(super) fn word_bits(word: &str) -> Option<u32> {
    if word.is_empty()
        || word.len() > 16
        || (word.len() > 1 && word.starts_with('0'))
        || !word
            .bytes()
            .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
    {
        return None;
    }
    u64::from_str_radix(word, 16)
        .ok()
        .map(|value| 64 - value.leading_zeros())
}

impl AuthoredLibrary {
    pub fn validate(&self) -> Result<()> {
        self.library.validate()?;
        let components = indexed(
            &self.library.components,
            |part| (&part.id, &part.revision),
            "component revision",
        )?;
        let definitions = self.ports.as_deref().unwrap_or_default();
        indexed(
            definitions,
            |item| (&item.component, &item.revision),
            "component port set",
        )?;
        for item in definitions {
            let component = components
                .get(&(&item.component, &item.revision))
                .ok_or_else(|| invalid("ports require a declared component revision"))?;
            let pins = indexed(&component.pins, |pin| &pin.id, "port pin")?;
            indexed(&item.ports, |port| &port.pin, "signal port")?;
            if item.ports.iter().any(|port| {
                !(1..=65_536).contains(&port.width)
                    || !pins.get(&port.pin).is_some_and(|pin| match pin.function {
                        PinFunction::Input | PinFunction::PowerIn => {
                            port.direction == SignalDirection::Input
                        }
                        PinFunction::Output | PinFunction::PowerOut => {
                            port.direction == SignalDirection::Output
                        }
                        PinFunction::Bidirectional => port.direction == SignalDirection::Inout,
                        PinFunction::OpenDrain => port.direction != SignalDirection::Input,
                        PinFunction::NoConnect => false,
                        PinFunction::Passive | PinFunction::Unspecified => true,
                    })
            }) {
                return Err(invalid("signal port pin, direction or width is invalid"));
            }
        }
        let controls = self.controls.as_deref().unwrap_or_default();
        indexed(
            controls,
            |item| (&item.component, &item.revision),
            "component control set",
        )?;
        for item in controls {
            if !components.contains_key(&(&item.component, &item.revision))
                || item
                    .controls
                    .iter()
                    .any(|control| !(1..=64).contains(&control.width))
            {
                return Err(invalid("invalid component control or width"));
            }
            indexed(&item.controls, |control| &control.id, "component control")?;
        }
        let boards = self.boards.as_deref().unwrap_or_default();
        indexed(
            boards,
            |board| (&board.id, &board.revision),
            "board revision",
        )?;
        for board in boards {
            board.contact_nodes()?;
        }
        let packages = self.packages.as_deref().unwrap_or_default();
        let packages = indexed(
            packages,
            |item| (&item.id, &item.revision),
            "physical package revision",
        )?;
        let variants: HashMap<_, _> =
            self.library
                .components
                .iter()
                .flat_map(|component| {
                    component.variants.iter().filter_map(|variant| {
                        variant.package.as_ref().map(|package| {
                            ((&component.id, &component.revision, &variant.id), package)
                        })
                    })
                })
                .collect();
        for package in self.packages.iter().flatten() {
            if !variants.contains_key(&(
                &package.component,
                &package.component_revision,
                &package.variant,
            )) {
                return Err(invalid(
                    "physical package requires an exact variant with a footprint",
                ));
            }
            if let Some(lead) = &package.lead_section
                && [
                    Some(lead.width_mm),
                    Some(lead.thickness_mm),
                    lead.shoulder_width_mm,
                ]
                .into_iter()
                .flatten()
                .any(|value| !value.is_finite() || value <= 0.0)
            {
                return Err(invalid("invalid physical lead section dimensions"));
            }
        }
        let mechanics = self.mechanics.as_deref().unwrap_or_default();
        indexed(
            mechanics,
            |item| (&item.id, &item.revision),
            "mechanical profile revision",
        )?;
        let mut terminal_index = HashMap::new();
        for profile in mechanics {
            let declared = packages
                .get(&(&profile.package, &profile.package_revision))
                .ok_or_else(|| invalid("mechanical profile requires an exact physical package"))?;
            if declared.component != profile.component
                || declared.component_revision != profile.component_revision
                || declared.variant != profile.variant
            {
                return Err(invalid(
                    "mechanical profile and physical package select different variants",
                ));
            }
            let key = (
                &profile.component,
                &profile.component_revision,
                &profile.variant,
            );
            let terminals = terminal_index.entry(key).or_insert_with(|| {
                variants[&key]
                    .terminals
                    .iter()
                    .map(|terminal| &terminal.id)
                    .collect::<HashSet<_>>()
            });
            indexed(&profile.exits, |exit| &exit.terminal, "lead exit")?;
            if profile.exits.iter().any(|exit| {
                !terminals.contains(&exit.terminal)
                    || !finite(&exit.position_mm)
                    || exit.direction.is_some_and(|direction| {
                        !finite(&direction)
                            || (direction.iter().map(|value| value * value).sum::<f64>() - 1.0)
                                .abs()
                                > 1e-9
                    })
            }) {
                return Err(invalid("invalid lead exit position, direction or terminal"));
            }
            if [
                profile.min_length_mm,
                profile.max_length_mm,
                profile.bend_radius_mm,
                profile.body_clearance_mm,
                profile.contact_stub_mm,
                profile.exit_straight_mm,
                profile.body_lift_mm,
                profile.preferred_bend_radius_mm,
            ]
            .into_iter()
            .flatten()
            .any(|value| !value.is_finite() || value < 0.0)
                || matches!((profile.min_length_mm, profile.max_length_mm), (Some(min), Some(max)) if min > max)
            {
                return Err(invalid("invalid mechanical profile dimensions"));
            }
        }
        Ok(())
    }
}

impl BoardDefinition {
    /// Deterministic intrinsic node lookup from authored contacts. Values with no node are isolated.
    pub fn contact_nodes(&self) -> Result<std::collections::BTreeMap<&Id, Option<&Id>>> {
        let mut contacts = std::collections::BTreeMap::new();
        for contact in &self.contacts {
            if !finite(&contact.position_mm) || contacts.insert(&contact.id, None).is_some() {
                return Err(invalid("invalid or duplicate board contact"));
            }
        }
        indexed(&self.nodes, |node| &node.id, "board node")?;
        for node in &self.nodes {
            if node.contacts.is_empty() {
                return Err(invalid("board node requires a contact"));
            }
            for contact in &node.contacts {
                let assigned = contacts
                    .get_mut(contact)
                    .ok_or_else(|| invalid("unknown board contact"))?;
                if assigned.replace(&node.id).is_some() {
                    return Err(invalid("board contact belongs to multiple nodes"));
                }
            }
        }
        Ok(contacts)
    }
}

impl AuthoredSchematic {
    pub fn validate(&self) -> Result<()> {
        self.schematic.validate()?;
        let instances = indexed(
            &self.schematic.instances,
            |instance| &instance.id,
            "authored instance",
        )?;
        let memory = self.memory.as_deref().unwrap_or_default();
        indexed(
            memory,
            |memory| (&memory.instance, &memory.slot),
            "memory slot",
        )?;
        for memory in memory {
            if !instances.contains_key(&memory.instance)
                || memory.depth == 0
                || !(1..=64).contains(&memory.word_bits)
                || (memory.words.is_some() && memory.asset.is_some())
            {
                return Err(invalid(
                    "invalid memory instance, width, depth or competing sources",
                ));
            }
            if let Some(words) = &memory.words
                && (words.len() != memory.depth as usize
                    || words
                        .iter()
                        .any(|word| word_bits(word).is_none_or(|bits| bits > memory.word_bits)))
            {
                return Err(invalid("memory words do not match declared width or depth"));
            }
        }
        let inputs = self.initial_inputs.as_deref().unwrap_or_default();
        indexed(
            inputs,
            |input| (&input.instance, &input.pin),
            "initial input",
        )?;
        if inputs
            .iter()
            .any(|input| !instances.contains_key(&input.instance))
        {
            return Err(invalid("initial input requires an authored instance"));
        }
        let controls = self.initial_controls.as_deref().unwrap_or_default();
        indexed(
            controls,
            |item| (&item.instance, &item.control),
            "initial control",
        )?;
        if controls
            .iter()
            .any(|item| !instances.contains_key(&item.instance) || word_bits(&item.value).is_none())
        {
            return Err(invalid(
                "initial control requires an authored instance and lowercase hexadecimal word",
            ));
        }
        let domains = self.net_domains.as_deref().unwrap_or_default();
        let nets = indexed(&self.schematic.nets, |net| &net.id, "authored net")?;
        indexed(domains, |domain| &domain.net, "authored net domain")?;
        if domains.iter().any(|domain| !nets.contains_key(&domain.net)) {
            return Err(invalid("signal domain requires an authored net"));
        }
        let annotations = indexed(
            self.schematic.annotations.as_deref().unwrap_or_default(),
            |item| &item.id,
            "annotation",
        )?;
        let styles = self.annotation_styles.as_deref().unwrap_or_default();
        indexed(styles, |item| &item.annotation, "annotation style")?;
        if styles.iter().any(|style| {
            !annotations.contains_key(&style.annotation)
                || style.font_size_nm == Some(0)
                || style.text_color_rgb.is_some_and(|color| !rgb(color))
                || style.background_rgb.is_some_and(|color| !rgb(color))
        }) {
            return Err(invalid("invalid annotation style"));
        }
        Ok(())
    }
}

impl AuthoredAssembly {
    pub fn validate(&self) -> Result<()> {
        self.assembly.validate()?;
        let instances = indexed(&self.assembly.instances, |item| &item.id, "placed instance")?;
        let boards = indexed(
            self.boards.as_deref().unwrap_or_default(),
            |item| &item.instance,
            "placed board",
        )?;
        let parts = indexed(
            self.parts.as_deref().unwrap_or_default(),
            |item| &item.instance,
            "physical part",
        )?;
        for id in boards.keys() {
            if !instances.contains_key(id) || parts.contains_key(id) {
                return Err(invalid("board requires a distinct placed instance"));
            }
        }
        for (&id, part) in &parts {
            let instance = instances
                .get(id)
                .ok_or_else(|| invalid("physical part requires a placed instance"))?;
            if instance
                .component
                .as_ref()
                .is_some_and(|item| item != &part.component)
                || part.profile.is_some() != part.profile_revision.is_some()
                || part.profile.is_some() != part.geometry_revision.is_some()
            {
                return Err(invalid(
                    "physical part has inconsistent component or profile revisions",
                ));
            }
        }
        let mounts = self.mounts.as_deref().unwrap_or_default();
        indexed(mounts, |item| &item.instance, "mounted instance")?;
        let mut occupied = HashSet::new();
        for mount in mounts {
            let part = parts
                .get(&mount.instance)
                .ok_or_else(|| invalid("mount requires a physical part"))?;
            if !boards.contains_key(&mount.board)
                || instances[&mount.instance].parent.as_ref() != Some(&mount.board)
                || mount.contacts.is_empty()
                || (mount.mode == MountMode::Flexible && part.profile.is_none())
            {
                return Err(invalid("invalid board mount or parent placement"));
            }
            let bindings = indexed(
                &mount.contacts,
                |binding| &binding.terminal,
                "mounted terminal",
            )?;
            if mount
                .contacts
                .iter()
                .any(|binding| !occupied.insert((&mount.board, &binding.contact)))
            {
                return Err(invalid("multiple bindings occupy a board contact"));
            }
            let leads = mount.leads.as_deref().unwrap_or_default();
            indexed(leads, |lead| &lead.terminal, "routed lead")?;
            if (mount.mode == MountMode::Rigid
                && (!leads.is_empty() || mount.routing_template.is_some()))
                || (mount.routing_template.is_some() && !leads.is_empty())
                || leads.iter().any(|lead| {
                    !bindings.contains_key(&lead.terminal)
                        || lead
                            .control_points_mm
                            .iter()
                            .any(|position| !finite(position))
                })
            {
                return Err(invalid("incompatible lead routing and contact bindings"));
            }
        }
        let jumpers = self.jumpers.as_deref().unwrap_or_default();
        indexed(jumpers, |jumper| &jumper.id, "jumper")?;
        for jumper in jumpers {
            if jumper.start == jumper.end
                || !boards.contains_key(&jumper.start.board)
                || !boards.contains_key(&jumper.end.board)
                || jumper
                    .frame
                    .as_ref()
                    .is_some_and(|frame| !instances.contains_key(frame))
                || jumper
                    .diameter_mm
                    .is_some_and(|value| !value.is_finite() || value <= 0.0)
                || jumper
                    .height_mm
                    .is_some_and(|value| !value.is_finite() || value < 0.0)
                || jumper
                    .color_rgb
                    .is_some_and(|components| components.into_iter().any(|value| value > 255))
                || jumper.points.iter().flatten().any(|point| {
                    !finite(&point.position_mm)
                        || point
                            .frame
                            .as_ref()
                            .is_some_and(|frame| !instances.contains_key(frame))
                })
            {
                return Err(invalid("invalid jumper endpoint, frame or geometry"));
            }
        }
        Ok(())
    }
}
