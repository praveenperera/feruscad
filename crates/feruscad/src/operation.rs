//! The only boundary between a kernel result and a modeled solid

use std::fmt;
use std::sync::{Arc, OnceLock};

use feruscad_files::{FixedReason, History, Primitive, PrimitiveKind, Prism, Turned};
use feruscad_kernel::{self as kernel, Id};

use crate::construction::{BlockRecord, ConstructionNode, DrillRecord, OpaqueEdit};
use crate::digest::{Digest, Digested, Digester};
use crate::parametric::{NameScope, RecipeNode, RecordedSolid};
use crate::{DefinitionId, GeometryDescriptor, Origin};

// keep stable digest tags independent of Rust spelling. Only transformers take stock
macro_rules! operations {
    (sources { $($source:ident => $s:literal,)* }
     transforms { $($transform:ident => $t:literal,)* }
     special { $($special:ident => $p:literal,)* }) => {
        /// The SDK operation that produced a body
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum OperationKind {
            $(#[doc = $s] $source,)*
            $(#[doc = $t] $transform,)*
            $(#[doc = $p] $special,)*
        }

        impl OperationKind {
            /// Every registered operation
            pub const ALL: &'static [Self] = &[$(Self::$source,)* $(Self::$transform,)* $(Self::$special,)*];

            /// Stable name in definition digests
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$source => $s,)*
                    $(Self::$transform => $t,)*
                    $(Self::$special => $p,)*
                }
            }
        }

        #[derive(Clone, Copy)]
        pub(crate) enum Source { $($source,)* }
        #[cfg(test)]
        mod coverage {
            use super::{Source, Transform, OperationKind, ConstructionClass};
            use crate::{Point3, Solid, mm};

            #[test]
            fn every_registered_output_crosses_the_boundary() {
                let base = Solid::block(mm(20.), mm(20.), mm(10.), Point3::ORIGIN).unwrap();
                for (op, expected) in [ $((Source::$source, OperationKind::$source),)* ] {
                    let made = op.make(base.0.clone());
                    assert_eq!(made.construction().operation(), Some(expected));
                    assert_eq!(made.construction().class(), ConstructionClass::SourceRequired);
                    assert_eq!(made.construction().parents().count(), 0);
                }
                for (op, expected) in [ $((Transform::$transform, OperationKind::$transform),)* ] {
                    let made = op.apply(&base, base.0.clone());
                    let node = made.construction();
                    assert_eq!(node.operation(), Some(expected));
                    assert_eq!(node.class(), ConstructionClass::Opaque);
                    assert_eq!(node.parent().unwrap().operation(), Some(OperationKind::Block));
                }
            }
        }
        impl Source {
            pub(crate) fn kind(self) -> OperationKind {
                match self { $(Self::$source => OperationKind::$source,)* }
            }
        }
        #[derive(Clone, Copy)]
        pub(crate) enum Transform { $($transform,)* }
        impl Transform {
            pub(crate) fn kind(self) -> OperationKind {
                match self { $(Self::$transform => OperationKind::$transform,)* }
            }
        }
    }
}

