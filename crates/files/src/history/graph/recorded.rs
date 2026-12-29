//! The graph of steps that were recorded while a solid was made

use std::sync::Arc;

use feruscad_kernel::{
    BoxPosition, InspectError, ORIGIN, Placement, RingOptions, RoundOptions, ShapeError, Solid,
    Tolerance, V2, block, cone, cylinder, sphere, torus,
};
use feruscad_units::{Angle, Length, Quantity};

use super::faces::{Dressing, Finder, Leaf, described};
use super::{
    FeatureGraph, FeatureKind, GraphConstraint, GraphElement, GraphFeature, GraphOccurrence,
    GraphPart, GraphSize, GraphSketch, GraphTransfer, RecordedSolid,
};
use crate::history::sketch::{Element, Rule, Ruled, SketchAxis, Sketched, Spot, Subject};
use crate::history::{
    CutDepth, EdgeTrace, Finish, FixedReason, History, IntentKind, Origin, Outcome, Primitive,
    PrimitiveKind, Prism, Similarity, Step, Turned,
};

/// The steps of one solid while they are collected
#[derive(Default)]
struct Walk {
    features: Vec<GraphFeature>,
    leaves: Vec<Leaf>,
    dressings: Vec<Dressing>,
    lost: Vec<GraphTransfer>,
}

/// Where a branch of the history goes
#[derive(Clone, Copy)]
struct Way {
    by: Similarity,
    /// Whether it is taken away in the end
    is_tool: bool,
}

pub(super) fn graph<'a>(
    name: &str,
    solids: impl IntoIterator<Item = RecordedSolid<'a>>,
) -> Result<FeatureGraph, InspectError> {
    let (mut parts, mut lost, mut occurrences) = (Vec::new(), Vec::new(), Vec::new());
    for own in solids {
        let RecordedSolid {
            name: part,
            place,
            solid,
            history,
        } = own;
        occurrences.push(GraphOccurrence {
            id: None,
            name: part.into(),
            part: part.into(),
            place: place.numbers(),
            is_held: true,
        });
        let mut walk = Walk::default();
        let way = Way {
            by: Similarity::NONE,
            is_tool: false,
        };
        walk.add(history, way);
        let finder = Finder::new(&walk.leaves, &walk.dressings)?;
        let (faces, edges) = described(solid, |_, face| finder.names(solid, face))?;
        lost.extend(walk.lost.into_iter().map(|own| GraphTransfer {
            of: format!("{} of {part}", own.of),
            ..own
        }));
        parts.push(GraphPart {
            id: None,
            name: part.into(),
            part: None,
            body: None,
            features: walk.features,
            faces,
            edges,
        });
    }
    let unknown = [
        (
            IntentKind::Equations,
            "the steps were recorded with their sizes as numbers",
        ),
        (
            IntentKind::Requirements,
            "recorded steps do not say what the part is for",
        ),
    ];
    let missing =
        |(what, why)| GraphTransfer::recorded(what, name, Origin::Authored, Outcome::Missing, why);
    lost.extend(unknown.map(missing));
    Ok(FeatureGraph {
        name: name.into(),
        parameters: Vec::new(),
        parts,
        occurrences,
        mates: Vec::new(),
        requirements: Vec::new(),
        transfers: lost,
        outputs: Vec::new(),
    })
}

fn size(name: &str, own: impl Into<Quantity>) -> GraphSize {
    let (value, unit) = own.into().in_usual_unit();
    GraphSize {
        name: name.into(),
        value,
        unit,
        formula: None,
    }
}

fn length(name: &str, value: f64) -> GraphSize {
    size(name, Length::mm(value))
}

/// A step without anything but its kind
fn bare(kind: FeatureKind) -> GraphFeature {
    GraphFeature {
        id: None,
        name: String::new(),
        kind,
        origin: Origin::Authored.as_str(),
        needs: Vec::new(),
        on: Vec::new(),
        sizes: Vec::new(),
        place: None,
        sketch: None,
        note: None,
    }
}

impl Walk {
    /// Adds a step behind all those that it needs, and gives its name
    ///
    /// The number counts from the start of the history, so a step that comes later leaves the names
    /// of all others alone
    fn push(&mut self, own: GraphFeature) -> String {
        let name = format!("step{}", self.features.len() + 1);
        self.features.push(GraphFeature {
            name: name.clone(),
            ..own
        });
        name
    }

