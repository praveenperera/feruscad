//! Construction replay in the SDK and capture in the shared IR are separate claims
#[path = "sdk_parametric_core/fixtures.rs"]
mod fixtures;

use std::collections::HashSet;

use feruscad::{
    BodyConstruction, ConstructionClass, ConstructionNode, Design, Direction, Drill, FileUnit,
    MeshFile, OperationKind, Origin, Part, Point3, Printer, Solid, mm, write_stl_text,
};
use feruscad_files::{FixedReason, Step};

#[derive(Debug, PartialEq, Eq)]
enum SdkStatus {
    ReplayableInSharedIr,
    TrackedSdkGap { rank: u8, reason: &'static str },
    GenuineFixedInput,
}

fn status(kind: OperationKind) -> SdkStatus {
    use OperationKind::*;
    let (rank, reason) = match kind {
        Import => return SdkStatus::GenuineFixedInput,
        Block | Cylinder | Extrude | Join | Cut | Common | Drill | Pocket | Boss | Punch
        | Fillet | Chamfer | Move | Row | Grid | Circle | ThreadedRod | ThreadCutter | Gear
        | Spring | Cone | Sphere | Torus | Revolve | Loft | Pipe | Hull | Mirror | Resize
        | Shell | Hollow | Offset | Sweep | BeveledExtrude | ThreadRidge | Blend | ShellAround
        | Thicken | Draft | Stretch | MoveFaces | PushFaces | RoundedPipe | ExtrudeTo
        | Minkowski | Bar | Frame | Roof | GearDrive | StepDrive | PlanetaryGears | Split
        | FilletEach | VaryingFillet | UnevenChamfer | RemoveFaces | Raised | Engraved
        | Pierced => {
            return SdkStatus::ReplayableInSharedIr;
        }
        Kernel | Polyhedron | PointHull | VoxelRepair => {
            (2, "source stock lacks a shared parametric definition")
        }
        VoxelJoin | VoxelCut | VoxelCommon | Part | Lap | Pin | Joint | Snap | PocketTool
        | Latch | BentJoint | JointJoin | JointCut | WithLatch => (
            2,
            "operands and named bodies need shared construction references",
        ),
        MoveFeature => (3, "frame or displacement lacks a live reference"),
        RaisedAlong | EngravedAlong | Texture | Inlay | Grip | Relief | ReliefCut => {
            (8, "profile or surface detail lacks editable geometry")
        }
        ShapedExtrude | FreeSurface | Implicit | AnyShell | AnyHollow | AnyOffset
        | AnyShellAround | TrimFrame | VoxelOffset | VoxelShell | Infill | Lattice => {
            (10, "sections, guides or walls need typed replay")
        }
        Simplify | FewerTriangles | ResizeFeature | ChangeEdge => (
            11,
            "face and edge selections need replay across topology changes",
        ),
    };
    SdkStatus::TrackedSdkGap { rank, reason }
}

#[test]
fn every_registered_operation_has_a_shared_ir_disposition() {
    let mut seen = HashSet::new();
    let mut gaps = 0;
    let mut replayable = 0;
    for &kind in OperationKind::ALL {
        assert!(seen.insert(kind), "duplicate {kind:?}");
        match status(kind) {
            SdkStatus::GenuineFixedInput => assert_eq!(kind, OperationKind::Import),
            SdkStatus::TrackedSdkGap { rank, reason } => {
                assert!(
                    (2..=11).contains(&rank) && !reason.trim().is_empty(),
                    "{kind:?}"
                );
                gaps += 1;
            }
            SdkStatus::ReplayableInSharedIr => {
                fixtures::edit_and_replay(kind);
                replayable += 1;
            }
        }
    }
    // Headed drills and rounded profiles extend Drill and Extrude. Fits and insertion
    // orders are requirements. None adds another solid operation kind.
    let fixed = seen.len() - replayable - gaps;
    assert_eq!((seen.len(), replayable, gaps, fixed), (102, 59, 42, 1));
}

fn expect_construction(solid: &Solid, kind: OperationKind, class: ConstructionClass) {
    let design = Design::new(
        &Printer::unmeasured(),
        vec![Part::new("sample", solid).unwrap()],
        vec![],
        vec![],
    )
    .unwrap();
    let document = design.document();
    // make a new construction payload visible to this gate
    let [BodyConstruction { definition, node }] = document.construction() else {
        panic!("expected a single body definition")
    };
    assert_eq!(*definition, solid.definition_id());
    assert_eq!(node.operation(), Some(kind));
    assert_eq!(node.class(), class);
    if status(kind) == SdkStatus::ReplayableInSharedIr {
        let model = fixtures::capture(solid);
        let rebuilt = model.rebuild().unwrap();
        assert!((rebuilt.parts()[0].volume() - solid.volume().in_mm3()).abs() < 1e-2);
    }
}

#[test]
fn drilled_plate_keeps_numeric_history_and_editable_dimensions() {
    let plate = |height| Solid::block(mm(60.), mm(40.), mm(height), Point3::ORIGIN).unwrap();
    let drill = |height| {
        plate(height)
            .drill(Drill::through(
                Point3::new(mm(10.), mm(0.), mm(height / 2.)),
                -Direction::Z,
                mm(3.),
            ))
            .unwrap()
    };
    let original = drill(10.);
    let edited = original.with_plate_thickness(mm(16.)).unwrap();
    let rebuilt = drill(16.);
    assert_eq!(edited.bounds(), rebuilt.bounds());
    assert!((edited.volume().in_mm3() - rebuilt.volume().in_mm3()).abs() < 1e-5);
    assert_ne!(original.definition_id(), edited.definition_id());
    expect_construction(
        &plate(10.),
        OperationKind::Block,
        ConstructionClass::Replayable,
    );
    for solid in [&original, &edited] {
        expect_construction(solid, OperationKind::Drill, ConstructionClass::Replayable);
        assert!(matches!(
            solid.construction().parent(),
            Some(ConstructionNode::Block(_))
        ));
        assert!(matches!(solid.history().step(), Step::Cut { base, .. }
            if matches!(base.step(), Step::Primitive(_))));
    }
}

#[test]
fn shared_replay_keeps_the_sdk_construction_classes() {
    let post = Solid::cylinder(mm(4.), mm(10.), Point3::ORIGIN).unwrap();
    expect_construction(
        &post,
        OperationKind::Cylinder,
        ConstructionClass::SourceRequired,
    );
    let moved = post.moved(Point3::new(mm(2.), mm(0.), mm(0.))).unwrap();
    expect_construction(&moved, OperationKind::Move, ConstructionClass::Opaque);
    let ConstructionNode::Operation(record) = moved.construction() else {
        panic!("lost parent")
    };
    assert_eq!(record.parents()[0].definition, post.definition_id());
    assert!(!record.reason.is_empty());
    assert_eq!(status(record.operation), SdkStatus::ReplayableInSharedIr);
    let common = post.common(&moved).unwrap();
    expect_construction(&common, OperationKind::Common, ConstructionClass::Opaque);
    let inputs: Vec<_> = common
        .construction()
        .parents()
        .map(ConstructionNode::operation)
        .collect();
    assert_eq!(
        inputs,
        [Some(OperationKind::Cylinder), Some(OperationKind::Move)]
    );
}

#[test]
fn imported_mesh_retains_its_fixed_origin() {
    let stock = Solid::block(mm(2.), mm(3.), mm(4.), Point3::ORIGIN).unwrap();
    let text = write_stl_text(&[stock], "stock").unwrap();
    let imported = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter)
        .unwrap()
        .solid()
        .unwrap();
    let node = imported.construction();
    assert_eq!(node.origin(), Origin::Imported);
    assert_eq!(node.class(), ConstructionClass::Imported);
    assert_eq!(
        status(node.operation().unwrap()),
        SdkStatus::GenuineFixedInput
    );
    assert!(matches!(
        imported.history().step(),
        Step::Fixed {
            why: FixedReason::Imported,
            ..
        }
    ));
}