operations! {
    sources {
        Kernel => "a step of the kernel",
        Cylinder => "cylinder",
        Cone => "cone",
        Sphere => "sphere",
        Torus => "torus",
        Extrude => "extrude",
        Revolve => "revolve",
        ShapedExtrude => "shaped extrude",
        BeveledExtrude => "beveled extrude",
        Loft => "loft",
        Sweep => "sweep",
        Pipe => "pipe",
        RoundedPipe => "rounded pipe",
        ThreadedRod => "threaded rod",
        ThreadCutter => "thread cutter",
        ThreadRidge => "thread ridge",
        Spring => "spring",
        FreeSurface => "free surface",
        Roof => "roof",
        Relief => "relief",
        Bar => "bar",
        Frame => "wire frame",
        Implicit => "implicit solid",
        VoxelRepair => "voxel repair",
        PointHull => "hull of points",
        Polyhedron => "polyhedron",
        Gear => "gear",
        GearDrive => "gears",
        StepDrive => "step drive",
        PlanetaryGears => "planetary gears",
        Joint => "joint",
        Snap => "snap joint",
        PocketTool => "joint pocket",
        Latch => "latch",
    }
    transforms {
        Move => "move",
        Resize => "resize",
        Simplify => "simplify",
        FewerTriangles => "fewer triangles",
        Stretch => "stretch",
        Join => "join",
        Cut => "cut",
        Common => "common part",
        Row => "row",
        Grid => "grid",
        Circle => "circle of copies",
        Mirror => "mirror",
        Pocket => "pocket",
        Boss => "boss",
        Punch => "punch",
        ExtrudeTo => "extrude up to a solid",
        Fillet => "fillet",
        FilletEach => "fillets of several sizes",
        VaryingFillet => "varying fillet",
        Chamfer => "chamfer",
        UnevenChamfer => "uneven chamfer",
        RemoveFaces => "removal of faces",
        Shell => "shell",
        ShellAround => "shell around",
        Hollow => "hollow",
        Offset => "offset",
        Thicken => "thicken",
        MoveFaces => "move faces",
        Draft => "draft",
        AnyShell => "any shell",
        AnyHollow => "any hollow",
        AnyOffset => "any offset",
        AnyShellAround => "any shell around",
        Split => "split",
        Lap => "lap joint",
        Pin => "loose pin",
        Hull => "hull",
        Minkowski => "Minkowski sum",
        TrimFrame => "trim frame",
        Raised => "raised drawing",
        Engraved => "engraved drawing",
        Pierced => "pierced drawing",
        RaisedAlong => "raised along",
        EngravedAlong => "engraved along",
        Texture => "texture",
        Inlay => "inlay",
        Grip => "grip",
        VoxelOffset => "voxel offset",
        VoxelShell => "voxel shell",
        VoxelJoin => "voxel join",
        VoxelCut => "voxel cut",
        VoxelCommon => "voxel common part",
        Infill => "infill",
        Lattice => "lattice",
        Blend => "blend",
        BentJoint => "bent joint",
        JointJoin => "join joint",
        JointCut => "cut joint",
        WithLatch => "with latch",
        Part => "part",
        ReliefCut => "relief cut",
    }
    special {
        Block => "box",
        Drill => "drill",
        Import => "import",
        PushFaces => "push faces",
        MoveFeature => "move feature",
        ResizeFeature => "resize feature",
        ChangeEdge => "change edge",
    }
}

/// What is needed to regenerate a construction step
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstructionClass {
    /// The SDK can repeat this instruction
    Replayable,
    /// The stock came from an external file
    Imported,
    /// The source must supply the parameters again
    SourceRequired,
    /// The operation depends on a previous evaluation
    Opaque,
}

/// A dependency without its evaluated mesh or export history
#[derive(Clone)]
pub struct OperationParent {
    /// Earlier instructions, or a checkpoint at the depth limit
    pub construction: ConstructionNode,
    /// Digest of the exact input mesh on which selections were made
    pub geometry: Digest,
    /// Identity of the complete parent, including any shared predecessors
    pub definition: DefinitionId,
}

// the same parent can occur on both sides of each step in a long chain
impl fmt::Debug for OperationParent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationParent")
            .field("definition", &self.definition)
            .field("geometry", &self.geometry)
            .field("depth", &self.construction.depth())
            .finish()
    }
}

impl OperationParent {
    fn new(solid: &Solid) -> Self {
        let definition = solid.definition_id();
        let construction = solid.construction().bounded(|| definition);
        Self {
            construction,
            geometry: solid.mesh_digest(),
            definition,
        }
    }
}

/// An operation that cannot yet be regenerated from SDK records
#[derive(Clone, Debug)]
pub struct OpaqueOperation {
    /// The instruction that produced this output
    pub operation: OperationKind,
    /// Why a new evaluation needs the original source
    pub reason: &'static str,
    pub(crate) parents: Vec<OperationParent>,
    pub(crate) depth: usize,
    pub(crate) arguments: Digest,
}

