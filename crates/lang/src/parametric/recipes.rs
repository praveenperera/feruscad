//! Solids that no chain of classic features says, as one nested recipe
use super::freeform_topo::{cells, each, far, frame, long, number, on, or_usual, turn, twist, way};
use super::{Formula, Key, Kind, Node, Resolved, Value, key, sketch::is_zero, solid::FeatureNames};
use crate::host::{List, Registry};
use feruscad::{
    Drawing, ExtrudeOptions, Fault, FaultCode, GearDrive, Length, Plane, PlanetaryGears, Point3,
    Solid, StepDrive, Wire,
};
use feruscad_files::parametric::freeform_topo::{
    Closing, Curve, FixedTriangles, FrameBar, PathFrame, PathTwist, Spot, SurfaceSide, Wiring,
};
use feruscad_files::parametric::solid_op::{
    EdgeChoice, EdgeRounds, GearHand, RadiusStop, Shaping, Slope, ToothPlane,
};
use feruscad_files::parametric::terms::{
    Area, Count, Distance, Edges, Face, Head, Inner, Layout, Motion, Number, Outline, Planned,
    Point, Positive, Recipe, Seed, Turn, Way,
};
use feruscad_files::parametric::{
    Boolean, EdgeFinish, MAX_NESTED_SOLIDS, PlannedArea, PlannedDirection, PlannedPart,
    PlannedPlane, PlannedSolid, PlannedSolidEdit, PlannedUndercut, PlannedWorm, SolidEdit, SolidOp,
    SolidRecipe, WormMember,
};

/// The most cuts or joins in a row that keep a step each
const LONG_RUN: usize = 16;
const MOST_STEPS: usize = 1024;

// The ordinary drive constructors return mechanisms, not solids. Only group
// them when explicitly requested. Never replace an assembly by a single part.
pub(crate) fn register(all: &mut Registry) {
    super::printer::register(all);
    all.alias("grown_by", "minkowski");
    all.alias("rack", "gear_drive");
    all.alias("fillet_varying", "varying_fillet");
    all.alias("chamfer_from", "uneven_chamfer");
    all.alias("without_faces", "remove_faces");
    all.function(
        "solid",
        "The gear and its rack in mesh.",
        ["drive"],
        |d: GearDrive| Solid::join_all(&[d.first, d.second.moved(d.place)?]),
    );
    all.function(
        "solid",
        "The crank and wheel in place.",
        ["drive"],
        |d: StepDrive| Solid::join_all(&[d.crank, d.wheel.moved(d.place)?]),
    );
    all.function(
        "solid",
        "The whole train in place.",
        ["gears"],
        |g: PlanetaryGears| {
            let mut parts = vec![g.sun.solid().clone()];
            for place in g.planet_places {
                parts.push(g.planet.solid().moved(place)?);
            }
            parts.push(g.ring.solid().moved(g.ring_place)?);
            Solid::join_all(&parts)
        },
    );
    all.function(
        "rounded_pipe",
        "Sweep a profile around rounded corners.",
        ["profile", "points", "!bend"],
        |profile: Drawing, points: List<Point3>, bend: Length| {
            profile.sweep(&Wire::bent(&points.0, bend)?, &Default::default())
        },
    );
    all.function(
        "split",
        "Keep one half of a solid.",
        ["solid", "plane", "!positive"],
        |solid: Solid, plane: Plane, positive: bool| {
            let halves = solid.halved(plane)?;
            (if positive { halves.front } else { halves.back })
                .ok_or_else(|| Fault::new(FaultCode::BadCount, "split", "empty half"))
        },
    );
}

