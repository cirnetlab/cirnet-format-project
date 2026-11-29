use super::{
    ComponentReference, Id, PinnedResource, Properties,
    shared::{hierarchy, indexed, invalid},
    wire::{choices, record},
};
use crate::{Result, error::check_limit, manifest::check_text};
use std::collections::{BTreeMap, HashMap};

/// Maximum summed instance count of configurations with transform overrides.
pub const MAX_CONFIGURATION_PLACEMENTS: u64 = 2_000_000;

record! {
    /// Right-handed assembly in millimetres. Model and geometry bytes remain external.
    Assembly {
        name: String, instances: Vec<AssemblyInstance>;
        constraints: Vec<AssemblyConstraint>, joints: Vec<AssemblyJoint>,
        configurations: Vec<AssemblyConfiguration>, description: String, extensions: Properties,
    }
}
record! {
    AssemblyInstance {
        id: Id, transform: Transform;
        parent: Id, model: PinnedResource, component: ComponentReference, schematic: InstanceReference,
        anchors: Vec<Anchor>, name: String, extensions: Properties,
    }
}
record! {
    InstanceReference { document: PinnedResource, instance: Id; }
}
record! {
    /// Local translation, unit quaternion in XYZW order and positive axis scale.
    Transform { translation_mm: [f64; 3], rotation_xyzw: [f64; 4], scale: [f64; 3]; }
}
record! { Anchor { id: Id, transform: Transform; } }
record! { Attachment { instance: Id, anchor: Id; } }
choices! { ConstraintKind { Mate = "mate", Align = "align", Distance = "distance" } }
record! {
    AssemblyConstraint { id: Id, kind: ConstraintKind, from: Attachment, to: Attachment; distance_mm: f64 }
}
choices! { JointKind { Fixed = "fixed", Revolute = "revolute", Prismatic = "prismatic" } }
record! {
    AssemblyJoint { id: Id, kind: JointKind, from: Attachment, to: Attachment;
        axis: [f64; 3], travel: [f64; 2] }
}
record! { AssemblyConfiguration { id: Id, overrides: Vec<PlacementOverride>; name: String } }
record! { PlacementOverride { instance: Id; transform: Transform, suppressed: bool } }

/// Row-major affine transform; multiply by a column vector `[x, y, z, 1]`.
pub type Affine = [[f64; 4]; 4];

impl Transform {
    pub fn affine(&self) -> Result<Affine> {
        let [x, y, z, w] = self.rotation_xyzw;
        let norm = x * x + y * y + z * z + w * w;
        if !norm.is_finite()
            || (norm - 1.0).abs() > 1e-9
            || self.translation_mm.iter().any(|value| !value.is_finite())
            || self
                .scale
                .iter()
                .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err(invalid("invalid assembly transform"));
        }
        let [x, y, z, w] = self.rotation_xyzw.map(|value| value / norm.sqrt());
        let rotation = [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - z * w),
                2.0 * (x * z + y * w),
            ],
            [
                2.0 * (x * y + z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - x * w),
            ],
            [
                2.0 * (x * z - y * w),
                2.0 * (y * z + x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ];
        let matrix = std::array::from_fn(|row| {
            if row == 3 {
                return [0.0, 0.0, 0.0, 1.0];
            }
            std::array::from_fn(|col| {
                if col == 3 {
                    self.translation_mm[row]
                } else {
                    rotation[row][col] * self.scale[col]
                }
            })
        });
        checked(matrix)
    }
}

fn checked(matrix: Affine) -> Result<Affine> {
    if matrix.iter().flatten().any(|value| !value.is_finite()) {
        return Err(invalid("nonfinite composed assembly transform"));
    }
    Ok(matrix)
}

fn compose(parent: &Affine, child: &Affine) -> Result<Affine> {
    checked(std::array::from_fn(|r| {
        std::array::from_fn(|c| (0..4).map(|i| parent[r][i] * child[i][c]).sum())
    }))
}