impl OpaqueOperation {
    /// Digest of the instruction settings and selections, excluding the parent identities
    pub fn parameters(&self) -> Digest {
        self.arguments
    }

    /// All input bodies in argument order
    pub fn parents(&self) -> &[OperationParent] {
        &self.parents
    }
}

impl ConstructionNode {
    /// The instruction, if this link has not been compacted
    pub fn operation(&self) -> Option<OperationKind> {
        Some(match self {
            Self::Base | Self::Checkpoint(_) => return None,
            Self::Block(_) => OperationKind::Block,
            Self::Replayable(_) => OperationKind::Drill,
            Self::Opaque(edit) => edit.edit.kind(),
            Self::Operation(op) => op.operation,
            Self::Imported => OperationKind::Import,
            Self::SourceRequired(kind, _) => *kind,
        })
    }

    /// How this step was obtained
    pub fn origin(&self) -> Origin {
        match self {
            Self::Imported => Origin::Imported,
            Self::Replayable(drill) => drill.origin,
            Self::Base | Self::Checkpoint(_) | Self::SourceRequired(OperationKind::Kernel, _) => {
                Origin::Generated
            }
            _ => Origin::Authored,
        }
    }

    /// What can be replayed at this step
    pub fn class(&self) -> ConstructionClass {
        match self {
            Self::Block(_) | Self::Replayable(_) => ConstructionClass::Replayable,
            Self::Imported => ConstructionClass::Imported,
            Self::SourceRequired(..) => ConstructionClass::SourceRequired,
            Self::Opaque(_) | Self::Operation(_) | Self::Checkpoint(_) | Self::Base => {
                ConstructionClass::Opaque
            }
        }
    }

    /// All immediate predecessors, in argument order
    pub fn parents(&self) -> impl Iterator<Item = &Self> {
        let rest = match self {
            Self::Operation(op) => &op.parents[1..],
            _ => &[],
        };
        self.parent()
            .into_iter()
            .chain(rest.iter().map(|p| &p.construction))
    }

    pub(crate) fn depth(&self) -> usize {
        std::iter::successors(Some(self), |n| n.parent())
            .find_map(|n| match n {
                Self::Opaque(edit) => Some(edit.depth),
                Self::Operation(op) => Some(op.depth),
                _ => None,
            })
            .unwrap_or(0)
    }

    pub(crate) fn bounded(&self, id: impl FnOnce() -> DefinitionId) -> Self {
        if self.depth() >= 200 {
            Self::Checkpoint(id())
        } else {
            self.clone()
        }
    }
}

