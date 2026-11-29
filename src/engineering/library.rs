use super::{
    ElectricalValue, Id, LibraryReference, PinnedResource, Properties,
    shared::{electrical, indexed, invalid},
    wire::{choices, record},
};
use crate::{Result, manifest::check_text};
use std::collections::{HashMap, HashSet};

record! {
    /// Working revision of a library. Its resource ID is in the document envelope.
    Library {
        namespace: Id, version: Id, name: String,
        symbols: Vec<Symbol>, footprints: Vec<Footprint>, components: Vec<Component>;
        description: String, license: String, provenance: String,
        dependencies: Vec<LibraryReference>, extensions: Properties,
    }
}

record! { Symbol { id: Id, units: Vec<SymbolUnit>; artwork: PinnedResource, extensions: Properties } }
record! { SymbolUnit { id: Id, pins: Vec<SymbolPin>; name: String } }
record! { SymbolPin { id: Id, at_nm: [i64; 2]; name: String } }
record! { Footprint { id: Id, pads: Vec<Pad>; artwork: PinnedResource, extensions: Properties } }
record! { Pad { id: Id, at_nm: [i64; 2]; size_nm: [u32; 2] } }

choices! {
    PinFunction {
        Passive = "passive", Input = "input", Output = "output", Bidirectional = "bidirectional",
        PowerIn = "power_in", PowerOut = "power_out", OpenDrain = "open_drain",
        NoConnect = "no_connect", Unspecified = "unspecified"
    }
}

record! { LogicalPin { id: Id, function: PinFunction; name: String } }
record! { Manufacturer { name: String, part_number: String; } }

record! {
    /// Component identity can recur with different immutable revision IDs.
    Component {
        id: Id, revision: Id, name: String, pins: Vec<LogicalPin>, variants: Vec<ComponentVariant>;
        category: Id, parameters: Vec<ElectricalValue>, manufacturer: Manufacturer,
        datasheets: Vec<PinnedResource>, license: String, provenance: String, extensions: Properties,
    }
}

record! {
    ComponentVariant {
        id: Id, units: Vec<UnitBinding>;
        package: PackageBinding, models: Vec<ComponentModel>,
        simulation: Vec<SimulationModel>, extensions: Properties,
    }
}

record! { UnitBinding { symbol: Id, unit: Id, pins: Vec<SymbolPinBinding>; } }
record! { SymbolPinBinding { symbol_pin: Id, logical_pin: Id; } }
record! { Terminal { id: Id; logical_pin: Id } }
record! { PadBinding { pad: Id, terminal: Id; } }
record! { PackageBinding { footprint: Id, terminals: Vec<Terminal>, pads: Vec<PadBinding>; } }
record! {
    ComponentModel {
        id: Id, model: PinnedResource, origin_mm: [f64; 3]; mounts: Vec<ModelMount>,
    }
}
record! { ModelMount { id: Id, position_mm: [f64; 3]; } }
record! { SimulationModel { id: Id, dialect: Id, model: PinnedResource; terminals: Vec<SimulationTerminal> } }
record! { SimulationTerminal { name: Id, logical_pin: Id; } }

