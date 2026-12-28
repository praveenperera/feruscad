//! Read-only links between the design, its construction and its evaluated bodies

use std::collections::HashSet;

use crate::{
    ConstructionNode, DefinitionId, Design, Filament, GeometryDescriptor, Input, Move, Name,
    PartFit, PartRole, Printer, Requirement, RigidGroup, Verified,
};

/// A body name is unique only within a part
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BodyKey {
    /// Part in the assembly
    pub part: Name,
    /// Body in that part
    pub body: Name,
}

/// Material assumptions after resolving the part's defaults
#[derive(Clone, Debug)]
pub struct BodyIntent {
    /// Link to the construction and evaluation
    pub key: BodyKey,
    /// Whether it prints
    pub role: PartRole,
    /// Interior and face filaments in model order, empty for unspecified material
    pub filaments: Vec<Filament>,
    /// Interior filament when specified
    pub interior: Option<Filament>,
}

/// What the design must do and the assumptions made for it
#[derive(Clone, Debug)]
pub struct Intent {
    /// Design name
    pub name: Name,
    /// Chosen values, defaults and files
    pub inputs: Vec<Input>,
    /// Relations between parts
    pub fits: Vec<PartFit>,
    /// Other conditions to check
    pub requirements: Vec<Requirement>,
    /// Calibration and limits
    pub printer: Printer,
    /// Material assignments
    pub bodies: Vec<BodyIntent>,
    /// Parts bound together
    pub rigid_groups: Vec<RigidGroup>,
}

/// One shared definition without evaluated meshes or file writer caches
#[derive(Clone, Debug)]
pub struct BodyConstruction {
    /// Identity before placement
    pub definition: DefinitionId,
    /// Last operation, with its origin, reference change and dependencies
    pub node: ConstructionNode,
}

/// One modeled body in its own frame and in the finished assembly
#[derive(Clone, Debug)]
pub struct BodyGeometry {
    /// Link to the assumptions and construction
    pub key: BodyKey,
    /// Shared construction at this occurrence
    pub definition: DefinitionId,
    /// As modeled
    pub nominal: GeometryDescriptor,
    /// Transformation from model to assembly
    pub placement: Move,
    /// In the assembly
    pub placed: GeometryDescriptor,
}

/// An immutable snapshot before print preparation, with no verification authority
#[derive(Clone, Debug)]
pub struct Document {
    intent: Intent,
    construction: Vec<BodyConstruction>,
    geometry: Vec<BodyGeometry>,
}

impl Document {
    /// Inputs, requirements and assumptions
    pub fn intent(&self) -> &Intent {
        &self.intent
    }

    /// Distinct body definitions in first-use order
    pub fn construction(&self) -> &[BodyConstruction] {
        &self.construction
    }

    /// Nominal and placed bodies in intent order
    pub fn geometry(&self) -> &[BodyGeometry] {
        &self.geometry
    }
}

impl Design {
    /// Captures the design as evaluated, before splitting, compensation or packing
    pub fn document(&self) -> Document {
        let mut bodies = Vec::new();
        let mut defined = HashSet::new();
        let mut construction = Vec::new();
        let mut geometry = Vec::new();
        for part in self.parts() {
            let placement = part.place();
            for body in part.bodies() {
                let key = BodyKey {
                    part: part.name().clone(),
                    body: body.name().clone(),
                };
                bodies.push(BodyIntent {
                    key: key.clone(),
                    role: part.role(),
                    filaments: body.filaments().into_iter().cloned().collect(),
                    interior: body.filament().cloned(),
                });
                let solid = body.solid();
                let definition = solid.definition_id();
                if defined.insert(definition) {
                    construction.push(BodyConstruction {
                        definition,
                        node: solid.construction().clone(),
                    });
                }
                let (nominal, placed) = solid.evaluated(placement.0);
                geometry.push(BodyGeometry {
                    key,
                    definition,
                    nominal,
                    placement,
                    placed,
                });
            }
        }
        let intent = Intent {
            name: self.name().clone(),
            inputs: self.inputs().to_vec(),
            printer: self.printer().clone(),
            fits: self.fits().to_vec(),
            requirements: self.requirements().to_vec(),
            rigid_groups: self.rigid_groups().to_vec(),
            bodies,
        };
        Document {
            intent,
            construction,
            geometry,
        }
    }
}

impl Verified {
    /// Captures the original checked design, excluding its print representations
    pub fn document(&self) -> Document {
        self.design().document()
    }
}