impl Node {
    /// The sizes of the pair behind a `drive` of worm gears
    fn worm(&self) -> Option<PlannedWorm> {
        let spec = self.arg(0)?;
        if self.call() != "drive" || spec.call() != "worm_gears" || spec.extra(15) {
            return None;
        }
        let size = |slot| spec.arg(slot)?.length();
        let hole = |slot| or_usual(spec.arg(slot), |own| long(own).map(Some), || None);
        let usual = PlannedWorm::new(
            spec.arg(0)?.scalar()?,
            size(1)?,
            size(2)?,
            [size(3)?, size(4)?, size(5)?],
        );
        Some(PlannedWorm {
            starts: or_usual(spec.arg(6), |own| own.scalar().map(Count), || usual.starts)?,
            hand: match spec.arg(7).map(Node::call) {
                None => usual.hand,
                Some("Right") => GearHand::Right,
                Some("Left") => GearHand::Left,
                Some(_) => return None,
            },
            worm_bore: hole(8)?,
            wheel_bore: hole(9)?,
            pressure_angle: or_usual(spec.arg(10), turn, || usual.pressure_angle)?,
            measured: match spec.arg(11).map(Node::call) {
                None => usual.measured,
                Some("Normal") => ToothPlane::Normal,
                Some("Transverse") => ToothPlane::Transverse,
                Some(_) => return None,
            },
            clearance: or_usual(spec.arg(12), number, || usual.clearance)?,
            undercut: match spec.arg(13).map(Node::call) {
                None => usual.undercut,
                Some("Refused") => PlannedUndercut::Refused,
                Some("Allowed") => PlannedUndercut::Allowed,
                Some(_) => return None,
            },
            throated: or_usual(spec.arg(14), Node::truth, || usual.throated)?,
            ..usual
        })
    }

    fn worm_member(&self) -> Option<PlannedSolid> {
        let (pair, member) = match self.call() {
            "first" => (self, WormMember::Wheel),
            "second" => (self, WormMember::Worm),
            "moved" if !self.extra(2) => {
                let (worm, place) = (self.arg(0)?, self.arg(1)?);
                if worm.call() != "second"
                    || place.call() != "place"
                    || worm.arg(0)?.site() != place.arg(0)?.site()
                {
                    return None;
                }
                (worm, WormMember::MeshedWorm)
            }
            _ => return None,
        };
        Some(SolidOp::Worm {
            spec: Box::new(pair.arg(0)?.worm()?),
            member,
        })
    }

    /// Gears and racks that stand together as one solid
    fn whole_drive(&self) -> Option<PlannedSolid> {
        let count = |i| self.arg(i)?.scalar().map(Count);
        let size = |i| long(self.arg(i)?);
        Some(match self.call() {
            "step_drive" if !self.extra(4) => {
                let gap = self.arg(3)?.length()? - Formula::mm(0.2);
                is_zero(&gap).then_some(SolidOp::StepDrive {
                    steps: count(0)?,
                    distance: size(1)?,
                    pin: size(2)?,
                })?
            }
            "planetary_gears" => {
                let group = self.grouped_train()?;
                SolidOp::PlanetaryDrive {
                    sun: Count(group.train.sun_teeth),
                    planet: Count(group.train.planet_teeth),
                    planets: Count(group.train.planets),
                    module: Positive(group.tooth.module),
                    thickness: Positive(group.thickness),
                    backlash: Positive(group.tooth.backlash),
                }
            }
            "rack" | "gear_drive" => {
                let gear = self.arg(0)?;
                let module = gear.arg(1)?.length()?;
                let rim = self.arg(2)?.length()? - module.clone() * 2.;
                if gear.call() != "gear" || gear.extra(4) || !is_zero(&rim) {
                    return None;
                }
                SolidOp::RackDrive {
                    teeth: Count(gear.arg(0)?.scalar()?),
                    rack: count(1)?,
                    module: Positive(module),
                    thickness: long(gear.arg(3)?)?,
                    backlash: long(gear.arg(2)?)?,
                }
            }
            _ => return None,
        })
    }

