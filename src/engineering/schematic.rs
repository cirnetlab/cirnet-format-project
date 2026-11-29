use super::{
    ComponentReference, ElectricalValue, Id, Properties,
    shared::{electrical, hierarchy, indexed, invalid},
    wire::{choices, record},
};
use crate::{Result, manifest::check_text};
use std::collections::{BTreeMap, HashMap, HashSet};

record! {
    /// Authoritative connectivity is recorded in nets. Presentation refers to it by ID.
    Schematic {
        sheets: Vec<Sheet>, instances: Vec<SchematicInstance>, points: Vec<ConnectionPoint>,
        nets: Vec<Net>, wires: Vec<WireSegment>;
        buses: Vec<Bus>, labels: Vec<NetLabel>, ports: Vec<SheetPort>,
        annotations: Vec<Annotation>, description: String, extensions: Properties,
    }
}

record! { Sheet { id: Id, name: String; parent: Id, extensions: Properties } }
record! {
    SchematicInstance {
        id: Id, reference: String, component: ComponentReference, units: Vec<SymbolPlacement>;
        parameters: Vec<ElectricalValue>, extensions: Properties,
    }
}
record! {
    SymbolPlacement {
        id: Id, sheet: Id, symbol: Id, unit: Id, position_nm: [i64; 2], orientation: Orientation;
        mirrored: bool, extensions: Properties,
    }
}
choices! { Orientation { Deg0 = "0", Deg90 = "90", Deg180 = "180", Deg270 = "270" } }
choices! { PointKind { Pin = "pin", Port = "port", Junction = "junction", Open = "open" } }
record! { PinInstance { instance: Id, placement: Id, symbol_pin: Id, logical_pin: Id; } }
record! {
    ConnectionPoint { id: Id, sheet: Id, position_nm: [i64; 2], kind: PointKind; pin: PinInstance }
}
record! { Net { id: Id, points: Vec<Id>; name: String, extensions: Properties } }
record! { WireSegment { id: Id, sheet: Id, start: Id, end: Id; net: Id, bends_nm: Vec<[i64; 2]> } }
choices! { LabelScope { Local = "local", Global = "global", Hierarchical = "hierarchical" } }
record! { NetLabel { id: Id, point: Id, name: String, scope: LabelScope; } }
record! { SheetPort { id: Id, point: Id, name: String; parent_port: Id } }
record! { Bus { id: Id, members: Vec<BusMember>; name: String, extensions: Properties } }
record! { BusMember { index: u32, net: Id; name: String } }
record! { Annotation { id: Id, sheet: Id, position_nm: [i64; 2], text: String; } }

/// An incomplete edit that preserves valid structure and unambiguous identities.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SchematicDiagnostic {
    UnconnectedPin(Id),
    UnboundChildPort(Id),
    OpenEndpoint(Id),
}

impl Schematic {
    pub fn validate(&self) -> Result<()> {
        self.connectivity().map(|_| ())
    }

    /// Deterministic netlist projection. IDs are ordered lexically and refer to authored pins.
    pub fn netlist(&self) -> Result<BTreeMap<Id, Vec<PinInstance>>> {
        let point_nets = self.connectivity()?;
        let mut netlist: BTreeMap<_, Vec<_>> = self
            .nets
            .iter()
            .map(|net| (net.id.clone(), Vec::new()))
            .collect();
        for point in &self.points {
            if let (Some(pin), Some(net)) = (&point.pin, point_nets.get(&point.id)) {
                netlist
                    .get_mut(*net)
                    .expect("checked net")
                    .push(pin.clone());
            }
        }
        for pins in netlist.values_mut() {
            pins.sort_unstable_by(|a, b| {
                (&a.instance, &a.placement, &a.symbol_pin).cmp(&(
                    &b.instance,
                    &b.placement,
                    &b.symbol_pin,
                ))
            });
        }
        Ok(netlist)
    }

