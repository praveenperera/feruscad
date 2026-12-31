//! Export assemblies to SOLIDWORKS and Inventor, read their native mates back and edit the model
#![cfg(all(feature = "solidworks", feature = "inventor"))]

use cfb::CompoundFile;
use feruscad_exchange::{
    Anchor, AssemblyExport, AssemblyExportError, Exchange, FixedReason, FunctioningRelationship,
    Input, Inputs, Limits, Outcome, Policy, ReadAssembly, ReadRule, RelationshipAccount,
    RelationshipError, RelationshipLosses, RelationshipSource, Selection, Sense, Target, Transfer,
    UnsupportedReason, ValueLink, export_inventor_assembly, export_solidworks_assembly,
    read_inventor_assembly, read_solidworks_assembly,
};
use feruscad_files::{
    FileUnit,
    parametric::{
        Depth, FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Occurrence,
        OccurrenceFace, Parameters, ParametricModel, PlannedFeature, PlannedLoop, PlannedMate,
        PlannedMateRule, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule, PlannedSketch,
        Rebuilt, StepOrigin, Support, Work,
    },
    read_stl,
};
use feruscad_kernel::{Affine, FaceName, Placement, PlaneName, v2, v3};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read, Write},
};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn point(name: &str, x: f64, y: f64) -> PlannedPoint {
    PlannedPoint {
        name: key(name),
        near: v2(x, y),
    }
}

fn block(name: &str, size: [Formula; 3], bore: Option<[Formula; 2]>) -> PlannedPart {
    let [width, depth, height] = size;
    let at = |x, y| PlannedRule::At {
        point: key("a"),
        x,
        y,
    };
    let [a, b, c, d] = ["a", "b", "c", "d"].map(key);
    let long = |a: &Key, b: &Key, length| PlannedRule::Distance {
        a: a.clone(),
        b: b.clone(),
        length,
    };
    let level = |a: &Key, b: &Key| PlannedRule::Horizontal {
        a: a.clone(),
        b: b.clone(),
    };
    let upright = |a: &Key, b: &Key| PlannedRule::Vertical {
        a: a.clone(),
        b: b.clone(),
    };
    let outline = PlannedSketch::new(
        vec![
            point("a", 0., 0.),
            point("b", 9., 0.),
            point("c", 9., 9.),
            point("d", 0., 9.),
        ],
        vec![
            at(mm(0.), mm(0.)),
            level(&a, &b),
            upright(&b, &c),
            level(&d, &c),
            upright(&a, &d),
            long(&a, &b, width),
            long(&a, &d, depth),
        ],
        PlannedLoop::Polygon(vec![a.clone(), b, c, d]),
        Vec::new(),
    );
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::canonical(PlaneName::Xy),
            sketch: outline.unwrap(),
            height,
            origin: StepOrigin::Authored,
        },
    };
    let bore = bore.map(|[x, y]| {
        let sketch = PlannedSketch::new(
            vec![point("a", 0., 0.)],
            vec![at(x, y)],
            PlannedLoop::Circle {
                center: a,
                radius: mm(4.),
            },
            Vec::new(),
        );
        PlannedFeature {
            name: key("bore"),
            origin: StepOrigin::Authored,
            work: Work::Pocket {
                on: Support::Face(FaceName::feature("stock").end()),
                sketch: sketch.unwrap(),
                depth: Depth::Through,
            },
        }
    });
    PlannedPart::single(key(name), first, bore.into_iter().collect())
}

fn placed(name: &str, part: &str, place: Placement, is_held: bool) -> Occurrence {
    Occurrence {
        name: key(name),
        part: key(part),
        place,
        is_held,
    }
}

fn mate(
    name: &str,
    stays: (&str, FaceName),
    moves: (&str, FaceName),
    rule: PlannedMateRule,
) -> PlannedMate {
    let [stays, moves] = [stays, moves].map(|(of, face)| OccurrenceFace { of: key(of), face });
    PlannedMate {
        name: key(name),
        stays,
        moves,
        rule,
    }
}

fn top() -> FaceName {
    FaceName::feature("stock").end()
}

fn bottom() -> FaceName {
    FaceName::feature("stock").start()
}

