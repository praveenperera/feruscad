use super::{Kind, Node, Resolved, Value, key, solid::FeatureNames};
use feruscad_files::parametric::{
    Boolean, Formula, Key, MAX_SURFACE_DEPTH, PlannedPart, PlannedPlane, PlannedSection,
    PlannedSurface, SurfaceEdges, SurfaceEnd, SurfaceFinish, SurfaceSide, SurfaceSolid,
    TrainMember, Wave2EBody, WireSection, WormMember,
};

/// The most cuts or joins in a row that keep a step each
const LONG_RUN: usize = 16;

fn end(node: Option<&Node>) -> Option<SurfaceEnd> {
    Some(match node {
        None => SurfaceEnd::Free,
        Some(e) => match e.call() {
            "Free" => SurfaceEnd::Free,
            "Leaning" => SurfaceEnd::Leaning(e.arg(0)?.scalar()?),
            "Point" => SurfaceEnd::Point(e.arg(0)?.coords()?),
            "Round" => SurfaceEnd::Round(e.arg(0)?.coords()?),
            _ => return None,
        },
    })
}
impl Node {
    fn worm(&self, member: WormMember) -> Option<SurfaceSolid> {
        let spec = self.arg(0)?;
        if self.call() != "drive"
            || spec.call() != "worm_gears"
            || spec.arg(11)?.call() != "Transverse"
            || spec.extra(12)
            || (6..11).any(|i| spec.arg(i).is_some())
        {
            return None;
        }
        Some(SurfaceSolid::Worm {
            member,
            teeth: spec.arg(0)?.scalar()?,
            module: spec.arg(1)?.length()?,
            backlash: spec.arg(2)?.length()?,
            diameter: spec.arg(3)?.length()?,
            length: spec.arg(4)?.length()?,
            thickness: spec.arg(5)?.length()?,
        })
    }