impl Library {
    pub fn validate(&self) -> Result<()> {
        check_text(&self.name, "library name", 1024)?;
        let mut units = HashMap::new();
        indexed(&self.symbols, |symbol| &symbol.id, "symbol ID")?;
        for symbol in &self.symbols {
            for unit in &symbol.units {
                let pins = indexed(&unit.pins, |pin| &pin.id, "symbol pin ID")?;
                if units.insert((&symbol.id, &unit.id), pins).is_some() {
                    return Err(invalid("duplicate symbol unit"));
                }
            }
        }
        let mut footprints = HashMap::new();
        for footprint in &self.footprints {
            let pads = indexed(&footprint.pads, |pad| &pad.id, "footprint pad ID")?;
            if footprints.insert(&footprint.id, pads).is_some() {
                return Err(invalid("duplicate footprint ID"));
            }
            if footprint
                .pads
                .iter()
                .any(|pad| pad.size_nm.is_some_and(|size| size.contains(&0)))
            {
                return Err(invalid("footprint pad size must be positive"));
            }
        }
        indexed(
            &self.components,
            |component| (&component.id, &component.revision),
            "component revision",
        )?;
        indexed(
            self.dependencies.as_deref().unwrap_or_default(),
            |dependency| &dependency.library.resource,
            "library dependency",
        )?;
        for component in &self.components {
            check_text(&component.name, "component name", 1024)?;
            if let Some(manufacturer) = &component.manufacturer {
                check_text(&manufacturer.name, "manufacturer", 1024)?;
                check_text(&manufacturer.part_number, "manufacturer part number", 1024)?;
            }
            electrical(component.parameters.as_deref().unwrap_or_default())?;
            let logical = indexed(&component.pins, |pin| &pin.id, "logical pin")?;
            indexed(
                &component.variants,
                |variant| &variant.id,
                "component variant",
            )?;
            if component.variants.is_empty() {
                return Err(invalid("component requires a variant"));
            }
            for variant in &component.variants {
                indexed(
                    &variant.units,
                    |unit| (&unit.symbol, &unit.unit),
                    "variant unit",
                )?;
                for unit in &variant.units {
                    let pins = units.get(&(&unit.symbol, &unit.unit)).ok_or_else(|| {
                        invalid(format!("missing symbol unit {}/{}", unit.symbol, unit.unit))
                    })?;
                    let bindings =
                        indexed(&unit.pins, |pin| &pin.symbol_pin, "symbol pin binding")?;
                    if bindings.len() != pins.len()
                        || unit.pins.iter().any(|pin| {
                            !pins.contains_key(&pin.symbol_pin)
                                || !logical.contains_key(&pin.logical_pin)
                        })
                    {
                        return Err(invalid(
                            "symbol pin mapping is incomplete or has an unknown pin",
                        ));
                    }
                }
                if let Some(package) = &variant.package {
                    let pads = footprints.get(&package.footprint).ok_or_else(|| {
                        invalid(format!("missing footprint {}", package.footprint))
                    })?;
                    let terminals =
                        indexed(&package.terminals, |terminal| &terminal.id, "terminal")?;
                    indexed(&package.pads, |pad| &pad.pad, "pad binding")?;
                    let mapped: HashSet<_> = package.pads.iter().map(|pad| &pad.terminal).collect();
                    if pads.len() != package.pads.len()
                        || mapped.len() != terminals.len()
                        || package.pads.iter().any(|pad| {
                            !pads.contains_key(&pad.pad) || !terminals.contains_key(&pad.terminal)
                        })
                        || package.terminals.iter().any(|terminal| {
                            terminal
                                .logical_pin
                                .as_ref()
                                .is_some_and(|pin| !logical.contains_key(pin))
                        })
                    {
                        return Err(invalid("invalid footprint pad or terminal mapping"));
                    }
                }
                let models = variant.models.as_deref().unwrap_or_default();
                indexed(models, |model| &model.id, "component model")?;
                for model in models {
                    let mounts = model.mounts.as_deref().unwrap_or_default();
                    indexed(mounts, |mount| &mount.id, "model mount")?;
                    if model
                        .origin_mm
                        .into_iter()
                        .chain(mounts.iter().flat_map(|mount| mount.position_mm))
                        .any(|value| !value.is_finite())
                    {
                        return Err(invalid("nonfinite model origin or mounting point"));
                    }
                }
                let models = variant.simulation.as_deref().unwrap_or_default();
                indexed(models, |model| &model.id, "simulation model")?;
                for model in models {
                    let terminals = model.terminals.as_deref().unwrap_or_default();
                    indexed(terminals, |terminal| &terminal.name, "simulation terminal")?;
                    if terminals
                        .iter()
                        .any(|terminal| !logical.contains_key(&terminal.logical_pin))
                    {
                        return Err(invalid(
                            "simulation terminal refers to an unknown logical pin",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}