/// The wall over the sketch edge from `a` to `b`, which looks along -Y
fn front() -> FaceName {
    FaceName::feature("stock").side(0, 4)
}

fn hole() -> FaceName {
    FaceName::feature("bore").side(0, 1)
}

fn moved(map: Affine) -> Placement {
    Placement::new(map).unwrap()
}

fn away() -> Placement {
    moved(Affine::shift(v3(90., 15., 5.)))
}

/// An arm above a base, in the bore of the base and turned about it
fn two_parts() -> ModelParts {
    let parameters = vec![
        (key("width"), mm(60.)),
        (key("half"), of("width") / 2.),
        (key("thick"), mm(10.)),
        (key("gap"), mm(5.)),
        (key("turn"), Formula::degrees(30.)),
    ];
    ModelParts {
        parameters: Parameters::new(parameters).unwrap(),
        parts: vec![
            block(
                "base",
                [of("width"), mm(40.), of("thick")],
                Some([of("half"), mm(20.)]),
            ),
            block(
                "arm",
                [of("half"), mm(20.), mm(6.)],
                Some([mm(10.), mm(10.)]),
            ),
        ],
        occurrences: vec![
            placed("ground", "base", moved(Affine::shift(v3(3., 4., 5.))), true),
            placed("lever", "arm", away(), false),
        ],
        mates: vec![
            mate(
                "pivot",
                ("ground", hole()),
                ("lever", hole()),
                PlannedMateRule::Concentric,
            ),
            mate(
                "lift",
                ("ground", top()),
                ("lever", bottom()),
                PlannedMateRule::Distance(of("gap") * 2. + mm(1.)),
            ),
            mate(
                "swing",
                ("ground", front()),
                ("lever", front()),
                PlannedMateRule::Angle(of("turn") + Formula::degrees(15.)),
            ),
        ],
        ..Default::default()
    }
}

/// The same with a lid that lies on the arm, and with a second arm that nothing holds
fn three_parts() -> ModelParts {
    let mut own = two_parts();
    own.parts
        .push(block("lid", [mm(24.), mm(14.), mm(3.)], None));
    let turned = moved(Affine::turn_z(90.).then(Affine::shift(v3(-30., 0., 0.))));
    own.occurrences.extend([
        placed("cover", "lid", away(), false),
        placed("spare", "arm", turned, false),
    ]);
    own.mates.push(mate(
        "on_arm",
        ("lever", top()),
        ("cover", bottom()),
        PlannedMateRule::Coincident,
    ));
    own.mates.push(mate(
        "reach",
        ("ground", front()),
        ("cover", front()),
        PlannedMateRule::Distance(of("gap")),
    ));
    own
}

fn model(own: ModelParts) -> ParametricModel {
    ParametricModel::new(key("linkage"), own).unwrap()
}

fn rebuilt(own: ModelParts) -> Rebuilt {
    model(own).rebuild().unwrap()
}

struct Written {
    file: String,
    bytes: Vec<u8>,
    parts: Vec<(String, Vec<u8>)>,
    account: RelationshipAccount,
    transfers: Vec<Transfer>,
    status: &'static str,
    checks: usize,
}

impl Written {
    fn new<P>(export: AssemblyExport<P>, bytes: impl Fn(P) -> Vec<u8>) -> Self {
        Self {
            file: export.file_name,
            bytes: export.bytes,
            parts: export
                .parts
                .into_iter()
                .map(|own| (own.file_name, bytes(own.export)))
                .collect(),
            account: export.relationships,
            transfers: export.transfers,
            status: export.native_validation,
            checks: export.native_checks.len(),
        }
    }

    fn outcome(&self, item: &str, property: &str) -> (Outcome, &'static str) {
        let mut found = self
            .transfers
            .iter()
            .filter(|own| own.item == item && own.property == property);
        let (Some(own), None) = (found.next(), found.next()) else {
            panic!("{item} needs one {property}")
        };
        (own.outcome, own.reason)
    }

