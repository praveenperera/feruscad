//! Kernel recipes outside the classic feature chain.
use super::{Formula, Key, Kind, Node, key, sketch::is_zero, solid::FeatureNames};
use crate::host::{List, Registry};
use feruscad::{
    Drawing, Fault, FaultCode, GearDrive, Length, Plane, PlanetaryGears, Point3, Solid, StepDrive,
    Wire,
};
use feruscad_files::parametric::{
    CardinalAxis, MAX_SURFACE_DEPTH, PlannedDirection, PlannedPart as Part, PlannedPlane,
    Wave2EBody,
};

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
    fn text_plane(&self) -> Option<PlannedPlane> {
        let skin = self.arg(2)?;
        if skin.call() != "skin_at" || skin.arg(0)?.site() != self.arg(0)?.site() || skin.extra(3) {
            return None;
        }
        use CardinalAxis::*;
        let PlannedDirection::Cardinal(up) = skin.arg(2)?.direction()? else {
            return None;
        };
        // Wave2E uses only the origin and y axis of the plane.
        let (normal, x) = match up {
            PosY => (PosZ, PosX),
            NegY => (PosZ, NegX),
            PosX => (PosZ, NegY),
            NegX => (PosZ, PosY),
            PosZ => (NegY, PosX),
            NegZ => (NegY, NegX),
        };
        Some(
            PlannedPlane::facing(skin.arg(1)?.coords()?, PlannedDirection::Cardinal(normal))
                .with_x(PlannedDirection::Cardinal(x)),
        )
    }

    /// Letters on the last solid, as they come out of the font
    fn letters(&self) -> Option<(&str, &[u8], Formula, PlannedPlane)> {
        if !matches!(self.call(), "raised" | "engraved" | "pierced") {
            return None;
        }
        let draw = self.arg(1)?;
        let (Kind::Font(font), Kind::Text(text)) = (&draw.arg(0)?.kind, &draw.arg(1)?.kind) else {
            return None;
        };
        if draw.call() != "draw" || draw.extra(3) {
            return None;
        }
        Some((text, font, draw.arg(2)?.length()?, self.text_plane()?))
    }

    pub(super) fn wave_part(&self, name: Key) -> Option<Part> {
        if let Some(part) = self.drawn_part(&name) {
            return Some(part);
        }
        let body = self.wave_body(MAX_SURFACE_DEPTH, None)?;
        Part::from_recipes(name.clone(), vec![(name, body)]).ok()
    }

    /// `shared` has the names of the construction around it
    pub(super) fn wave_body(
        &self,
        depth: usize,
        shared: Option<&mut FeatureNames>,
    ) -> Option<Wave2EBody> {
        let mut base = self;
        let mut edits = vec![];
        loop {
            let made = base;
            let (label, op) = if base.call() == "with_new_faces_named" {
                let op = base.arg(0)?;
                if op.detail_base().or_else(|| op.arg(0))?.site() != base.arg(2)?.site() {
                    return None;
                }
                (Some(base.arg(1)?.key()?), op)
            } else {
                (None, base)
            };
            if !matches!(
                op.call(),
                "split"
                    | "split_front"
                    | "split_back"
                    | "fillet_each"
                    | "fillet_varying"
                    | "varying_fillet"
                    | "chamfer_from"
                    | "uneven_chamfer"
                    | "without_faces"
                    | "remove_faces"
                    | "move_feature"
                    | "resize_feature"
                    | "change_edge"
            ) && op.detail_base().is_none()
            {
                break;
            }
            if edits.len() >= 1024 {
                return None;
            }
            edits.push((label, op, made));
            base = op.detail_base().or_else(|| op.arg(0))?;
        }
        let mut own;
        let names = match shared {
            Some(names) => names,
            None => {
                own = FeatureNames::new(base)?;
                &mut own
            }
        };
        // Reserve edit labels before generated names in both the outer
        // recipe and its nested stock. The kernel shares a face namespace.
        for (label, ..) in &edits {
            if let Some(label) = label {
                names.reserve(label.clone())?;
            }
        }
        let (first, source) = names.identify(base, key("wave_base"))?;
        let operand = |node: &Node| node.operand(key("tool"), &mut FeatureNames::new(node)?);
        let shape = match source.call() {
            "extrude_to" if !source.extra(4) => Part::extrude_to(
                match source.arg(3) {
                    Some(p) => p.plane()?,
                    None => PlannedPlane::xy(),
                },
                source.arg(0)?.profile_sketch()?,
                operand(source.arg(1)?)?,
                source.arg(2)?.length()?,
            ),
            "grown_by" | "minkowski" if !source.extra(2) => {
                Part::minkowski(operand(source.arg(0)?)?, operand(source.arg(1)?)?)
            }
            "roof" if !source.extra(2) => {
                Part::roof(source.arg(0)?.profile_sketch()?, source.arg(1)?.scalar()?)
            }
            "sweep" | "rounded_pipe"
                if source.arg(1)?.call() == "wire_bent" || source.call() == "rounded_pipe" =>
            {
                let (points, bend) = if source.call() == "sweep" {
                    if source.sweep_up(2)?.is_some() {
                        return None;
                    }
                    let path = source.arg(1)?;
                    (path.arg(0)?, path.arg(1)?)
                } else {
                    (source.arg(1)?, source.arg(2)?)
                };
                Part::rounded_pipe(
                    points
                        .items()?
                        .iter()
                        .map(|p| p.coords())
                        .collect::<Option<_>>()?,
                    bend.length()?,
                    source.arg(0)?.profile_sketch()?,
                )
            }
            "frame" if !source.extra(1) => {
                let bars = source.arg(0)?.items()?;
                let radius = bars.first()?.arg(2)?.length()?;
                let mut points = vec![];
                let mut links = vec![];
                for bar in bars {
                    if bar.call() != "bar" || bar.arg(2)?.length()? != radius {
                        return None;
                    }
                    let mut index = |point| {
                        if let Some(i) = points.iter().position(|p| p == &point) {
                            return i;
                        }
                        points.push(point);
                        points.len() - 1
                    };
                    links.push((index(bar.arg(0)?.coords()?), index(bar.arg(1)?.coords()?)));
                }
                Part::frame(points, links, radius)
            }
            "solid"
                if !source.extra(1)
                    && matches!(
                        source.arg(0)?.call(),
                        "bar" | "rack" | "gear_drive" | "step_drive" | "planetary_gears"
                    ) =>
            {
                let d = source.arg(0)?;
                let count = |i| d.arg(i)?.scalar();
                let length = |i| d.arg(i)?.length();
                match d.call() {
                    "bar" => Part::bar(d.arg(0)?.coords()?, d.arg(1)?.coords()?, length(2)?),
                    "step_drive" if !d.extra(4) && is_zero(&(length(3)? - Formula::mm(0.2))) => {
                        Part::step_drive(count(0)?, length(1)?, length(2)?)
                    }
                    "planetary_gears" => {
                        let group = d.grouped_train()?;
                        Part::planetary_gears(
                            group.train.sun_teeth,
                            group.train.planet_teeth,
                            group.train.planets,
                            group.tooth.module,
                            group.thickness,
                            group.tooth.backlash,
                        )
                    }
                    "rack" | "gear_drive" => {
                        let gear = d.arg(0)?;
                        let module = gear.arg(1)?.length()?;
                        if gear.call() != "gear"
                            || gear.extra(4)
                            || !is_zero(&(length(2)? - module.clone() * 2.))
                        {
                            return None;
                        }
                        Part::gear_drive(
                            gear.arg(0)?.scalar()?,
                            count(1)?,
                            module,
                            gear.arg(3)?.length()?,
                            gear.arg(2)?.length()?,
                        )
                    }
                    _ => return None,
                }
            }
            _ if (!edits.is_empty() || self.surface_body().is_none())
                && let Some(body) = source.freeform_body() =>
            {
                Part::freeform(body)
            }
            _ if !edits.is_empty() => {
                let mut tried = names.clone();
                if let Some(stock) = source.operand(key("stock"), &mut tried) {
                    *names = tried;
                    Part::stock(stock)
                } else if edits.iter().all(|(_, op, _)| op.detail_base().is_some()) {
                    Part::surface_solid(Box::new(source.surface_expr(depth, names)?))
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let mut then = vec![];
        let mut past = vec![(base, first.clone())];
        for (label, op, made) in edits.into_iter().rev() {
            let step = match op.call() {
                "split" | "split_front" | "split_back" => Part::split(
                    op.arg(1)?.plane()?,
                    match op.call() {
                        "split" => op.arg(2)?.truth()?,
                        "split_front" => true,
                        _ => false,
                    },
                ),
                "fillet_each" => Part::fillet_each(
                    op.arg(1)?
                        .items()?
                        .iter()
                        .map(|r| {
                            if r.call() != "round_of" {
                                return None;
                            }
                            Some((r.arg(0)?.edge_filters()?, r.arg(1)?.length()?))
                        })
                        .collect::<Option<_>>()?,
                ),
                "fillet_varying" | "varying_fillet" => Part::varying_fillet(
                    op.arg(1)?.edge_filters()?,
                    op.arg(2)?
                        .items()?
                        .iter()
                        .map(|r| {
                            if r.call() != "radius_at" {
                                return None;
                            }
                            Some((r.arg(0)?.scalar()?, r.arg(1)?.length()?))
                        })
                        .collect::<Option<_>>()?,
                ),
                "chamfer_from" | "uneven_chamfer" if op.arg(4)?.call() == "Far" => {
                    Part::uneven_chamfer(
                        op.arg(1)?.edge_filters()?,
                        op.selected_faces(&first)?.pop()?,
                        op.arg(3)?.length()?,
                        op.arg(4)?.arg(0)?.length()?,
                    )
                }
                "move_feature" | "resize_feature" | "change_edge" => {
                    Part::freeform_step(op.feature_edit()?)
                }
                "without_faces" | "remove_faces" => Part::remove_faces(op.selected_faces(&first)?),
                _ => match op.letters() {
                    Some((text, font, size, plane)) => {
                        let (text, font) = (text.to_owned(), font.to_vec());
                        match op.call() {
                            "raised" => Part::raised(text, font, size, op.arg(3)?.length()?, plane),
                            "engraved" => {
                                Part::engraved(text, font, size, op.arg(3)?.length()?, plane)
                            }
                            _ => Part::pierced(text, font, size, plane),
                        }
                    }
                    None => Part::detail(Box::new(op.detail(&past, depth, names)?)),
                },
            };
            let id = match label {
                Some(label) => label,
                None => {
                    names
                        .identify(op, key(&format!("wave_step_{}", then.len() + 1)))?
                        .0
                }
            };
            past.push((made, id.clone()));
            then.push((id, step));
        }
        Some(Wave2EBody {
            name: first,
            first: shape,
            then,
        })
    }
}