    fn add(&mut self, history: &History, way: Way) -> String {
        match history.step() {
            Step::Primitive(own) => match own.moved(way.by) {
                Some(own) => self.primitive(own, way.is_tool),
                None => self.out_of_reach(),
            },
            Step::Prism(own) => match own.moved(way.by) {
                Ok(own) => self.prism(&own, way.is_tool),
                Err(_) => self.out_of_reach(),
            },
            Step::Turned(own) => match own.moved(way.by) {
                Ok(own) => self.turned(&own, way.is_tool),
                Err(_) => self.out_of_reach(),
            },
            Step::Cut {
                base, tools, depth, ..
            } => {
                let mut needs = vec![self.add(base, way)];
                let taken = Way {
                    is_tool: !way.is_tool,
                    ..way
                };
                needs.extend(tools.iter().map(|own| self.add(own, taken)));
                let note = match depth {
                    CutDepth::Through => {
                        "the tools go through all of the part, however thick it gets"
                    }
                    CutDepth::Blind => "the tools keep their authored mouth and blind depth",
                    CutDepth::AsDrawn => "the tools go as deep as they were drawn",
                };
                self.push(GraphFeature {
                    needs,
                    note: Some(note.into()),
                    ..bare(FeatureKind::Cut)
                })
            }
            Step::Join(all) => self.gathered(all, FeatureKind::Join, way),
            Step::Common(all) => self.gathered(all, FeatureKind::Common, way),
            Step::Moved { of, by } => self.add(
                of,
                Way {
                    by: by.then(way.by),
                    ..way
                },
            ),
            Step::Finished {
                of, edges, finish, ..
            } => self.finished(of, edges, *finish, way),
            Step::Fixed { solid, why } => self.fixed(solid, *why, way),
        }
    }

    fn gathered(&mut self, all: &[History], kind: FeatureKind, way: Way) -> String {
        let needs = all.iter().map(|own| self.add(own, way)).collect();
        self.push(GraphFeature {
            needs,
            ..bare(kind)
        })
    }

    fn finished(&mut self, of: &History, edges: &[EdgeTrace], finish: Finish, way: Way) -> String {
        let needs = vec![self.add(of, way)];
        let scale = way.by.scale();
        let (kind, own, finish) = match finish {
            Finish::Round(radius) => {
                let radius = radius * scale;
                let own = length("radius", radius);
                (FeatureKind::Fillet, own, Finish::Round(radius))
            }
            Finish::Chamfer(size) => {
                let size = size * scale;
                let own = length("size", size);
                (FeatureKind::Chamfer, own, Finish::Chamfer(size))
            }
        };
        let name = self.push(GraphFeature {
            needs,
            sizes: vec![own],
            ..bare(kind)
        });
        self.dressings.push(Dressing {
            name: name.clone(),
            edges: edges.iter().map(|own| own.moved(way.by)).collect(),
            finish,
        });
        name
    }

    fn fixed(&mut self, solid: &Arc<Solid>, why: FixedReason, way: Way) -> String {
        let is_imported = why == FixedReason::Imported;
        let origin = if is_imported {
            Origin::Imported
        } else {
            Origin::Authored
        };
        let name = self.push(GraphFeature {
            origin: origin.as_str(),
            note: Some(why.to_string()),
            ..bare(if is_imported {
                FeatureKind::Imported
            } else {
                FeatureKind::Fixed
            })
        });
        self.lose(&name, origin, &why.to_string());
        let placed = if way.by == Similarity::NONE {
            Ok(solid.as_ref().clone())
        } else {
            solid.moved(way.by.map())
        };
        self.leaf(&name, placed, way.is_tool, true);
        name
    }

    /// A step that a move took too far away for its description
    fn out_of_reach(&mut self) -> String {
        let why = FixedReason::OutOfReach.to_string();
        let name = self.push(GraphFeature {
            note: Some(why.clone()),
            ..bare(FeatureKind::Fixed)
        });
        self.lose(&name, Origin::Authored, &why);
        name
    }

    fn lose(&mut self, name: &str, origin: Origin, why: &str) {
        for (what, outcome) in [
            (IntentKind::Features, Outcome::Fixed),
            (IntentKind::Sketches, Outcome::Missing),
        ] {
            let own = GraphTransfer::recorded(what, name, origin, outcome, why);
            self.lost.push(own);
        }
    }