    /// The bounds and the volume that the importer of FerusCAD finds in the saved files
    fn measured(&self) -> [f64; 7] {
        let mut inputs = Inputs::new(&self.file, &self.bytes);
        inputs.dependencies = self
            .parts
            .iter()
            .map(|(name, bytes)| Input { name, bytes })
            .collect();
        let session = Exchange::open(inputs, Limits::default()).unwrap();
        let whole = session.select(Selection::Whole).unwrap();
        let plan = session.plan(whole, Target::StlBinary, Policy::Standard);
        let mut stl = Vec::new();
        plan.unwrap().execute(&mut stl, |_| {}).unwrap();
        let mesh = read_stl(&stl, FileUnit::Millimeter).unwrap();
        let bounds = mesh.bounds().unwrap();
        let (low, high) = (bounds.low, bounds.high);
        [low.x, low.y, low.z, high.x, high.y, high.z, mesh.volume()]
    }
}

type Refused = Vec<(RelationshipSource, UnsupportedReason)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cad {
    Solidworks,
    Inventor,
}

const BOTH: [Cad; 2] = [Cad::Solidworks, Cad::Inventor];

fn refused<E: std::error::Error>(why: AssemblyExportError<E>) -> Refused {
    match why {
        AssemblyExportError::StrictRelationshipsRefused(refused) => refused
            .into_iter()
            .map(|own| (own.source, own.reason))
            .collect(),
        why => panic!("{why}"),
    }
}

impl Cad {
    fn export(self, rebuilt: &Rebuilt, mode: HistoryMode) -> Result<Written, Refused> {
        let out = match self {
            Self::Solidworks => export_solidworks_assembly(rebuilt, mode)
                .map(|own| Written::new(own, |part| part.bytes))
                .map_err(refused)?,
            Self::Inventor => export_inventor_assembly(rebuilt, mode)
                .map(|own| Written::new(own, |part| part.bytes))
                .map_err(refused)?,
        };
        if let Some(dir) = std::env::var_os("ASSEMBLY_SAMPLES") {
            let dir = std::path::Path::new(&dir)
                .join(format!("{self:?}-{}", out.account.mates().count()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(&out.file), &out.bytes).unwrap();
            for (name, bytes) in &out.parts {
                std::fs::write(dir.join(name), bytes).unwrap();
            }
        }
        Ok(out)
    }

    fn with_held(self, mut losses: Refused) -> Refused {
        if self == Cad::Solidworks {
            losses.push((
                RelationshipSource::Held(key("ground")),
                UnsupportedReason::Held,
            ));
        }
        losses
    }

    fn supported_mode(self) -> HistoryMode {
        match self {
            Cad::Solidworks => HistoryMode::AllowFixed,
            Cad::Inventor => HistoryMode::Strict,
        }
    }

    fn write(self, own: ModelParts) -> Written {
        self.export(&rebuilt(own), self.supported_mode()).unwrap()
    }

    fn read(
        self,
        bytes: &[u8],
        parts: &[(String, Vec<u8>)],
    ) -> Result<ReadAssembly, RelationshipError> {
        let parts: Vec<_> = parts
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        match self {
            Self::Solidworks => read_solidworks_assembly(bytes, &parts),
            Self::Inventor => read_inventor_assembly(bytes, &parts),
        }
    }

    fn reopened(self, out: &Written) -> ReadAssembly {
        self.read(&out.bytes, &out.parts).unwrap()
    }

    /// The native name of an occurrence
    fn component(self, occurrence: &str, copy: &str) -> String {
        match self {
            Self::Solidworks => copy.to_owned(),
            Self::Inventor => occurrence.to_owned(),
        }
    }

    fn mates_stream(self) -> &'static str {
        match self {
            Self::Solidworks => "/Contents/Config-0-MatesList",
            Self::Inventor => "/RSeStorage/Bdesign",
        }
    }

    /// A length in the unit of the saved records
    fn length(self, mm: f64) -> [u8; 8] {
        match self {
            Self::Solidworks => (mm / 1000.).to_le_bytes(),
            Self::Inventor => (mm / 10.).to_le_bytes(),
        }
    }
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} isn't {b}");
}

fn rule(read: &ReadAssembly, name: &str) -> (ReadRule, Sense, Option<String>) {
    let mate = read.mates.iter().find(|own| own.name == name);
    let mate = mate.unwrap_or_else(|| panic!("missing {name}"));
    (mate.rule, mate.sense, mate.expression.clone())
}

/// An occurrence, the mates that place it, the mates it lost, and its freedom
type Driven<'a> = (&'a str, Vec<&'a str>, Vec<&'a str>, Option<usize>);