    fn flat_normal(&self) -> Option<PlannedDirection> {
        let flat = self.arg(0)?;
        let faces = flat.arg(0)?;
        if self.call() != "facing"
            || self.extra(2)
            || flat.call() != "flat"
            || flat.extra(1)
            || faces.call() != "faces"
            || faces.extra(0)
        {
            return None;
        }
        self.arg(1)?.direction()
    }

    fn found_edges(&self) -> Option<EdgeChoice<Planned>> {
        if self.arg(0)?.call() != "edges" || self.arg(0)?.extra(0) {
            return None;
        }
        let point = |i| self.arg(i)?.coords().map(Point);
        match self.call() {
            "at" if !self.extra(2) => {
                return Some(EdgeChoice::At { place: point(1)? });
            }
            "within" if !self.extra(3) => {
                return Some(EdgeChoice::Within {
                    a: point(1)?,
                    b: point(2)?,
                });
            }
            "beside" if !self.extra(2) => {}
            _ => return None,
        }
        let face = self.arg(1)?;
        if face.arg(0)?.call() != "faces" || face.arg(0)?.extra(0) {
            return None;
        }
        Some(match face.call() {
            "flat" if !face.extra(1) => EdgeChoice::BesideFlat {},
            "facing" if !face.extra(2) => EdgeChoice::BesideFacing {
                way: way(face.arg(1)?)?,
            },
            _ => return None,
        })
    }

    /// The drawing in this argument on the plane in another one
    fn area(&self, drawing: usize, plane: usize) -> Option<Area<Planned>> {
        Some(Area(PlannedArea {
            on: or_usual(self.arg(plane), Node::plane, PlannedPlane::xy)?,
            drawing: self.arg(drawing)?.outline()?,
        }))
    }

    /// A drill or a flat tool in a solid
    fn hole(&self) -> Option<PlannedSolidEdit> {
        let depth = |i| or_usual(self.arg(i), |own| long(own).map(Some), || None);
        Some(match self.call() {
            "drill" if !self.extra(6) => SolidEdit::Drill {
                mouth: Point(self.arg(1)?.coords()?),
                way: way(self.arg(2)?)?,
                radius: long(self.arg(3)?)?,
                depth: depth(4)?,
                head: Head(self.drill_head()?),
            },
            "punch" if !self.extra(4) => {
                self.arg(2)?;
                SolidEdit::Punch {
                    area: self.area(1, 2)?,
                    depth: depth(3)?,
                }
            }
            _ => return None,
        })
    }

    fn sweep(&self) -> Option<PlannedSolid> {
        let (path, frame, twist) = if self.call() == "rounded_pipe" {
            let corners = each(self.arg(1)?, |own| own.coords().map(Point))?;
            let radius = long(self.arg(2)?)?;
            let bent = Curve::Bent { corners, radius };
            let path = Wiring { pieces: vec![bent] };
            (path, PathFrame::Steady {}, PathTwist::None {})
        } else {
            let is_plain = |i, usual| self.arg(i).is_none_or(|own| own.call() == usual);
            if self.arg(3).is_some() || !is_plain(5, "Same") || !is_plain(6, "Solid") {
                return None;
            }
            (
                self.arg(1)?.wiring()?,
                or_usual(self.arg(2), frame, || PathFrame::Steady {})?,
                or_usual(self.arg(4), twist, || PathTwist::None {})?,
            )
        };
        Some(SolidOp::Sweep {
            outline: Outline(self.arg(0)?.outline()?),
            path,
            frame,
            twist,
        })
    }

    fn ridge(&self) -> Option<PlannedSolid> {
        let optional = |i| or_usual(self.arg(i), |own| long(own).map(Some), || None);
        Some(SolidOp::Ridge {
            radius: long(self.arg(0)?)?,
            pitch: long(self.arg(1)?)?,
            height: long(self.arg(2)?)?,
            depth: optional(3)?,
            half_width: optional(4)?,
            crest: or_usual(self.arg(5), far, || Distance(Formula::mm(0.)))?,
            is_left: match self.arg(6).map(Node::call) {
                None | Some("Right") => false,
                Some("Left") => true,
                Some(_) => return None,
            },
            is_inward: or_usual(self.arg(7), Node::truth, || false)?,
        })
    }