    /// Keeps the surface of a step to find its faces again. One that the kernel cannot make a second
    /// time names no faces, and those stay without a name
    fn leaf(
        &mut self,
        name: &str,
        solid: Result<Solid, ShapeError>,
        is_tool: bool,
        is_numbered: bool,
    ) {
        let Ok(solid) = solid else { return };
        let solid = if is_numbered {
            solid
        } else {
            match solid.named(name) {
                Ok(named) => named,
                Err(_) => return,
            }
        };
        self.leaves.push(Leaf {
            name: name.into(),
            solid,
            is_tool,
            is_numbered,
        });
    }

    fn primitive(&mut self, own: Primitive, is_tool: bool) -> String {
        let (round, ring) = (RoundOptions::default(), RingOptions::default());
        let (kind, sizes, solid) = match own.kind {
            PrimitiveKind::Block { size } => (
                FeatureKind::Block,
                vec![
                    length("x", size.x),
                    length("y", size.y),
                    length("z", size.z),
                ],
                block(size, BoxPosition::Corner(ORIGIN)),
            ),
            PrimitiveKind::Cylinder { radius, height } => (
                FeatureKind::Cylinder,
                vec![length("radius", radius), length("height", height)],
                cylinder(radius, height, round),
            ),
            PrimitiveKind::Cone {
                bottom,
                top,
                height,
            } => (
                FeatureKind::Cone,
                vec![
                    length("bottom", bottom),
                    length("top", top),
                    length("height", height),
                ],
                cone(bottom, top, height, round),
            ),
            PrimitiveKind::Ball { radius } => (
                FeatureKind::Ball,
                vec![length("radius", radius)],
                sphere(radius, ring),
            ),
            PrimitiveKind::Ring { ring: wide, tube } => (
                FeatureKind::Ring,
                vec![length("ring", wide), length("tube", tube)],
                torus(wide, tube, ring),
            ),
        };
        let name = self.push(GraphFeature {
            sizes,
            place: Some(own.place.numbers()),
            ..bare(kind)
        });
        let placed = solid.and_then(|solid| {
            // before the move, as a name after it would not know the walls apart
            let named = solid.named(&name);
            named.unwrap_or(solid).moved(own.place.map())
        });
        if let Ok(solid) = placed {
            self.leaves.push(Leaf {
                name: name.clone(),
                solid,
                is_tool,
                is_numbered: false,
            });
        }
        name
    }

    fn sketch(&mut self, sketched: Option<GraphSketch>, own: GraphFeature) -> String {
        let is_lost = sketched.is_none();
        let name = self.push(GraphFeature {
            sketch: sketched,
            ..own
        });
        if is_lost {
            let why = FixedReason::Outline.to_string();
            let (what, outcome) = (IntentKind::Sketches, Outcome::Missing);
            let own = GraphTransfer::recorded(what, &name, Origin::Authored, outcome, &why);
            self.lost.push(own);
        }
        name
    }

    fn prism(&mut self, own: &Prism, is_tool: bool) -> String {
        let feature = GraphFeature {
            sizes: vec![length("height", own.height)],
            place: Some(Placement::onto(own.plane).numbers()),
            ..bare(FeatureKind::Prism)
        };
        let name = self.sketch(sketch_of(&own.drawing), feature);
        let sheet = own.drawing.as_ref().clone().on(own.plane);
        let solid = sheet.extrude(own.height, Tolerance::STANDARD);
        self.leaf(&name, solid, is_tool, false);
        name
    }

    fn turned(&mut self, own: &Turned, is_tool: bool) -> String {
        // on the plane where the axis is the y of the sketch, so that nothing else has to say it
        let Ok(own) = own.upright() else {
            return self.out_of_reach();
        };
        let feature = GraphFeature {
            sizes: vec![size("angle", Angle::degrees(own.degrees))],
            place: Some(Placement::onto(own.plane).numbers()),
            note: Some("turns around y of its sketch".into()),
            ..bare(FeatureKind::Turned)
        };
        let name = self.sketch(sketch_of(&own.drawing), feature);
        let sheet = own.drawing.as_ref().clone().on(own.plane);
        let solid = sheet.revolve(own.axis, own.degrees, Tolerance::STANDARD);
        self.leaf(&name, solid, is_tool, false);
        name
    }
}