fn driven(account: &RelationshipAccount) -> Vec<Driven<'_>> {
    account
        .functioning()
        .iter()
        .filter_map(|own| match own {
            FunctioningRelationship::DrivenPlacement(own) => Some((
                own.occurrence.as_str(),
                own.by.iter().map(Key::as_str).collect(),
                own.lost.iter().map(Key::as_str).collect(),
                own.freedom,
            )),
            _ => None,
        })
        .collect()
}

fn fixed(account: &RelationshipAccount) -> Vec<(&str, FixedReason, Anchor)> {
    let fixed = account.fixed().iter();
    fixed
        .map(|own| (own.occurrence.as_str(), own.reason.clone(), own.anchor))
        .collect()
}

/// Compares the saved files with the solids of the model through the general importer
fn same_geometry(out: &Written, rebuilt: &Rebuilt) {
    let mut bounds = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
    let mut volume = 0.;
    for own in rebuilt.placed() {
        let solid = rebuilt.solid(&own.name).unwrap().unwrap();
        let own = solid.bounds();
        for (at, value) in [own.low.x, own.low.y, own.low.z].into_iter().enumerate() {
            bounds[at] = bounds[at].min(value);
        }
        for (at, value) in [own.high.x, own.high.y, own.high.z].into_iter().enumerate() {
            bounds[at + 3] = bounds[at + 3].max(value);
        }
        volume += solid.volume();
    }
    let found = out.measured();
    for (found, wanted) in found.into_iter().zip(bounds) {
        assert!((found - wanted).abs() < 1e-3, "{found} isn't {wanted}");
    }
    // the mesh of a bore has straight edges
    assert!(
        (found[6] / volume - 1.).abs() < 2e-3,
        "{} isn't {volume}",
        found[6]
    );
}

#[test]
fn two_parts_keep_every_mate_and_formula() {
    for cad in BOTH {
        let rebuilt = rebuilt(two_parts());
        let out = cad.export(&rebuilt, cad.supported_mode()).unwrap();
        assert_eq!(out.parts.len(), 2);
        assert!(out.checks > 0 && !out.status.is_empty());

        let read = cad.reopened(&out);
        assert_eq!(out.account.check(&read), Ok(()));
        assert_eq!(read.mates.len(), 3);
        let (pivot, _, none) = rule(&read, "pivot");
        assert_eq!((pivot, none), (ReadRule::Concentric, None));
        let (ReadRule::Distance(lift), Sense::Opposed, Some(text)) = rule(&read, "lift") else {
            panic!("{cad:?} has no distance")
        };
        near(lift, 11.);
        // the SOLIDWORKS writer gives a product its own global variable
        let wanted = match cad {
            Cad::Solidworks => "\"Intermediate0\" + 1mm",
            Cad::Inventor => "gap * 2 ul + 1 mm",
        };
        assert_eq!(text, wanted);
        let (ReadRule::Angle(swing), _, Some(text)) = rule(&read, "swing") else {
            panic!("{cad:?} has no angle")
        };
        near(swing, 45.);
        assert!(text.contains("turn"), "{text}");
        for (name, value) in [("gap", 5.), ("turn", 30.)] {
            let own = read.parameters.iter().find(|own| own.0 == name).unwrap();
            near(own.1, value);
            assert_eq!(out.outcome(name, "parameter").0, Outcome::Translated);
        }

        let lift = out
            .account
            .mates()
            .find(|own| own.mate().unwrap().mate == key("lift"));
        let ValueLink::Formula { parameters, .. } = &lift.unwrap().value().unwrap().link else {
            panic!("a formula became a constant")
        };
        assert_eq!(*parameters, BTreeSet::from([key("gap")]));
        assert_eq!(
            driven(&out.account),
            [("lever", vec!["pivot", "lift", "swing"], vec![], Some(0))]
        );
        assert_eq!(fixed(&out.account).len(), 1);
        let losses: Refused = out
            .account
            .unsupported()
            .iter()
            .map(|loss| (loss.source.clone(), loss.reason))
            .collect();
        assert_eq!(losses, cad.with_held(vec![]));
        if cad == Cad::Solidworks {
            assert_eq!(
                cad.export(&rebuilt, HistoryMode::Strict).err(),
                Some(losses)
            );
            assert_eq!(out.outcome("ground", "held").0, Outcome::Unsupported);
        } else {
            assert_eq!(
                out.outcome("lift", "constraint_face").1,
                "no_persistent_face_key"
            );
        }
        let mut numeric = feruscad_exchange::AssemblyReport::default();
        numeric.record_numeric_fallback(&rebuilt);
        let RelationshipLosses::Known(losses) = numeric.relationships else {
            panic!("missing numeric losses")
        };
        assert!(
            losses
                .iter()
                .any(|loss| loss.of == RelationshipSource::Held(key("ground")))
        );
        same_geometry(&out, &rebuilt);
    }
}