    fn shaped_extrusion(&self) -> Option<PlannedSolid> {
        let usual = ExtrudeOptions::default();
        Some(SolidOp::Extrude {
            area: self.area(0, 2)?,
            height: far(self.arg(1)?)?,
            shaping: Some(Shaping {
                twist: or_usual(self.arg(3), turn, || Turn(Formula::fixed(usual.twist)))?,
                end_scale: or_usual(self.arg(4), number, || {
                    Number(Formula::number(usual.end_scale))
                })?,
                eased: or_usual(self.arg(5), Node::truth, || usual.is_eased)?,
                taper: or_usual(self.arg(6), turn, || Turn(Formula::fixed(usual.taper)))?,
                back: or_usual(self.arg(7), far, || Distance(Formula::fixed(usual.back)))?,
            }),
        })
    }

    fn closed_surface(&self) -> Option<PlannedSolid> {
        let closing = match self.call() {
            "filled" if !self.extra(1) => Closing::Filled {},
            "down_to" if !self.extra(2) => Closing::DownTo {
                floor: on(self.arg(1)?)?,
            },
            "with_thickness" if !self.extra(3) => Closing::Wall {
                thickness: long(self.arg(1)?)?,
                side: match self.arg(2)?.call() {
                    "Front" => SurfaceSide::Front,
                    "Back" => SurfaceSide::Back,
                    "Middle" => SurfaceSide::Middle,
                    _ => return None,
                },
            },
            _ => return None,
        };
        Some(SolidOp::Surface {
            surface: self.arg(0)?.free_surface()?,
            closing,
        })
    }

    fn bar(&self) -> Option<FrameBar<Planned>> {
        if self.call() != "bar" || self.extra(3) {
            return None;
        }
        Some(FrameBar {
            from: self.arg(0)?.place()?,
            to: self.arg(1)?.place()?,
            radius: long(self.arg(2)?)?,
        })
    }

    /// The classic features that say this solid. A failed attempt takes no names
    fn stock(&self, names: &mut FeatureNames) -> Option<PlannedSolid> {
        let mut tried = names.clone();
        let stock = self.operand(key("stock"), &mut tried)?;
        *names = tried;
        Some(PlannedSolid::stock(stock))
    }