use feruscad::{
    BodyIntent, Brim, Color, Filament, Fit, Gap, Intent, Material, PartFit, PartRole, Relief,
    Requirement, RestOptions, Sides, Supports,
};
use feruscad_kernel::{MateGeometry, MatePair, MateRule, ORIGIN};

// these SDK choices still have no route from the evaluated document to shared intent
const ASSEMBLY: SdkStatus = SdkStatus::TrackedSdkGap {
    rank: 7,
    reason: "only mates between named faces of single bodies have shared records",
};
const CHECK: SdkStatus = SdkStatus::TrackedSdkGap {
    rank: 7,
    reason: "chosen overlaps, side measurements, tool access and removal still need shared checks",
};
const PRINT: SdkStatus = SdkStatus::TrackedSdkGap {
    rank: 7,
    reason: "print preparation choices need shared manufacturing intent",
};

#[test]
fn non_solid_choices_require_explicit_shared_ir_dispositions() {
    let point = MateGeometry::Point(ORIGIN);
    let pair = MatePair::new(point, point).unwrap();
    let geometry = match point {
        MateGeometry::Flat(_) | MateGeometry::Line(_) | MateGeometry::Point(_) => ASSEMBLY,
    };
    let seats = match pair {
        MatePair::PlanePlane { stays: _, moves: _ }
        | MatePair::PlanePoint { stays: _, moves: _ }
        | MatePair::PointPlane { stays: _, moves: _ }
        | MatePair::PointPoint { stays: _, moves: _ }
        | MatePair::AxisAxis { stays: _, moves: _ }
        | MatePair::AxisPoint { stays: _, moves: _ }
        | MatePair::PointAxis { stays: _, moves: _ } => ASSEMBLY,
    };
    let mate = match MateRule::Coincident(pair) {
        MateRule::Coincident(_)
        | MateRule::Concentric { stays: _, moves: _ }
        | MateRule::Distance { pair: _, gap: _ }
        | MateRule::Angle {
            stays: _,
            moves: _,
            degrees: _,
        } => ASSEMBLY,
    };
    let sides = match Sides::Around(Direction::Z) {
        Sides::Closest | Sides::Along(_) | Sides::Around(_) => CHECK,
    };
    let gap = Gap::Fit(Fit::Sliding);
    let fit = match gap {
        Gap::Fit(Fit::Press | Fit::Snug | Fit::Sliding | Fit::Loose) | Gap::Exact(_) => CHECK,
    };
    let RestOptions { down, within } = RestOptions::default();
    assert_eq!((down, within), (-Direction::Z, mm(0.05)));

    let supports = Supports::FromBed;
    let brim = Brim::Width(mm(2.));
    let relief = Relief::By(mm(0.1));
    let support_rule = match supports {
        Supports::Everywhere | Supports::FromBed | Supports::Off => SdkStatus::ReplayableInSharedIr,
    };
    let brim_rule = match brim {
        Brim::Auto | Brim::On | Brim::Width(_) | Brim::Off => SdkStatus::ReplayableInSharedIr,
    };
    let relief_rule = match relief {
        Relief::ByPrinter => PRINT,
        Relief::By(_) => SdkStatus::ReplayableInSharedIr,
    };
    let filament = Filament::new(1, "Blue PLA", Color::rgb(12, 34, 56)).unwrap();
    let stock = Solid::block(mm(5.), mm(5.), mm(5.), Point3::ORIGIN).unwrap();
    let base = Part::new("base", &stock)
        .unwrap()
        .with_supports(supports)
        .unwrap()
        .with_brim(brim)
        .unwrap()
        .with_relief(relief)
        .unwrap()
        .with_filament(&filament)
        .unwrap();
    let cover = Part::new("cover", &stock)
        .unwrap()
        .with_place((mm(0.), mm(0.), mm(6.)))
        .unwrap();
    let clearance = PartFit::clearance(&base, &cover, gap).unwrap();
    let limit = Requirement::fits_in(&base, (mm(6.), mm(6.), mm(6.))).unwrap();
    let design = Design::new(
        &Printer::unmeasured(),
        vec![base, cover],
        vec![clearance.clone()],
        vec![limit.clone()],
    )
    .unwrap();
    let document = design.document();
    let Intent {
        name: _,
        inputs,
        fits,
        requirements,
        printer: _,
        bodies,
        rigid_groups,
    } = document.intent();
    assert!(inputs.is_empty() && rigid_groups.is_empty());
    assert_eq!(fits.as_slice(), &[clearance]);
    assert_eq!(requirements.as_slice(), &[limit]);
    let [
        BodyIntent {
            key,
            role,
            filaments,
            interior,
        },
        _,
    ] = bodies.as_slice()
    else {
        panic!("expected the two authored bodies")
    };
    assert_eq!(key.part.as_str(), "base");
    assert_eq!(*role, PartRole::Printed);
    let role_rule = match role {
        PartRole::Printed | PartRole::Reference => PRINT,
    };
    assert_eq!(filaments.as_slice(), std::slice::from_ref(&filament));
    assert_eq!(interior.as_ref(), Some(&filament));
    let Color { red, green, blue } = filament.color();
    assert_eq!(
        (filament.slot(), filament.name(), red, green, blue),
        (1, "Blue PLA", 12, 34, 56)
    );
    let material = match filament.material().unwrap() {
        Material::Pla | Material::Petg | Material::Abs | Material::Asa => PRINT,
    };
    for status in [support_rule, brim_rule, relief_rule] {
        assert_eq!(status, SdkStatus::ReplayableInSharedIr);
    }
    for status in [geometry, seats, mate, sides, fit, role_rule, material] {
        assert!(matches!(status, SdkStatus::TrackedSdkGap {rank: 7, reason} if !reason.is_empty()));
    }
}