    fn flat_normal(&self) -> Option<feruscad_files::parametric::PlannedDirection> {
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

    pub(super) fn wire_section(&self) -> Option<WireSection<[Formula; 3]>> {
        if self.extra(1) {
            return None;
        }
        let points = self
            .arg(0)?
            .items()?
            .iter()
            .map(|p| {
                if matches!(p.call(), "start" | "end") && p.arg(0)?.call() == "wire_through" {
                    let values = p.arg(0)?.arg(0)?.items()?;
                    return if p.call() == "start" {
                        values.first()
                    } else {
                        values.last()
                    }?
                    .coords();
                }
                p.coords()
            })
            .collect::<Option<_>>()?;
        match self.call() {
            "wire" => Some(WireSection::Lines(points)),
            "wire_through" => Some(WireSection::Through(points)),
            _ => None,
        }
    }

    fn surface(&self) -> Option<PlannedSurface> {
        match self.call() {
            "loft" if !self.extra(3) => {
                let sections = self
                    .arg(0)?
                    .items()?
                    .iter()
                    .map(|w| {
                        if w.call() != "on" || w.extra(2) {
                            return None;
                        }
                        Some(PlannedSection {
                            on: w.arg(1)?.plane()?,
                            sketch: w.arg(0)?.profile_sketch()?,
                        })
                    })
                    .collect::<Option<_>>()?;
                Some(PlannedSurface::Loft {
                    sections,
                    ends: Box::new([end(self.arg(1))?, end(self.arg(2))?]),
                })
            }
            "surface_through" if self.arg(1)?.call() == "Ring" && !self.extra(2) => {
                let rows = self
                    .arg(0)?
                    .items()?
                    .iter()
                    .map(|r| r.items()?.iter().map(|p| p.coords()).collect::<Option<_>>())
                    .collect::<Option<_>>()?;
                Some(PlannedSurface::Rings(rows))
            }
            _ => None,
        }
    }

    fn surface_edges(
        &self,
    ) -> Option<SurfaceEdges<feruscad_files::parametric::PlannedDirection, [Formula; 3]>> {
        if self.arg(0)?.call() != "edges" || self.arg(0)?.extra(0) || self.extra(2) {
            return None;
        }
        if self.call() == "at" {
            return Some(SurfaceEdges::At(self.arg(1)?.coords()?));
        }
        let face = self.arg(1)?;
        if self.call() != "beside" || face.arg(0)?.call() != "faces" || face.arg(0)?.extra(0) {
            return None;
        }
        match face.call() {
            "flat" if !face.extra(1) => Some(SurfaceEdges::Flat),
            "facing" if !face.extra(2) => Some(SurfaceEdges::Facing(face.arg(1)?.direction()?)),
            _ => None,
        }
    }

    pub(super) fn surface_expr(
        &self,
        depth: usize,
        names: &mut FeatureNames,
    ) -> Option<SurfaceSolid> {
        let next = depth.checked_sub(1)?;
        let sub =
            |i, names: &mut FeatureNames| Some(Box::new(self.arg(i)?.surface_expr(next, names)?));
        Some(match self.call() {
            "solid" if !self.extra(1) && self.arg(0)?.call() == "bar" => {
                let bar = self.arg(0)?;
                if bar.extra(3) {
                    return None;
                }
                SurfaceSolid::Bar {
                    from: bar.arg(0)?.coords()?,
                    to: bar.arg(1)?.coords()?,
                    radius: bar.arg(2)?.length()?,
                }
            }
            "solid"
                if !self.extra(1) && matches!(self.arg(0)?.call(), "sun" | "planet" | "ring") =>
            {
                let gear = self.arg(0)?;
                let member = match gear.call() {
                    "sun" => TrainMember::Sun,
                    "planet" => TrainMember::Planet,
                    _ => TrainMember::Ring,
                };
                SurfaceSolid::Gear {
                    member,
                    train: gear.arg(0)?.planned_train()?,
                }
            }
            "tapered_rectangle" => return self.arg(0)?.surface_expr(depth, names),
            "extrude_shaped" if !self.extra_except(4, 6) => {
                let on = match self.arg(2) {
                    Some(p) => p.plane()?,
                    None => PlannedPlane::xy(),
                };
                let section = PlannedSection {
                    on,
                    sketch: self.arg(0)?.profile_sketch()?,
                };
                let twist = match self.arg(3) {
                    Some(a) => a.scalar()?,
                    None => Formula::degrees(0.),
                };
                SurfaceSolid::ShapedExtrude {
                    section,
                    height: self.arg(1)?.length()?,
                    twist,
                    taper: match self.arg(6) {
                        Some(a) => a.scalar()?,
                        None => Formula::degrees(0.),
                    },
                }
            }
            "filled"
                if !self.extra(1)
                    && let Some(surface) = self.arg(0).and_then(Node::surface) =>
            {
                SurfaceSolid::Surface {
                    surface,
                    wall: None,
                }
            }
            "with_thickness" if !self.extra(3) => {
                let side = match self.arg(2)?.call() {
                    "Back" => SurfaceSide::Back,
                    "Front" => SurfaceSide::Front,
                    "Middle" => SurfaceSide::Middle,
                    _ => return None,
                };
                SurfaceSolid::Surface {
                    surface: self.arg(0)?.surface()?,
                    wall: Some((self.arg(1)?.length()?, side)),
                }
            }
            "common" if !self.extra(2) => SurfaceSolid::Boolean {
                base: sub(0, names)?,
                op: Boolean::Common,
                tool: sub(1, names)?,
            },
            "fillet" | "chamfer"
                if !self.extra(3)
                    && let Some(edges) = self.arg(1)?.surface_edges() =>
            {
                SurfaceSolid::Finish {
                    base: sub(0, names)?,
                    finish: if self.call() == "fillet" {
                        SurfaceFinish::Fillet
                    } else {
                        SurfaceFinish::Chamfer
                    },
                    edges,
                    size: self.arg(2)?.length()?,
                }
            }
            _ if let Some(stock) = self.operand(key("stock"), names) => {
                SurfaceSolid::Stock(Box::new(stock))
            }
            _ if let Some(curved) = self.curved_solid(next, names) => {
                SurfaceSolid::Curved(Box::new(curved))
            }
            _ if let Some(prism) = self.turned_prism() => SurfaceSolid::Stock(Box::new(prism)),
            "split_front" | "split_back" => SurfaceSolid::Split {
                base: sub(0, names)?,
                plane: self.arg(1)?.plane()?,
                positive: self.call() == "split_front",
            },
            "shell" if !self.extra(3) => SurfaceSolid::OpenShell {
                base: sub(0, names)?,
                normal: self.arg(1)?.flat_normal().or_else(|| self.open_end())?,
                wall: self.arg(2)?.length()?,
            },
            "blend" if !self.extra(5) => {
                let faces = self.arg(3)?;
                if faces.call() != "find_faces"
                    || faces.arg(0)?.site() != self.arg(1)?.site()
                    || faces.extra(2)
                {
                    return None;
                }
                SurfaceSolid::Blend {
                    base: sub(0, names)?,
                    tool: sub(1, names)?,
                    normal: faces.arg(1)?.flat_normal()?,
                    radius: self.arg(2)?.length()?,
                    cell: self.arg(4)?.length()?,
                }
            }
            _ if let Some(own) = self.drawn_solid(|names| sub(0, names), names) => {
                SurfaceSolid::Drawn(Box::new(own))
            }
            "extrude_to" if !self.extra(4) => SurfaceSolid::ExtrudeTo {
                section: Box::new(PlannedSection {
                    on: self.arg(3)?.plane()?,
                    sketch: self.arg(0)?.profile_sketch()?,
                }),
                target: sub(1, names)?,
                into: self.arg(2)?.length()?,
            },
            "sweep"
                if !self.extra(5)
                    && self.arg(3).is_none()
                    && self.arg(2)?.call() == "Upright"
                    && self.arg(4)?.call() == "EvenStops" =>
            {
                let wire = self.arg(1)?;
                let path = if wire.call() == "joined_wires" {
                    wire.arg(0)?
                        .items()?
                        .iter()
                        .map(|w| w.wire_section())
                        .collect::<Option<_>>()?
                } else {
                    vec![wire.wire_section()?]
                };
                let stops = self
                    .arg(4)?
                    .arg(0)?
                    .items()?
                    .iter()
                    .map(|n| {
                        if n.call() != "twist_at" {
                            return None;
                        }
                        Some([n.arg(0)?.scalar()?, n.arg(1)?.scalar()?])
                    })
                    .collect::<Option<_>>()?;
                SurfaceSolid::Sweep {
                    section: Box::new(PlannedSection {
                        on: PlannedPlane::xy(),
                        sketch: self.arg(0)?.profile_sketch()?,
                    }),
                    path,
                    upright: self.arg(2)?.arg(0)?.direction()?,
                    stops,
                }
            }
            "first" => self.arg(0)?.worm(WormMember::Wheel)?,
            "moved"
                if self.arg(0)?.call() == "second"
                    && self.arg(1)?.call() == "place"
                    && self.arg(0)?.arg(0)?.site() == self.arg(1)?.arg(0)?.site() =>
            {
                self.arg(0)?.arg(0)?.worm(WormMember::MeshedWorm)?
            }
            "moved" if !self.extra(2) => SurfaceSolid::Moved {
                base: sub(0, names)?,
                by: self.arg(1)?.motion()?,
            },
            "join" if self.arg(1)?.call() == "pattern" => {
                let pattern = self.arg(1)?;
                let Kind::Layout(layout) = &pattern.arg(1)?.kind else {
                    return None;
                };
                SurfaceSolid::Pattern {
                    base: sub(0, names)?,
                    seed: Box::new(pattern.arg(0)?.surface_expr(next, names)?),
                    layout: Box::new((**layout).clone()),
                }
            }
            "join" | "cut" if !self.extra(2) => {
                let op = match self.call() {
                    "join" => Boolean::Join,
                    _ => Boolean::Cut,
                };
                if let Some((base, tools)) = self.long_run() {
                    return Some(SurfaceSolid::Boolean {
                        base: Box::new(base.surface_expr(next, names)?),
                        op,
                        tool: Box::new(SurfaceSolid::Stock(Box::new(
                            tools.operand(key("stock"), names)?,
                        ))),
                    });
                }
                SurfaceSolid::Boolean {
                    base: sub(0, names)?,
                    op,
                    tool: sub(1, names)?,
                }
            }
            "drill" if !self.extra(5) => SurfaceSolid::Drill {
                base: sub(0, names)?,
                at: self.arg(1)?.coords()?,
                way: self.arg(2)?.direction()?,
                radius: self.arg(3)?.length()?,
                depth: match self.arg(4) {
                    Some(d) => Some(d.length()?),
                    None => None,
                },
            },
            _ if self.detail_base().is_some() => {
                SurfaceSolid::Body(Box::new(self.wave_body(next, Some(names))?))
            }
            _ => return None,
        })
    }

    /// The solid under many cuts or joins in a row, and all of their tools as one. Each one on its
    /// own would nest deeper than a surface can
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

    pub(super) fn surface_body(&self) -> Option<Wave2EBody> {
        let mut names = FeatureNames::new(self)?;
        let (name, solid) = names.identify(self, key("base"))?;
        Some(Wave2EBody {
            name,
            first: PlannedPart::surface_solid(Box::new(
                solid.surface_expr(MAX_SURFACE_DEPTH, &mut names)?,
            )),
            then: vec![],
        })
    }
    pub(super) fn surface_part(&self, name: Key) -> Option<PlannedPart> {
        PlannedPart::from_recipes(name.clone(), vec![(name, self.surface_body()?)]).ok()
    }
}