    /// The solid as classic features where they can say it, and otherwise as what the kernel does.
    /// `names` has those of the construction around it
    pub(super) fn solid_op(&self, depth: usize, names: &mut FeatureNames) -> Option<PlannedSolid> {
        let next = depth.checked_sub(1)?;
        let sub = |i, names: &mut FeatureNames| {
            let solid = self.arg(i)?.solid_op(next, names)?;
            Some(Inner::from(solid))
        };
        let edited = |edit, names: &mut FeatureNames| {
            let solid = self.arg(0)?.solid_op(next, names)?;
            Some(solid.edited(edit))
        };
        let boolean = |op, names: &mut FeatureNames| {
            Some(SolidOp::Boolean {
                base: sub(0, names)?,
                op,
                tools: vec![sub(1, names)?],
            })
        };
        Some(match self.call() {
            "solid" if !self.extra(1) && self.arg(0)?.call() == "bar" => {
                let FrameBar { from, to, radius } = self.arg(0)?.bar()?;
                SolidOp::Bar { from, to, radius }
            }
            "tapered_rectangle" => return self.arg(0)?.solid_op(depth, names),
            "extrude_shaped" if !self.extra(8) => self.shaped_extrusion()?,
            "filled" | "with_thickness" | "down_to" => self.closed_surface()?,
            "common" if !self.extra(2) => boolean(Boolean::Common, names)?,
            "fillet" | "round" | "chamfer"
                if !self.extra(3)
                    && let Some(edges) = self.arg(1)?.found_edges() =>
            {
                let edit = SolidEdit::Finish {
                    finish: match self.call() {
                        "chamfer" => EdgeFinish::Chamfer,
                        _ => EdgeFinish::Fillet,
                    },
                    edges,
                    size: far(self.arg(2)?)?,
                };
                edited(edit, names)?
            }
            _ if let Some(solid) = self.given_solid() => SolidOp::Imported { solid: Seed(solid) },
            _ if let Some(stock) = self.stock(names) => stock,
            _ if let Some((op, base, tools)) = self.listed_tools() => SolidOp::Boolean {
                base: base.solid_op(next, names)?.into(),
                op,
                tools: tools
                    .into_iter()
                    .map(|tool| Some(tool.solid_op(next, names)?.into()))
                    .collect::<Option<_>>()?,
            },
            _ if let Some(prism) = self.turned_prism() => PlannedSolid::stock(prism),
            _ if self.step().is_some() => SolidOp::Steps {
                recipe: Recipe(Box::new(self.recipe(next, names)?)),
            },
            "revolve" if !self.extra(4) => {
                let (on, [x, y], [along_x, along_y], angle) = self.revolve_frame()?;
                SolidOp::Revolve {
                    area: Area(PlannedArea {
                        on,
                        drawing: self.arg(0)?.outline()?,
                    }),
                    through: Spot {
                        x: Distance(x),
                        y: Distance(y),
                    },
                    along: Slope {
                        x: Number(along_x),
                        y: Number(along_y),
                    },
                    angle: Turn(angle),
                }
            }
            "extrude" if !self.extra(3) => SolidOp::Extrude {
                area: self.area(0, 2)?,
                height: far(self.arg(1)?)?,
                shaping: None,
            },
            "extrude_to" if !self.extra(4) => SolidOp::ExtrudeTo {
                area: self.area(0, 3)?,
                target: sub(1, names)?,
                into: far(self.arg(2)?)?,
            },
            "sweep" | "rounded_pipe" => self.sweep()?,
            "sweep_between" => self.station_sweep()?,
            "thread_ridge" if !self.extra(8) => self.ridge()?,
            "grown_by" | "minkowski" if !self.extra(2) => SolidOp::Minkowski {
                base: sub(0, names)?,
                tool: sub(1, names)?,
            },
            "roof" if !self.extra(2) => SolidOp::Roof {
                outline: Outline(self.arg(0)?.outline()?),
                angle: turn(self.arg(1)?)?,
            },
            "frame" if !self.extra(4) => SolidOp::Frame {
                bars: each(self.arg(0)?, Node::bar)?,
                ball: or_usual(self.arg(1), |own| long(own).map(Some), || None)?,
                trim: match self.arg(2) {
                    Some(_) => Some(sub(2, names)?),
                    None => None,
                },
                several: match self.arg(3).map(Node::call) {
                    None | Some("One") => false,
                    Some("Several") => true,
                    Some(_) => return None,
                },
            },
            "to_solid" => SolidOp::Implicit {
                shape: self.arg(0)?.implicit_graph()?,
                sampling: cells(self.arg(1))?,
            },
            "voxel_repaired" => SolidOp::RepairedTriangles {
                triangles: FixedTriangles::new(self.arg(0)?.scanned_triangles()?),
                sampling: cells(self.arg(1))?,
                leave_out_thin: match self.arg(2).map(Node::call) {
                    None | Some("Refuse") => false,
                    Some("LeaveOut") => true,
                    Some(_) => return None,
                },
            },
            "solid" if !self.extra(1) => self.arg(0)?.whole_drive()?,
            "shell" if !self.extra(3) => {
                let normal = self.arg(1)?.flat_normal().or_else(|| self.open_end())?;
                let edit = SolidEdit::OpenShell {
                    normal: Way(normal),
                    wall: long(self.arg(2)?)?,
                };
                edited(edit, names)?
            }
            "blend" if !self.extra(5) => {
                let faces = self.arg(3)?;
                if faces.call() != "find_faces"
                    || faces.arg(0)?.site() != self.arg(1)?.site()
                    || faces.extra(2)
                {
                    return None;
                }
                SolidOp::Blend {
                    base: sub(0, names)?,
                    tool: sub(1, names)?,
                    normal: Way(faces.arg(1)?.flat_normal()?),
                    radius: long(self.arg(2)?)?,
                    cell: long(self.arg(4)?)?,
                }
            }
            "drill" | "punch" => edited(self.hole()?, names)?,
            _ if let Some(worm) = self.worm_member() => worm,
            "moved" if !self.extra(2) => {
                let by = Motion(self.arg(1)?.motion()?);
                edited(SolidEdit::Move { by }, names)?
            }
            "join" if self.arg(1)?.call() == "pattern" => {
                let pattern = self.arg(1)?;
                let Kind::Layout(layout) = &pattern.arg(1)?.kind else {
                    return None;
                };
                SolidOp::Pattern {
                    base: sub(0, names)?,
                    seed: pattern.arg(0)?.solid_op(next, names)?.into(),
                    layout: Layout((**layout).clone()),
                }
            }
            "join" | "cut" if !self.extra(2) => {
                let op = match self.call() {
                    "join" => Boolean::Join,
                    _ => Boolean::Cut,
                };
                let Some((base, tools)) = self.long_run() else {
                    return boolean(op, names);
                };
                SolidOp::Boolean {
                    base: base.solid_op(next, names)?.into(),
                    op,
                    tools: vec![tools.stock(names)?.into()],
                }
            }
            _ => return None,
        })
    }