// private enums and #[non_exhaustive] types cannot be matched exhaustively from
// an integration test. Pin the complete declarations, including payloads, so a
// new option cannot bypass the inventory by sharing an existing wrapper
fn declaration(source: &str, name: &str, expected: &str, status: SdkStatus) {
    let (_, rest) = source
        .split_once(&format!("{name} {{"))
        .unwrap_or_else(|| panic!("missing {name}"));
    let (fields, _) = rest.split_once("\n}").unwrap();
    let normalized = |s: &str| {
        s.lines()
            .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
            .flat_map(str::split_whitespace)
            .collect::<String>()
            .replace("pub(crate)", "")
            .replace("pub(super)", "")
            .replace(",}", "}")
            .trim_end_matches(',')
            .to_owned()
    };
    assert_eq!(
        normalized(fields),
        normalized(expected),
        "classify changes to {name}"
    );
    assert!(matches!(status, SdkStatus::TrackedSdkGap {rank: 6 | 7, reason} if !reason.is_empty()));
}

#[test]
fn private_and_open_sdk_intent_kinds_are_exhaustive() {
    let assembly = include_str!("../src/assembly.rs");
    declaration(
        assembly,
        "struct Seat",
        "part: String, geometry: MateGeometry, origin: SeatOrigin",
        ASSEMBLY,
    );
    declaration(
        assembly,
        "enum SeatOrigin",
        "Named(FaceName), Face, Edge, Plane, Axis, Point",
        ASSEMBLY,
    );
    declaration(
        assembly,
        "struct Mate",
        "stays: Seat, moves: Seat, relation: Relation",
        ASSEMBLY,
    );
    declaration(
        assembly,
        "enum Relation",
        "Coincident, Concentric, Distance(Dim<Length>), Angle(Dim<Angle>)",
        ASSEMBLY,
    );
    let mating = include_str!("../src/assembly/mating.rs");
    declaration(
        mating,
        "struct Mating",
        "id: MatingId, parts: Vec<Mated>, rigid: Vec<Name>, held: Vec<String>, mates: Vec<Mate>",
        ASSEMBLY,
    );
    declaration(mating, "enum PlacedBy", "Author, Mates(MatingId)", ASSEMBLY);
    declaration(
        mating,
        "struct Mated",
        "name: Name, start: Placement, was_mated: bool, motion: Motion",
        ASSEMBLY,
    );
    declaration(
        mating,
        "enum Motion",
        "Still, Mated, Carried(String)",
        ASSEMBLY,
    );
    let requirements = include_str!("../src/require.rs");
    declaration(
        requirements,
        "enum Asked",
        "
        Part(PartRule), Motion(Box<MotionRule>), Play(PartPlay), Order(AssemblyOrder),
        Latch(LatchRule), Still(Box<StillRule>), Fastener(Box<FastenerInstall>),
        Spring(Box<SpringInstall>), Stack(Box<ToleranceStack>)",
        CHECK,
    );
    declaration(
        requirements,
        "struct PartRule",
        "part: Name, rule: Rule",
        CHECK,
    );
    declaration(
        requirements,
        "enum Rule",
        "
        VolumeAtMost(Positive<Volume>), VolumeAtLeast(Positive<Volume>),
        MassAtMost { limit: Positive<Mass>, density: MaterialDensity },
        FitsIn([Positive<Length>; 3])",
        CHECK,
    );
    declaration(
        requirements,
        "struct Question",
        "subject: Subject, parts: Vec<(Name, Option<usize>)>, detail: String",
        CHECK,
    );
    declaration(
        include_str!("../src/report.rs"),
        "enum Subject",
        "
        Closed, Crossing, Pieces, Bed, Plates, PlateGap, Bodies, BodyGap, FirstLayer,
        Hollows, Contact, Overhang, Reach, MidAir, Foot, BodyWidth, Overlap, Clearance,
        SideGap, RestsOn, Slide, Fill, VolumeAtMost, VolumeAtLeast, MassAtMost, Size,
        Motion, Rest, Play, AssemblyOrder, Latch, PlayClearance, Fastener, ToolAccess,
        Spring, ToleranceStack",
        CHECK,
    );
    declaration(
        requirements,
        "struct PartFit",
        "first: FitSide, second: FitSide, rule: FitRule, dimensions: Option<Box<FitDimensions>>",
        CHECK,
    );
    declaration(
        requirements,
        "enum FitRule",
        "
        Clearance { gap: Gap, within: Clearance, pull: Point3, in_round_hole: bool, sides: Sides },
        Press { in_round_hole: bool, pull: Point3 },
        PressBy { overlap: Positive<Length>, within: Clearance, in_round_hole: bool },
        RestsOn(RestOptions), Seats",
        CHECK,
    );
    declaration(
        include_str!("../src/require/side.rs"),
        "struct FitSide",
        "item: PartItem, body: Option<BodyPoint>",
        CHECK,
    );
    declaration(
        include_str!("../src/item.rs"),
        "enum Which",
        "Whole, Piece(usize), Pin(usize)",
        CHECK,
    );
    let part = include_str!("../src/part.rs");
    declaration(
        part,
        "struct PartData",
        "name: Name, stock: Stock, placed_by: PlacedBy",
        PRINT,
    );
    declaration(
        part,
        "struct Body",
        "name: Name, solid: Solid, filament: Option<Filament>, paint: Option<paint::Paint>",
        PRINT,
    );
    declaration(
        part,
        "enum Make",
        "Bodies(Vec<Body>), Split { whole: Solid, seams: Vec<Seam>, prints: Vec<Move> }",
        PRINT,
    );
    declaration(
        part,
        "enum Berth",
        "Anywhere, On(usize), At { plate: usize, spot: Point2 }",
        PRINT,
    );
    declaration(
        part,
        "struct PartOptions",
        "
        print: Move, bed: Option<FaceName>, place: Move, berth: Berth, spot_dim: Option<Box<DimPoint2>>, auto_supports: bool, explicit_gap: bool, explicit_contact: bool, pieces: usize,
        body_gap: Gap, least_contact: Area, most_overhang: Option<Area>,
        most_reach: Option<Length>, most_mid_air: Option<usize>, least_width: Option<Length>,
        supports: Option<Supports>, brim: Option<Brim>, relief: Option<Relief>",
        PRINT,
    );
    let role = include_str!("../src/part/role.rs");
    declaration(
        role,
        "enum Stock",
        "Printed(Box<Printing>), Reference(Hardware)",
        PRINT,
    );
    declaration(
        role,
        "struct Printing",
        "make: Make, filament: Option<Filament>, options: PartOptions",
        PRINT,
    );
    declaration(
        role,
        "struct Hardware",
        "bodies: Vec<Body>, place: Move, color: Option<Color>",
        PRINT,
    );
    declaration(
        include_str!("../src/filament.rs"),
        "struct Filament",
        "slot: u32, name: String, color: Color",
        PRINT,
    );
    declaration(include_str!("../src/input.rs"), "enum InputValue", "
        Quantity(Quantity), Count(i64), Switch(bool), Choice(String), Text(String), File(InputFile)",
        SdkStatus::TrackedSdkGap {rank: 6, reason: "evaluated SDK inputs need live parameter dependencies"});
}