#[test]
fn three_parts_separate_driven_places_from_fixed_ones() {
    for cad in BOTH {
        let rebuilt = rebuilt(three_parts());
        let out = cad.export(&rebuilt, cad.supported_mode()).unwrap();
        assert_eq!(out.parts.len(), 3, "two copies of the arm share one file");
        let read = cad.reopened(&out);
        assert_eq!(out.account.check(&read), Ok(()));

        let names: Vec<_> = read.components.iter().map(|own| own.name.clone()).collect();
        let wanted = [
            ("ground", "base-1"),
            ("lever", "arm-1"),
            ("cover", "lid-1"),
            ("spare", "arm-2"),
        ];
        assert_eq!(names, wanted.map(|(name, copy)| cad.component(name, copy)));
        assert_eq!(
            rule(&read, "on_arm"),
            (ReadRule::Coincident, Sense::Opposed, None)
        );
        let (reach, sense, _) = rule(&read, "reach");
        assert_eq!((reach, sense), (ReadRule::Distance(5.), Sense::Aligned));

        let anchor = match cad {
            Cad::Solidworks => Anchor::TransformOnly,
            Cad::Inventor => Anchor::Grounded,
        };
        assert_eq!(
            fixed(&out.account),
            [
                ("ground", FixedReason::Held, anchor),
                ("spare", FixedReason::Held, anchor),
            ]
        );
        let grounded: Vec<_> = read.components.iter().map(|own| own.grounded).collect();
        let is_grounded = cad == Cad::Inventor;
        assert_eq!(grounded, [is_grounded, false, false, is_grounded]);
        assert_eq!(
            out.outcome("spare", "placement").1,
            if is_grounded {
                "held_occurrence"
            } else {
                "fixed_transform"
            }
        );
        assert_eq!(out.outcome("cover", "placement").1, "mate_driven_placement");
        same_geometry(&out, &rebuilt);
    }
}

#[test]
fn strict_refuses_a_lost_mate_and_allow_fixed_reports_it() {
    for cad in BOTH {
        let mut own = three_parts();
        // past a half turn, which no undirected angle can say
        own.mates[2].rule = PlannedMateRule::Angle(of("turn") + Formula::degrees(170.));
        // the only mates of the lid
        for at in [3, 4] {
            own.mates[at].rule = PlannedMateRule::Angle(Formula::degrees(190.));
        }
        let rebuilt = rebuilt(own);
        let lost = ["swing", "on_arm", "reach"];
        let mut wanted = cad.with_held(
            lost.map(|name| {
                (
                    RelationshipSource::Mate(key(name)),
                    UnsupportedReason::Value,
                )
            })
            .to_vec(),
        );
        if cad == Cad::Solidworks {
            wanted.push((
                RelationshipSource::Held(key("spare")),
                UnsupportedReason::Held,
            ));
        }
        assert_eq!(
            cad.export(&rebuilt, HistoryMode::Strict).err(),
            Some(wanted.clone())
        );

        let out = cad.export(&rebuilt, HistoryMode::AllowFixed).unwrap();
        let read = cad.reopened(&out);
        assert_eq!(out.account.check(&read), Ok(()));
        let names: BTreeSet<_> = read.mates.iter().map(|own| own.name.as_str()).collect();
        assert_eq!(names, BTreeSet::from(["pivot", "lift"]));
        let unsupported = out.account.unsupported().iter();
        let unsupported: Vec<_> = unsupported
            .map(|own| (own.source.clone(), own.reason))
            .collect();
        assert_eq!(unsupported, wanted);
        let report = feruscad_exchange::AssemblyReport::from(&out.account);
        assert_eq!(report.functioning_joints.len(), 2);
        assert_eq!(report.driven_placements, [key("lever")]);
        assert_eq!(report.fixed_placements, ["ground", "cover", "spare"]);
        let RelationshipLosses::Known(losses) = report.relationships else {
            panic!("missing mate losses")
        };
        assert_eq!(losses.len(), wanted.len());
        for name in lost {
            assert_eq!(out.outcome(name, "mate").0, Outcome::Unsupported);
        }
        assert_eq!(
            driven(&out.account),
            [(
                "lever",
                vec!["pivot", "lift"],
                vec!["swing", "on_arm"],
                None
            )]
        );
        let gone = FixedReason::LostRelationships(vec![key("on_arm"), key("reach")]);
        let fixed = fixed(&out.account);
        assert!(fixed.iter().any(|own| own.0 == "cover" && own.1 == gone));
        assert_eq!(out.outcome("cover", "placement").0, Outcome::Invalidated);
        same_geometry(&out, &rebuilt);
    }
}