// only operations without replay records need extra operands at evaluation
pub(crate) enum SourceShape {
    Primitive(Primitive),
    Prism(Prism),
    Turned(Turned),
    Fixed(&'static str),
}

enum OperationResult {
    Block(BlockRecord),
    Drill(Arc<DrillRecord>, Arc<Solid>),
    Imported,
    Direct(OpaqueEdit),
    Source(Source, Option<Digest>, SourceShape),
    Operation(Arc<OpaqueOperation>, OperationShape),
}

pub(crate) enum OperationShape {
    Fixed(&'static str),
    Cut {
        base: History,
        tools: Vec<History>,
        room: kernel::Bounds,
    },
    Join(Vec<History>),
    Common(Vec<History>),
    Move(History, feruscad_files::Similarity),
    Copies(Vec<History>),
    Finish {
        base: History,
        before: Arc<kernel::Solid>,
        edges: kernel::ChosenEdges,
        finish: feruscad_files::Finish,
    },
}

impl OperationResult {
    fn finish(self, output: Arc<kernel::Solid>) -> Solid {
        use ConstructionNode as Node;
        let (node, stock, operands) = match self {
            Self::Block(block) => (Node::Block(Arc::new(block)), None, None),
            Self::Drill(drill, stock) => (Node::Replayable(drill), Some(stock), None),
            Self::Imported => (Node::Imported, None, None),
            Self::Direct(edit) => (Node::Opaque(Arc::new(edit)), None, None),
            Self::Source(source, args, shape) => (
                Node::SourceRequired(source.kind(), args),
                None,
                Some(Operands::Source(shape)),
            ),
            Self::Operation(op, shape) => {
                (Node::Operation(op), None, Some(Operands::Transform(shape)))
            }
        };
        let history = node.lower(&output, stock.as_deref(), operands);
        let recipe = match &node {
            Node::Block(block) => (**block).into(),
            // nothing tells how the kernel made it, so the model has it like one from a file
            Node::Imported | Node::SourceRequired(OperationKind::Kernel, _) => {
                RecordedSolid::Imported(output.clone())
            }
            _ => RecordedSolid::Unsupported {
                kind: node.operation().expect("an evaluated operation"),
                triangles: output.triangle_count(),
            },
        };
        Solid(
            output,
            BodyRecord {
                history,
                recipe: RecipeNode::new(recipe),
                node,
                stock,
                ids: Arc::default(),
            },
        )
    }
}

enum Operands {
    Source(SourceShape),
    Transform(OperationShape),
}

impl ConstructionNode {
    // the export tree is a projection of this instruction. It is never
    // consulted to recover parentage, feature identity or edit parameters
    fn lower(
        &self,
        output: &Arc<kernel::Solid>,
        stock: Option<&Solid>,
        operands: Option<Operands>,
    ) -> History {
        let fixed = |step| History::fixed(output.clone(), FixedReason::Step(step));
        match self {
            Self::Block(block) => {
                let size = kernel::V3::from(block.size);
                let corner = kernel::V3::from(block.center) - size * 0.5;
                kernel::Placement::shift(corner).map_or_else(
                    |_| fixed("box"),
                    |place| {
                        History::primitive(Primitive {
                            kind: PrimitiveKind::Block { size },
                            place,
                        })
                    },
                )
            }
            Self::Replayable(_) => {
                let mut history = stock.expect("drill stock").history().clone();
                let drills: Vec<_> = self.drills().collect();
                for drill in drills.into_iter().rev() {
                    let Some(next) = drill.lower(&history, output) else {
                        return fixed("drill");
                    };
                    if !next.is_described() {
                        return next;
                    }
                    history = next;
                }
                history
            }
            Self::Imported => History::fixed(output.clone(), FixedReason::Imported),
            Self::Opaque(edit) => fixed(edit.edit.operation()),
            Self::SourceRequired(kind, _) => match operands {
                Some(Operands::Source(shape)) => match shape {
                    SourceShape::Fixed(step) => fixed(step),
                    SourceShape::Primitive(p) => History::primitive(p),
                    SourceShape::Prism(p) => History::prism(p),
                    SourceShape::Turned(t) => History::turned(t),
                },
                _ => fixed(kind.name()),
            },
            Self::Operation(op) => {
                let Some(Operands::Transform(shape)) = operands else {
                    return fixed(op.operation.name());
                };
                match shape {
                    OperationShape::Fixed(step) => fixed(step),
                    OperationShape::Cut { base, tools, room } => {
                        History::cut(&base, tools, room, output)
                    }
                    OperationShape::Join(all) => History::join(all, output),
                    OperationShape::Common(all) => History::common(all, output),
                    OperationShape::Move(base, by) => base.moved(by, output),
                    OperationShape::Copies(all) if all.iter().all(History::is_described) => {
                        History::join(all, output)
                    }
                    OperationShape::Copies(_) => fixed(op.operation.name()),
                    OperationShape::Finish {
                        base,
                        before,
                        edges,
                        finish,
                    } => base
                        .finished(&before, &edges, finish, output)
                        .unwrap_or_else(|_| fixed(op.operation.name())),
                }
            }
            Self::Base | Self::Checkpoint(_) => {
                History::fixed(output.clone(), FixedReason::TooLong)
            }
        }
    }
}

// painting can split faces and add names. Only the painted shape owns the current face table
#[derive(Clone, Debug)]
pub(crate) struct BodyRecord {
    recipe: RecipeNode,
    history: History,
    node: ConstructionNode,
    stock: Option<Arc<Solid>>,
    ids: Arc<BodyIds>,
}

#[derive(Debug, Default)]
pub(crate) struct BodyIds {
    mesh: OnceLock<Digest>,
    pub(crate) definition: OnceLock<DefinitionId>,
    pub(crate) nominal: OnceLock<GeometryDescriptor>,
}

impl BodyRecord {
    pub(crate) fn changed(&self) -> Self {
        Self {
            ids: Arc::default(),
            ..self.clone()
        }
    }