#[test]
fn assembly_members_and_paint_assignments_need_shared_records() {
    let groups = include_str!("../src/group.rs");
    declaration(
        groups,
        "struct RigidGroup",
        "name: Name, members: Vec<Member>, place: Placement, placed_by: PlacedBy",
        ASSEMBLY,
    );
    declaration(
        groups,
        "enum Member",
        "Part(Part, Placement), Group(RigidGroup)",
        ASSEMBLY,
    );
    declaration(
        include_str!("../src/assembly.rs"),
        "struct Assembly",
        "tree: kernel::Assembly, parts: Vec<Part>, rigid: Vec<RigidGroup>",
        ASSEMBLY,
    );
    // the SDK stores the hierarchy in the kernel tree, outside its flat part list
    declaration(
        include_str!("../../kernel/src/assembly.rs"),
        "struct Assembly",
        "name: String, shape: Option<Arc<Solid>>, placement: Placement, on_plate: Placement,
        notes: Vec<(String, String)>, is_rigid: bool, children: Vec<Self>",
        ASSEMBLY,
    );
    declaration(
        include_str!("../src/part/paint.rs"),
        "struct Paint",
        "shape: kernel::Painted, filaments: Arc<[Filament]>, main: usize, of: Arc<[usize]>",
        PRINT,
    );
    let paint = include_str!("../../kernel/src/paint.rs");
    declaration(
        paint,
        "struct Painted",
        "solid: Solid, base: Option<Color>,
        colors: Table<FaceNumber, Option<Color>>, notes: Vec<TagNote>, unsure: f64",
        PRINT,
    );
    declaration(
        paint,
        "struct TagNote",
        "tag: Arc<str>, key: Arc<str>, value: Arc<str>",
        PRINT,
    );
    declaration(
        paint,
        "struct Color",
        "pub red: u8, pub green: u8, pub blue: u8",
        PRINT,
    );
}