#[test]
fn losing_the_only_path_to_ground_disables_the_rest_of_the_chain() {
    let mut own = three_parts();
    own.mates
        .retain(|m| m.name == key("swing") || m.name == key("on_arm"));
    own.mates[0].rule = PlannedMateRule::Angle(Formula::degrees(190.));
    let rebuilt = rebuilt(own);
    for cad in BOTH {
        let out = cad.export(&rebuilt, HistoryMode::AllowFixed).unwrap();
        assert!(driven(&out.account).is_empty());
        assert_eq!(out.account.fixed().len(), 4);
        assert!(out.account.unsupported().iter().any(|loss| loss.source
            == RelationshipSource::Mate(key("on_arm"))
            && loss.reason == UnsupportedReason::Unanchored));
        assert!(cad.reopened(&out).mates.is_empty());
    }
}

#[test]
fn a_lost_placement_expression_does_not_drop_the_mates_on_the_same_part() {
    let mut own = two_parts();
    own.parts[0].place = Some(feruscad_files::parametric::PlannedTransform::Translate([
        of("gap"),
        mm(0.),
        mm(0.),
    ]));
    let rebuilt = rebuilt(own);
    for cad in BOTH {
        assert_eq!(
            cad.export(&rebuilt, HistoryMode::Strict).err(),
            Some(cad.with_held(vec![(
                RelationshipSource::Placement(key("ground")),
                UnsupportedReason::Placement
            )]))
        );
        let out = cad.export(&rebuilt, HistoryMode::AllowFixed).unwrap();
        let report = feruscad_exchange::AssemblyReport::from(&out.account);
        assert_eq!(report.functioning_joints.len(), 3);
        assert_eq!(report.driven_placements, [key("lever")]);
        assert_eq!(report.fixed_placements, ["ground"]);
        let RelationshipLosses::Known(losses) = report.relationships else {
            panic!("missing placement losses")
        };
        assert_eq!(losses.len(), 1 + usize::from(cad == Cad::Solidworks));
        assert_eq!(
            losses[0].of,
            feruscad_exchange::RelationshipSource::Placement(key("ground"))
        );
        assert_eq!(
            out.outcome("ground", "placement_formula").0,
            Outcome::Unsupported
        );
        assert_eq!(out.account.check(&cad.reopened(&out)), Ok(()));
    }
}

#[test]
fn a_gap_behind_the_face_is_live_in_inventor_only() {
    let mut own = two_parts();
    own.mates[1].rule = PlannedMateRule::Distance(mm(1.) - of("gap"));
    let rebuilt = rebuilt(own);
    let refused = Cad::Solidworks.export(&rebuilt, HistoryMode::Strict).err();
    assert_eq!(
        refused,
        Some(Cad::Solidworks.with_held(vec![(
            RelationshipSource::Mate(key("lift")),
            UnsupportedReason::Value
        )]))
    );
    let out = Cad::Inventor.export(&rebuilt, HistoryMode::Strict).unwrap();
    let (lift, ..) = rule(&Cad::Inventor.reopened(&out), "lift");
    assert_eq!(lift, ReadRule::Distance(-4.));
    same_geometry(&out, &rebuilt);
}