    /// The solid under many cuts or joins in a row, and all of their tools as one. Each one on its
    /// own would nest deeper than a recipe can
    fn long_run(&self) -> Option<(&Node, Value)> {
        let mut base = self;
        let mut tools = vec![];
        while base.call() == self.call() && !base.extra(2) {
            let tool = base.argument(1)?;
            if tool.value.call() == "pattern" {
                break;
            }
            tools.push(tool.clone());
            base = base.arg(0)?;
        }
        if tools.len() <= LONG_RUN {
            return None;
        }
        let joined = tools.into_iter().rev().reduce(|all, tool| {
            let written = tool.written;
            let joined = Kind::Call("join", vec![Some(all), Some(tool)]);
            Resolved {
                written,
                value: Node::synthetic(written, joined).into(),
            }
        })?;
        Some((base, joined.value))
    }

    /// The solid that a named step changes
    fn step_base(&self) -> Option<&Node> {
        match self.call() {
            "split" | "split_front" | "split_back" | "fillet_each" | "fillet_varying"
            | "varying_fillet" | "chamfer_from" | "uneven_chamfer" | "without_faces"
            | "remove_faces" | "move_feature" | "resize_feature" | "change_edge" => self.arg(0),
            _ => self.detail_base(),
        }
    }

    /// The change that a recipe keeps as a step of its own, and the label of its new faces
    fn step(&self) -> Option<(Option<Key>, &Node)> {
        if self.call() != "with_new_faces_named" {
            return self.step_base().map(|_| (None, self));
        }
        let op = self.arg(0)?;
        let is_same = op.step_base()?.site() == self.arg(2)?.site();
        is_same.then_some((Some(self.arg(1)?.key()?), op))
    }