    pub(crate) fn unpainted(&self, shape: &kernel::Painted) -> Solid {
        Solid(Arc::new(shape.solid().clone()), self.clone())
    }

    pub(crate) fn renamed(&self, name: &str, scope: NameScope) -> Self {
        Self {
            recipe: RecipeNode::new(RecordedSolid::Named {
                base: self.recipe.root().clone(),
                name: name.into(),
                scope,
            }),
            ..self.changed()
        }
    }
}

/// A closed, sound solid with its construction and CAD export history
#[derive(Clone, Debug)]
pub struct Solid(pub(crate) Arc<kernel::Solid>, BodyRecord);

impl From<kernel::Solid> for Solid {
    fn from(solid: kernel::Solid) -> Self {
        Source::Kernel.make(solid)
    }
}

impl Solid {
    /// The SDK instructions behind this evaluation, newest first
    pub fn construction(&self) -> &ConstructionNode {
        &self.1.node
    }

    /// The CAD steps available to file writers
    pub fn history(&self) -> &History {
        &self.1.history
    }

    pub(crate) fn record(&self) -> &BodyRecord {
        &self.1
    }

    pub(crate) fn ids(&self) -> &BodyIds {
        &self.1.ids
    }

    pub(crate) fn mesh_digest(&self) -> Digest {
        *self.ids().mesh.get_or_init(|| {
            let mut d = Digester::default();
            self.digest_into(&mut d);
            d.end()
        })
    }

    pub(crate) fn stock(&self) -> &Solid {
        self.1
            .stock
            .as_deref()
            .expect("a live drill run owns its stock")
    }

    /// Start with a fixed solid from an external source.
    pub fn imported(solid: kernel::Solid) -> Self {
        OperationResult::Imported.finish(Arc::new(solid))
    }

    pub(crate) fn block_result(output: Arc<kernel::Solid>, block: BlockRecord) -> Self {
        OperationResult::Block(block).finish(output)
    }

    pub(crate) fn drilled(&self, output: Arc<kernel::Solid>, drill: Arc<DrillRecord>) -> Self {
        let stock = self
            .1
            .stock
            .clone()
            .unwrap_or_else(|| Arc::new(self.clone()));
        OperationResult::Drill(drill, stock).finish(output)
    }

    pub(crate) fn direct(output: Arc<kernel::Solid>, edit: OpaqueEdit) -> Self {
        OperationResult::Direct(edit).finish(output)
    }

    pub(crate) fn recipe(&self) -> &Arc<RecordedSolid> {
        self.1.recipe.root()
    }

    pub(crate) fn with_recipe(mut self, recipe: impl Into<Arc<RecordedSolid>>) -> Self {
        self.1.recipe = RecipeNode::new(recipe);
        self
    }

    pub(crate) fn renamed(&self, solid: kernel::Solid, name: &str, scope: NameScope) -> Self {
        Self(Arc::new(solid), self.1.renamed(name, scope))
    }
}

impl Source {
    pub(crate) fn make(self, output: impl Into<Arc<kernel::Solid>>) -> Solid {
        self.named(output, self.kind().name())
    }