#[test]
fn an_edit_moves_parts_and_mates_together() {
    for cad in BOTH {
        let before = model(three_parts());
        let first = cad
            .export(&before.rebuild().unwrap(), cad.supported_mode())
            .unwrap();
        let edits = [
            ("width", mm(80.)),
            ("gap", mm(8.)),
            ("turn", Formula::degrees(45.)),
        ];
        let after = edits.into_iter().fold(before, |own, (name, formula)| {
            own.with_parameter(&key(name), formula).unwrap()
        });
        let after = after.rebuild().unwrap();
        let second = cad.export(&after, cad.supported_mode()).unwrap();
        let (old, new) = (cad.reopened(&first), cad.reopened(&second));

        let values = |read: &ReadAssembly| {
            ["lift", "swing", "reach"].map(|name| match rule(read, name).0 {
                ReadRule::Distance(value) | ReadRule::Angle(value) => value,
                own => panic!("{own:?}"),
            })
        };
        for (found, wanted) in values(&old).into_iter().zip([11., 45., 5.]) {
            near(found, wanted);
        }
        for (found, wanted) in values(&new).into_iter().zip([17., 60., 8.]) {
            near(found, wanted);
        }
        for name in ["lift", "swing", "reach"] {
            assert_eq!(
                rule(&old, name).2,
                rule(&new, name).2,
                "{name} keeps its equation"
            );
        }
        assert_eq!(second.account.check(&new), Ok(()));
        assert!(second.account.check(&old).is_err() && first.account.check(&new).is_err());

        let lever = &new.components[1];
        let wanted = after.place(&key("lever")).unwrap();
        assert!(lever.place.map().origin.distance_to(wanted.map().origin) < 1e-6);
        assert!(
            lever
                .place
                .map()
                .origin
                .distance_to(old.components[1].place.map().origin)
                > 5.
        );
        // the bore follows half of the width, so both parts have other solids
        same_geometry(&second, &after);
        assert_ne!(first.parts[0].1, second.parts[0].1);
    }
}

#[test]
fn the_same_model_gives_the_same_files() {
    for cad in BOTH {
        let [a, b] = [three_parts(), three_parts()].map(|own| cad.write(own));
        assert_eq!((a.bytes, a.parts), (b.bytes, b.parts));
    }
}

#[test]
fn a_mate_that_is_gone_or_changed_fails_the_check() {
    for cad in BOTH {
        let whole = cad.write(two_parts());
        let mut less = two_parts();
        less.mates.pop();
        let less = cad.write(less);
        let missing = RelationshipError::Count {
            expected: 3,
            found: 2,
        };
        assert_eq!(whole.account.check(&cad.reopened(&less)), Err(missing));

        let change = |change: &dyn Fn(&mut ModelParts), what| {
            let mut own = two_parts();
            change(&mut own);
            let other = cad.reopened(&cad.write(own));
            let failed = RelationshipError::Changed("lift".into(), what);
            assert_eq!(whole.account.check(&other), Err(failed), "{cad:?}");
        };
        // the same number without a parameter behind it
        change(
            &|own| own.mates[1].rule = PlannedMateRule::Distance(mm(11.)),
            "equation",
        );
        let renamed = |own: &mut ModelParts| own.mates[1].name = key("other");
        let mut own = two_parts();
        renamed(&mut own);
        let other = cad.reopened(&cad.write(own));
        let failed = RelationshipError::Missing("lift".into());
        assert_eq!(whole.account.check(&other), Err(failed));
    }
}