fn pair(at: V2) -> [f64; 2] {
    [at.x, at.y]
}

fn element_name(row: usize) -> String {
    format!("e{row}")
}

/// A drawing with the rules that it shows. None where it has too many lines for that
fn sketch_of(drawing: &feruscad_kernel::Drawing) -> Option<GraphSketch> {
    let sketched = Sketched::of(drawing).ok()?;
    Some(GraphSketch {
        id: None,
        elements: elements(&sketched),
        constraints: sketched.rules.iter().map(constraint_of).collect(),
        freedom: sketched.freedom,
    })
}

pub(super) fn elements(sketched: &Sketched) -> Vec<GraphElement> {
    let elements = sketched.elements.iter().enumerate().map(|(row, own)| {
        let name = element_name(row);
        match &own.element {
            Element::Line { from, to } => GraphElement::Line {
                name,
                from: pair(*from),
                to: pair(*to),
            },
            Element::Circle { center, radius } => GraphElement::Circle {
                name,
                center: pair(*center),
                radius: *radius,
            },
            Element::Arc {
                center,
                radius,
                from,
                to,
            } => GraphElement::Arc {
                name,
                center: pair(*center),
                radius: *radius,
                from: from.to_degrees(),
                to: to.to_degrees(),
            },
            Element::Spline(own) => GraphElement::Spline {
                name,
                degree: own.degree,
                poles: own.poles.iter().map(|(p, w)| [p.x, p.y, *w]).collect(),
            },
        }
    });
    elements.collect()
}

fn spot_name((row, spot): (usize, Spot)) -> String {
    let spot = match spot {
        Spot::Start => "start",
        Spot::End => "end",
        Spot::Middle => "middle",
    };
    format!("{}.{spot}", element_name(row))
}

fn subject_name(own: Subject) -> String {
    match own {
        Subject::Origin => "origin".into(),
        Subject::On(row, spot) => spot_name((row, spot)),
    }
}

fn axis_name(axis: SketchAxis) -> String {
    match axis {
        SketchAxis::X => "x".into(),
        SketchAxis::Y => "y".into(),
    }
}

fn constraint_of(own: &Ruled) -> GraphConstraint {
    let (of, sizes) = parts_of(own.rule);
    GraphConstraint {
        kind: own.rule.kind(),
        origin: own.origin.as_str(),
        of,
        sizes,
    }
}

/// What a rule is about, and its size if it has one
fn parts_of(rule: Rule) -> (Vec<String>, Vec<GraphSize>) {
    let plain = |of: Vec<String>| (of, Vec::new());
    let sized = |of: Vec<String>, own: GraphSize| (of, vec![own]);
    match rule {
        Rule::Coincident(a, b) => plain(vec![subject_name(a), subject_name(b)]),
        Rule::Tangent { first, second, .. } => plain(vec![spot_name(first), spot_name(second)]),
        Rule::Horizontal(i) => plain(vec![element_name(i)]),
        Rule::Vertical(i) => plain(vec![element_name(i)]),
        Rule::Equal(a, b) => plain(vec![element_name(a), element_name(b)]),
        Rule::AroundOrigin([a, b]) => plain(vec![spot_name(a), spot_name(b), "origin".into()]),
        Rule::AcrossAxis([a, b], axis) => plain(vec![spot_name(a), spot_name(b), axis_name(axis)]),
        Rule::OnAxis(own, axis) => plain(vec![spot_name(own), axis_name(axis)]),
        Rule::Block(i) => plain(vec![element_name(i)]),
        Rule::DistanceX(a, b, own) => sized(
            vec![subject_name(a), subject_name(b)],
            length("distance", own),
        ),
        Rule::DistanceY(a, b, own) => sized(
            vec![subject_name(a), subject_name(b)],
            length("distance", own),
        ),
        Rule::Length(i, own) => sized(vec![element_name(i)], length("length", own)),
        Rule::Angle(i, own) => sized(
            vec![element_name(i)],
            size("angle", Angle::degrees(own.to_degrees())),
        ),
        Rule::Radius(i, own) => sized(vec![element_name(i)], length("radius", own)),
        Rule::Diameter(i, own) => sized(vec![element_name(i)], length("diameter", own)),
    }
}