impl Assembly {
    pub fn validate(&self) -> Result<()> {
        check_text(&self.name, "assembly name", 1024)?;
        let order = hierarchy(
            &self.instances,
            |item| &item.id,
            |item| item.parent.as_ref(),
        )?;
        self.project_transforms(&order, &HashMap::new())?;
        let mut anchors = HashMap::new();
        for instance in &self.instances {
            let definitions = instance.anchors.as_deref().unwrap_or_default();
            anchors.insert(
                &instance.id,
                indexed(definitions, |anchor| &anchor.id, "mounting anchor")?,
            );
            for anchor in definitions {
                anchor.transform.affine()?;
            }
        }
        let validate_attachment = |from: &Attachment, to: &Attachment| -> Result<()> {
            let exists = |end: &Attachment| {
                anchors
                    .get(&end.instance)
                    .is_some_and(|points| points.contains_key(&end.anchor))
            };
            if from.instance == to.instance || !exists(from) || !exists(to) {
                return Err(invalid("invalid attachment pair"));
            }
            Ok(())
        };
        let constraints = self.constraints.as_deref().unwrap_or_default();
        indexed(constraints, |item| &item.id, "assembly constraint")?;
        for constraint in constraints {
            validate_attachment(&constraint.from, &constraint.to)?;
            if (constraint.kind == ConstraintKind::Distance) != constraint.distance_mm.is_some()
                || constraint
                    .distance_mm
                    .is_some_and(|distance| !distance.is_finite() || distance < 0.0)
            {
                return Err(invalid("invalid assembly constraint distance"));
            }
        }
        let joints = self.joints.as_deref().unwrap_or_default();
        indexed(joints, |item| &item.id, "assembly joint")?;
        for joint in joints {
            validate_attachment(&joint.from, &joint.to)?;
            let unit_axis = joint.axis.is_some_and(|axis| {
                let norm: f64 = axis.iter().map(|value| value * value).sum();
                norm.is_finite() && (norm - 1.0).abs() <= 1e-9
            });
            let invalid_motion = match joint.kind {
                JointKind::Fixed => joint.axis.is_some() || joint.travel.is_some(),
                _ => {
                    !unit_axis
                        || joint.travel.is_some_and(|[min, max]| {
                            !min.is_finite() || !max.is_finite() || min > max
                        })
                }
            };
            if invalid_motion {
                return Err(invalid("invalid joint motion"));
            }
        }
        let configurations = self.configurations.as_deref().unwrap_or_default();
        indexed(configurations, |item| &item.id, "assembly configuration")?;
        let mut evaluated = 0u64;
        for configuration in configurations {
            let overrides = Self::overrides(configuration, &anchors)?;
            if overrides.values().any(|item| item.transform.is_some()) {
                evaluated = evaluated.saturating_add(self.instances.len() as u64);
                check_limit(
                    "assembly configuration placements",
                    evaluated,
                    MAX_CONFIGURATION_PLACEMENTS,
                )?;
                self.project_transforms(&order, &overrides)?;
            }
        }
        Ok(())
    }

    /// Compute placement for a selected configuration without solving constraints or joints.
    /// A suppressed instance and its descendants are absent from the projection.
    pub fn world_transforms(&self, configuration: Option<&Id>) -> Result<BTreeMap<Id, Affine>> {
        self.validate()?;
        let order = hierarchy(
            &self.instances,
            |item| &item.id,
            |item| item.parent.as_ref(),
        )?;
        let mut overrides = HashMap::new();
        if let Some(id) = configuration {
            let configuration = self
                .configurations
                .as_deref()
                .unwrap_or_default()
                .iter()
                .find(|configuration| &configuration.id == id)
                .ok_or_else(|| invalid(format!("unknown assembly configuration {id}")))?;
            overrides = indexed(
                &configuration.overrides,
                |item| &item.instance,
                "placement override",
            )?;
        }
        Ok(self
            .project_transforms(&order, &overrides)?
            .into_iter()
            .enumerate()
            .filter_map(|(index, affine)| {
                affine.map(|affine| (self.instances[index].id.clone(), affine))
            })
            .collect())
    }

    fn overrides<'a, T>(
        configuration: &'a AssemblyConfiguration,
        instances: &HashMap<&Id, T>,
    ) -> Result<HashMap<&'a Id, &'a PlacementOverride>> {
        let overrides = indexed(
            &configuration.overrides,
            |item| &item.instance,
            "placement override",
        )?;
        for item in &configuration.overrides {
            if !instances.contains_key(&item.instance) {
                return Err(invalid(format!(
                    "unknown configuration instance {}",
                    item.instance
                )));
            }
            if let Some(transform) = &item.transform {
                transform.affine()?;
            }
        }
        Ok(overrides)
    }

    fn project_transforms(
        &self,
        order: &[(usize, Option<usize>)],
        overrides: &HashMap<&Id, &PlacementOverride>,
    ) -> Result<Vec<Option<Affine>>> {
        let mut projected: Vec<Option<Affine>> = vec![None; self.instances.len()];
        for &(index, parent) in order {
            let instance = &self.instances[index];
            let override_ = overrides.get(&instance.id);
            if override_.is_some_and(|item| item.suppressed == Some(true))
                || parent.is_some_and(|parent| projected[parent].is_none())
            {
                continue;
            }
            let local = override_
                .and_then(|item| item.transform.as_ref())
                .unwrap_or(&instance.transform)
                .affine()?;
            projected[index] = Some(match parent {
                Some(parent) => {
                    compose(projected[parent].as_ref().expect("parent visited"), &local)?
                }
                None => local,
            });
        }
        Ok(projected)
    }
}