fn stream(file: &[u8], path: &str) -> Vec<u8> {
    let mut file = CompoundFile::open(Cursor::new(file)).unwrap();
    let mut bytes = Vec::new();
    file.open_stream(path)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

fn with_stream(file: &[u8], path: &str, bytes: &[u8]) -> Vec<u8> {
    let mut file = CompoundFile::open(Cursor::new(file.to_vec())).unwrap();
    file.create_stream(path).unwrap().write_all(bytes).unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

/// Changes the records behind the compression, so that only the reader of the mates can notice
fn tampered(cad: Cad, file: &[u8], path: &str, change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let stored = stream(file, path);
    let bytes = match cad {
        Cad::Solidworks => {
            let mut bytes = stored;
            change(&mut bytes);
            bytes
        }
        Cad::Inventor => {
            let (head, packed) = stored.split_at(18);
            let mut bytes = Vec::new();
            ZlibDecoder::new(packed).read_to_end(&mut bytes).unwrap();
            change(&mut bytes);
            let mut out = ZlibEncoder::new(head.to_vec(), Compression::default());
            out.write_all(&bytes).unwrap();
            out.finish().unwrap()
        }
    };
    with_stream(file, path, &bytes)
}

fn find(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let windows = bytes.windows(needle.len()).enumerate();
    windows
        .filter(|(_, own)| *own == needle)
        .map(|(at, _)| at)
        .collect()
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn damaged_mate_records_never_read_as_mates() {
    for cad in BOTH {
        let mut own = two_parts();
        own.mates[1].rule = PlannedMateRule::Distance(of("gap") + mm(2.25));
        let out = cad.write(own);
        let path = cad.mates_stream();
        let untouched = tampered(cad, &out.bytes, path, |_| {});
        assert_eq!(
            out.account
                .check(&cad.read(&untouched, &out.parts).unwrap()),
            Ok(())
        );

        let fails = |label: &str, change: &dyn Fn(&mut Vec<u8>)| {
            let bytes = tampered(cad, &out.bytes, path, change);
            let read = cad.read(&bytes, &out.parts);
            assert!(read.is_err(), "{cad:?} reads {label}: {read:?}");
        };
        fails("another gap", &|bytes| {
            let at = find(bytes, &cad.length(7.25));
            assert!(!at.is_empty(), "{cad:?} doesn't save the gap");
            for at in at {
                bytes[at..at + 8].copy_from_slice(&cad.length(9.5));
            }
        });
        fails("a cut stream", &|bytes| bytes.truncate(bytes.len() - 60));
        fails("a missing record", &|bytes| {
            let at = find(bytes, &wide("lift"))[0];
            bytes.drain(at - 40..at + 8);
        });
        fails("two mates of one name", &|bytes| {
            for at in find(bytes, &wide("pivot")) {
                bytes[at..at + 10].copy_from_slice(&wide("swing"));
            }
        });

        let mut file = CompoundFile::open(Cursor::new(out.bytes.clone())).unwrap();
        file.remove_stream(path).unwrap();
        file.flush().unwrap();
        let bytes = file.into_inner().into_inner();
        assert!(cad.read(&bytes, &out.parts).is_err());
    }
}

#[test]
fn every_part_has_to_be_the_one_that_was_placed() {
    for cad in BOTH {
        let out = cad.write(two_parts());
        assert!(cad.read(&out.bytes, &out.parts[..1]).is_err());
        let mut swapped = out.parts.clone();
        let base = swapped[0].1.clone();
        swapped[0].1 = std::mem::replace(&mut swapped[1].1, base);
        assert!(
            cad.read(&out.bytes, &swapped).is_err(),
            "{cad:?} takes another part"
        );
    }
}

/// Damage that the reader lets through has to leave every relationship and parameter as it was
#[test]
fn a_changed_byte_never_reads_as_another_assembly() {
    for cad in BOTH {
        let out = cad.write(two_parts());
        let path = cad.mates_stream();
        let mut len = 0;
        tampered(cad, &out.bytes, path, |bytes| len = bytes.len());
        let wanted = cad.reopened(&out).parameters;
        let mut refused = 0;
        // no step of the grid lines up with the records
        for at in (0..len).step_by(13) {
            let bytes = tampered(cad, &out.bytes, path, |bytes| bytes[at] ^= 0x55);
            let Ok(read) = cad.read(&bytes, &out.parts) else {
                refused += 1;
                continue;
            };
            // a name has no second copy in the document, so only the account can tell
            if out.account.check(&read).is_err() {
                refused += 1;
                continue;
            }
            assert_eq!(read.parameters.len(), wanted.len());
            for (read, wanted) in read.parameters.iter().zip(&wanted) {
                assert_eq!(read.0, wanted.0, "{cad:?} byte {at}");
                near(read.1, wanted.1);
            }
        }
        println!("{cad:?} refuses {refused} of {}", len.div_ceil(13));
        assert!(refused > 100, "{cad:?} refuses only {refused}");
    }
}