    pub(crate) fn named(self, output: impl Into<Arc<kernel::Solid>>, step: &'static str) -> Solid {
        self.evaluated(output, step, None)
    }

    pub(crate) fn evaluated(
        self,
        output: impl Into<Arc<kernel::Solid>>,
        step: &'static str,
        parameters: Option<Digest>,
    ) -> Solid {
        OperationResult::Source(self, parameters, SourceShape::Fixed(step)).finish(output.into())
    }

    pub(crate) fn described(
        self,
        output: impl Into<Arc<kernel::Solid>>,
        shape: SourceShape,
    ) -> Solid {
        OperationResult::Source(self, None, shape).finish(output.into())
    }
}

impl Source {
    /// The same operation on a solid instead of its usual input
    pub(crate) fn after(self, parent: &Solid) -> Dependencies {
        Dependencies {
            operation: self.kind(),
            parents: vec![OperationParent::new(parent)],
            arguments: Digester::default(),
        }
    }
}

impl Transform {
    pub(crate) fn apply(self, parent: &Solid, output: impl Into<Arc<kernel::Solid>>) -> Solid {
        self.on(parent, []).finish(output)
    }

    pub(crate) fn on<'a>(
        self,
        first: &Solid,
        rest: impl IntoIterator<Item = &'a Solid>,
    ) -> Dependencies {
        let mut parents = vec![OperationParent::new(first)];
        parents.extend(rest.into_iter().map(OperationParent::new));
        Dependencies {
            operation: self.kind(),
            parents,
            arguments: Digester::default(),
        }
    }
}

pub(crate) struct Dependencies {
    operation: OperationKind,
    parents: Vec<OperationParent>,
    arguments: Digester,
}

impl Dependencies {
    pub(crate) fn faces(mut self, solid: &Solid, faces: &crate::Faces) -> Self {
        let selected = faces
            .0
            .triangles_on(solid.kernel())
            .expect("successful face operation");
        self.arguments.count(selected.len());
        for t in selected {
            self.arguments.count(t.row());
        }
        self
    }

    pub(crate) fn edges(mut self, solid: &Solid, edges: &kernel::ChosenEdges) -> Self {
        let selected = edges
            .sides_on(solid.kernel())
            .expect("successful edge operation");
        self.arguments.count(selected.len());
        for side in selected {
            self.arguments.count(side.row());
        }
        self
    }

    pub(crate) fn with(mut self, value: &(impl Digested + ?Sized)) -> Self {
        value.digest_into(&mut self.arguments);
        self
    }

    pub(crate) fn finish(self, output: impl Into<Arc<kernel::Solid>>) -> Solid {
        let step = self.operation.name();
        self.named(output, step)
    }

    pub(crate) fn named(self, output: impl Into<Arc<kernel::Solid>>, step: &'static str) -> Solid {
        self.describe(output, OperationShape::Fixed(step))
    }

    pub(crate) fn describe(
        self,
        output: impl Into<Arc<kernel::Solid>>,
        shape: OperationShape,
    ) -> Solid {
        OperationResult::Operation(self.shared().0, shape).finish(output.into())
    }

    pub(crate) fn shared(self) -> SharedOperation {
        let depth = self
            .parents
            .iter()
            .map(|p| p.construction.depth())
            .max()
            .unwrap_or(0)
            + 1;
        let op = OpaqueOperation {
            operation: self.operation,
            reason: "the SDK has no replay instruction for this operation",
            parents: self.parents,
            arguments: self.arguments.end(),
            depth,
        };
        SharedOperation(Arc::new(op))
    }
}

pub(crate) struct SharedOperation(Arc<OpaqueOperation>);

impl SharedOperation {
    pub(crate) fn piece(&self, output: impl Into<Arc<kernel::Solid>>) -> Solid {
        OperationResult::Operation(
            self.0.clone(),
            OperationShape::Fixed(self.0.operation.name()),
        )
        .finish(output.into())
    }
}