    fn solid_edit(
        &self,
        past: &[(&Node, Key)],
        depth: usize,
        names: &mut FeatureNames,
    ) -> Option<PlannedSolidEdit> {
        let size = |i| long(self.arg(i)?);
        let edges = |own: &Node| own.edge_filters().map(Edges);
        // a face of another feature is not there to choose
        let faces = || {
            let (_, first) = past.first()?;
            let found = self.selected_faces(first)?;
            let is_known = |name: &str| past.iter().any(|(_, own)| own.as_str() == name);
            let has_all = found.iter().all(|own| is_known(own.feature_name()));
            has_all.then_some(found)
        };
        Some(match self.call() {
            "split" | "split_front" | "split_back" => SolidEdit::Split {
                plane: on(self.arg(1)?)?,
                positive: match self.call() {
                    "split" => self.arg(2)?.truth()?,
                    name => name == "split_front",
                },
            },
            "fillet_each" => SolidEdit::FilletEach {
                rounds: each(self.arg(1)?, |own| {
                    (own.call() == "round_of").then_some(())?;
                    Some(EdgeRounds {
                        edges: edges(own.arg(0)?)?,
                        radius: long(own.arg(1)?)?,
                    })
                })?,
            },
            "fillet_varying" | "varying_fillet" => SolidEdit::VaryingFillet {
                edges: edges(self.arg(1)?)?,
                stops: each(self.arg(2)?, |own| {
                    (own.call() == "radius_at").then_some(())?;
                    Some(RadiusStop {
                        share: number(own.arg(0)?)?,
                        radius: long(own.arg(1)?)?,
                    })
                })?,
            },
            "chamfer_from" | "uneven_chamfer" => {
                let far = self.arg(4)?;
                (far.call() == "Far").then_some(())?;
                SolidEdit::UnevenChamfer {
                    edges: edges(self.arg(1)?)?,
                    reference: Face(faces()?.pop()?),
                    on: size(3)?,
                    across: long(far.arg(0)?)?,
                }
            }
            "without_faces" | "remove_faces" => SolidEdit::RemoveFaces {
                faces: faces()?.into_iter().map(Face).collect(),
            },
            "move_feature" | "resize_feature" | "change_edge" => self.feature_edit()?,
            _ => SolidEdit::Detail {
                detail: self.detail(past, depth, names)?,
            },
        })
    }

    /// The solid with each named change of it. `names` has those of the construction around it
    fn recipe(&self, depth: usize, names: &mut FeatureNames) -> Option<SolidRecipe> {
        let mut base = self;
        let mut steps = vec![];
        while let Some((label, op)) = base.step() {
            if steps.len() == MOST_STEPS {
                return None;
            }
            steps.push((label, op, base));
            base = op.step_base()?;
        }
        // an authored label goes before the generated names of the solid below it, as all faces of a
        // part share one set of names
        for (label, ..) in &steps {
            if let Some(label) = label {
                names.reserve(label.clone())?;
            }
        }
        let (name, source) = names.identify(base, key("base"))?;
        let mut recipe = SolidRecipe::of(name.clone(), source.solid_op(depth, names)?);
        let mut past = vec![(base, name)];
        for (label, op, made) in steps.into_iter().rev() {
            let edit = op.solid_edit(&past, depth, names)?;
            let name = match label {
                Some(label) => label,
                None => {
                    let usual = key(&format!("step_{}", recipe.then.len() + 1));
                    names.identify(op, usual)?.0
                }
            };
            past.push((made, name.clone()));
            recipe.then.push((name, edit));
        }
        Some(recipe)
    }

    /// The recipe of a whole body
    pub(super) fn whole_recipe(&self) -> Option<SolidRecipe> {
        let mut base = self;
        while let Some((_, op)) = base.step() {
            base = op.step_base()?;
        }
        let recipe = self.recipe(MAX_NESTED_SOLIDS, &mut FeatureNames::new(base)?)?;
        (!recipe.has_imported_tool()).then_some(recipe)
    }

    /// A part with one body in the first vocabulary that can say it
    pub(super) fn part_body(&self, name: &Key) -> Option<PlannedPart> {
        if let Some(body) = self.body(name.clone()) {
            return Some(PlannedPart::from_body(name.clone(), body));
        }
        let recipe = (name.clone(), self.whole_recipe()?);
        PlannedPart::from_recipes(name.clone(), vec![recipe]).ok()
    }
}