#[test]
fn seams_and_joint_choices_require_a_disposition() {
    use feruscad::{Dovetails, Joint, Pins, Plane, Seam};
    for joint in [
        Joint::Flat,
        Joint::Pins(Pins::default()),
        Joint::Dovetails(Dovetails::along(Direction::X)),
    ] {
        let seam = Seam::new(Plane::ground(), joint).unwrap();
        assert_eq!(seam.joint(), &joint);
        let status = match seam.joint() {
            Joint::Flat
            | Joint::Pins(Pins {
                diameter: _,
                depth: _,
                count: _,
                wall: _,
                gap: _,
                upright_holes: _,
                fixed: _,
            })
            | Joint::Dovetails(Dovetails {
                slide: _,
                width: _,
                depth: _,
                count: _,
                wall: _,
                gap: _,
            }) => PRINT,
        };
        assert_eq!(status, PRINT);
    }
    declaration(
        include_str!("../src/joint.rs"),
        "struct Seam",
        "at: Plane, joint: Joint",
        PRINT,
    );
    declaration(
        include_str!("../src/split.rs"),
        "enum Joints",
        "Flat, Pins(PinTool, Vec<Pin>), Tails(TailTool, Vec<Tail>)",
        PRINT,
    );
    let joints = include_str!("../src/joints.rs");
    declaration(
        joints,
        "struct JointPair",
        "kind: &'static str, made: kernel::Joint, first: Solid, second: Solid",
        ASSEMBLY,
    );
    declaration(
        joints,
        "enum JointTravel",
        "Turns(JointWay<Angle>), Slides(JointWay<Length>)",
        ASSEMBLY,
    );
    declaration(
        joints,
        "struct JointWay<D: Drive>",
        "range: [D; 2], made: kernel::JointTravel",
        ASSEMBLY,
    );
    declaration(
        joints,
        "struct JointLean",
        "pub lean: Angle, pub toward: Angle, pub turned: Angle",
        ASSEMBLY,
    );
    declaration(
        joints,
        "struct JointExtra",
        "pub solid: Solid, pub place: Move, pub way_in: Option<JointTravel>",
        ASSEMBLY,
    );
    declaration(
        joints,
        "struct JointHold",
        "pub along: Direction, pub play: Length",
        ASSEMBLY,
    );
    declaration(
        joints,
        "struct JointBend",
        "pub by: Length, pub strain: f64",
        ASSEMBLY,
    );
    declaration(
        include_str!("../src/joints/hinges.rs"),
        "enum HingePin",
        "Snaps { allowed_strain: f64 }, Filament, Pressed { by: Length }, Screw { hole: Length }",
        ASSEMBLY,
    );
    let pockets = include_str!("../src/joints/pockets.rs");
    declaration(pockets, "enum NutShape", "Hex, Square", ASSEMBLY);
    declaration(pockets, "enum NutWay", "Across, Along", ASSEMBLY);
}