    pub fn diagnostics(&self) -> Result<Vec<SchematicDiagnostic>> {
        let nets = self.connectivity()?;
        let mut diagnostics = Vec::new();
        for point in &self.points {
            match point.kind {
                PointKind::Open => {
                    diagnostics.push(SchematicDiagnostic::OpenEndpoint(point.id.clone()))
                }
                PointKind::Pin if !nets.contains_key(&point.id) => {
                    diagnostics.push(SchematicDiagnostic::UnconnectedPin(point.id.clone()));
                }
                _ => (),
            }
        }
        let child_sheets: HashSet<_> = self
            .sheets
            .iter()
            .filter(|sheet| sheet.parent.is_some())
            .map(|sheet| &sheet.id)
            .collect();
        let points = indexed(&self.points, |point| &point.id, "connection point")?;
        for port in self.ports.as_deref().unwrap_or_default() {
            if port.parent_port.is_none() && child_sheets.contains(&points[&port.point].sheet) {
                diagnostics.push(SchematicDiagnostic::UnboundChildPort(port.id.clone()));
            }
        }
        Ok(diagnostics)
    }

    fn connectivity(&self) -> Result<HashMap<&Id, &Id>> {
        hierarchy(
            &self.sheets,
            |sheet| &sheet.id,
            |sheet| sheet.parent.as_ref(),
        )?;
        if self
            .sheets
            .iter()
            .filter(|sheet| sheet.parent.is_none())
            .count()
            != 1
        {
            return Err(invalid("schematic requires one root sheet"));
        }
        let sheets = indexed(&self.sheets, |sheet| &sheet.id, "sheet")?;
        for sheet in &self.sheets {
            check_text(&sheet.name, "sheet name", 1024)?;
        }
        let points = indexed(&self.points, |point| &point.id, "connection point")?;
        let mut placements = HashMap::new();
        indexed(
            &self.instances,
            |instance| &instance.id,
            "component instance",
        )?;
        indexed(
            &self.instances,
            |instance| instance.reference.as_str(),
            "reference designator",
        )?;
        for instance in &self.instances {
            check_text(&instance.reference, "reference designator", 128)?;
            electrical(instance.parameters.as_deref().unwrap_or_default())?;
            indexed(
                &instance.units,
                |unit| (&unit.symbol, &unit.unit),
                "placed symbol unit",
            )?;
            for unit in &instance.units {
                if !sheets.contains_key(&unit.sheet) {
                    return Err(invalid(format!("missing sheet {}", unit.sheet)));
                }
                if placements.insert((&instance.id, &unit.id), unit).is_some() {
                    return Err(invalid("duplicate symbol placement"));
                }
            }
        }
        let mut used_pins = HashSet::new();
        for point in &self.points {
            if !sheets.contains_key(&point.sheet)
                || (point.kind == PointKind::Pin) != point.pin.is_some()
            {
                return Err(invalid(format!("invalid connection point {}", point.id)));
            }
            if let Some(pin) = &point.pin {
                let unit = placements
                    .get(&(&pin.instance, &pin.placement))
                    .ok_or_else(|| invalid(format!("missing pin placement {}", pin.placement)))?;
                if unit.sheet != point.sheet
                    || !used_pins.insert((&pin.instance, &pin.placement, &pin.symbol_pin))
                {
                    return Err(invalid(format!(
                        "invalid or repeated symbol pin {}",
                        pin.symbol_pin
                    )));
                }
            }
        }

        let nets = indexed(&self.nets, |net| &net.id, "net ID")?;
        let mut point_nets = HashMap::new();
        let mut pin_nets = HashMap::new();
        for net in &self.nets {
            for id in &net.points {
                let point = points
                    .get(id)
                    .ok_or_else(|| invalid(format!("missing net point {id}")))?;
                if point_nets.insert(id, &net.id).is_some() {
                    return Err(invalid(format!("duplicate net membership {id}")));
                }
                if let Some(pin) = &point.pin
                    && pin_nets
                        .insert((&pin.instance, &pin.logical_pin), &net.id)
                        .is_some_and(|previous| previous != &net.id)
                {
                    return Err(invalid(format!(
                        "logical pin {}/{} belongs to multiple nets",
                        pin.instance, pin.logical_pin
                    )));
                }
            }
        }
        indexed(&self.wires, |wire| &wire.id, "wire")?;
        for wire in &self.wires {
            let on_sheet = |id: &Id| {
                points
                    .get(id)
                    .is_some_and(|point| point.sheet == wire.sheet)
            };
            let on_net = |id: &Id| point_nets.get(id).copied() == wire.net.as_ref();
            if wire.start == wire.end
                || !on_sheet(&wire.start)
                || !on_sheet(&wire.end)
                || !on_net(&wire.start)
                || !on_net(&wire.end)
            {
                return Err(invalid(format!(
                    "wire {} disagrees with points or net",
                    wire.id
                )));
            }
        }
        let ports = self.ports.as_deref().unwrap_or_default();
        let by_id = indexed(ports, |port| &port.id, "sheet port ID")?;
        let by_point = indexed(ports, |port| &port.point, "sheet port point")?;
        for point in &self.points {
            if (point.kind == PointKind::Port) != by_point.contains_key(&point.id) {
                return Err(invalid(format!(
                    "point {} disagrees with sheet ports",
                    point.id
                )));
            }
        }
        let mut port_names = HashSet::new();
        for port in ports {
            check_text(&port.name, "port name", 128)?;
            let point = points
                .get(&port.point)
                .ok_or_else(|| invalid("missing port point"))?;
            if !port_names.insert((&point.sheet, port.name.as_str())) {
                return Err(invalid("duplicate port name on sheet"));
            }
            if let Some(id) = &port.parent_port {
                let parent = by_id
                    .get(id)
                    .ok_or_else(|| invalid(format!("missing parent port {id}")))?;
                let parent_point = points
                    .get(&parent.point)
                    .ok_or_else(|| invalid("missing parent port point"))?;
                if sheets[&point.sheet].parent.as_ref() != Some(&parent_point.sheet)
                    || point_nets.get(&point.id) != point_nets.get(&parent_point.id)
                {
                    return Err(invalid(format!(
                        "port {} disagrees with its parent sheet or net",
                        port.id
                    )));
                }
            }
        }
        let labels = self.labels.as_deref().unwrap_or_default();
        indexed(labels, |label| &label.id, "net label")?;
        let mut named_nets = HashMap::new();
        for label in labels {
            check_text(&label.name, "label name", 128)?;
            let point = points
                .get(&label.point)
                .ok_or_else(|| invalid("missing label point"))?;
            if label.scope == LabelScope::Hierarchical {
                let port = by_point
                    .get(&point.id)
                    .ok_or_else(|| invalid("hierarchical label requires a port"))?;
                if port.name != label.name {
                    return Err(invalid("hierarchical label differs from port name"));
                }
            }
            let Some(net) = point_nets.get(&point.id) else {
                continue;
            };
            let sheet = (label.scope != LabelScope::Global).then_some(&point.sheet);
            if named_nets
                .insert((label.scope, sheet, label.name.as_str()), *net)
                .is_some_and(|existing| existing != *net)
            {
                return Err(invalid(format!(
                    "label {} assigns one name to different nets",
                    label.name
                )));
            }
        }
        let buses = self.buses.as_deref().unwrap_or_default();
        indexed(buses, |bus| &bus.id, "bus")?;
        for bus in buses {
            indexed(&bus.members, |member| member.index, "bus index")?;
            indexed(&bus.members, |member| &member.net, "bus member net")?;
            if bus
                .members
                .iter()
                .any(|member| !nets.contains_key(&member.net))
            {
                return Err(invalid(format!("bus {} names an unknown net", bus.id)));
            }
        }
        let annotations = self.annotations.as_deref().unwrap_or_default();
        indexed(annotations, |annotation| &annotation.id, "annotation")?;
        for annotation in annotations {
            check_text(&annotation.text, "annotation text", 4096)?;
            if !sheets.contains_key(&annotation.sheet) {
                return Err(invalid(format!(
                    "annotation {} names an unknown sheet",
                    annotation.id
                )));
            }
        }
        Ok(point_nets)
    }
}
