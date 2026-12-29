//! Single-body recipes for kernel features outside the extrusion adapters.
use super::advanced::PlannedEdgeFilter;
use super::*;
use crate::parametric::PlannedPart;

// Keep the frozen FirstWork and Work vocabulary out of the new recipe.
// Constructors and borrowed views let clients use the types through PlannedPart.
macro_rules! features {
    ($ty:ident { $( $variant:ident $make:ident $view:ident { $( $field:ident : $kind:ty ),+ } )+ })=>{
        #[derive(Clone,Debug,PartialEq)]
        pub enum $ty { $( $variant { $( $field:$kind ),+ } ),+ }
        impl PlannedPart {
            $(
            #[doc=concat!("Plan a ",stringify!($variant)," feature.")]
            pub fn $make($( $field:$kind ),+)->$ty { $ty::$variant { $( $field ),+ } }
            )+
        }
        impl $ty {
            $(
            #[doc=concat!("Borrow the inputs of ",stringify!($variant),".")]
            #[allow(clippy::type_complexity)]
            pub fn $view(&self)->Option<($( &$kind, )+)> {
                if let Self::$variant { $( $field ),+ }=self { Some(($( $field, )+)) } else { None }
            }
            )+
        }
    }
}

features! { Wave2EShape {
    Stock stock as_stock { operand: Operand }
    RoundedPipe rounded_pipe as_rounded_pipe { points:Vec<[Formula;3]>, bend:Formula, profile:PlannedSketch }
    ExtrudeTo extrude_to as_extrude_to { on:PlannedPlane, sketch:PlannedSketch, target:Operand, into:Formula }
    Minkowski minkowski as_minkowski { left:Operand, right:Operand }
    Bar bar as_bar { from:[Formula;3], to:[Formula;3], radius:Formula }
    Frame frame as_frame { points:Vec<[Formula;3]>, bars:Vec<(usize,usize)>, radius:Formula }
    Roof roof as_roof { sketch:PlannedSketch, angle:Formula }
    GearDrive gear_drive as_gear_drive { teeth:Formula, rack:Formula, module:Formula, thickness:Formula, backlash:Formula }
    StepDrive step_drive as_step_drive { steps:Formula, distance:Formula, pin:Formula }
    PlanetaryGears planetary_gears as_planetary_gears { sun:Formula, planet:Formula, planets:Formula, module:Formula, thickness:Formula, backlash:Formula }
}}
features! { Wave2EOp {
    Split split as_split { plane:PlannedPlane, positive:bool }
    FilletEach fillet_each as_fillet_each { rounds:Vec<(Vec<PlannedEdgeFilter>,Formula)> }
    VaryingFillet varying_fillet as_varying_fillet { filter:Vec<PlannedEdgeFilter>, stops:Vec<(Formula,Formula)> }
    UnevenChamfer uneven_chamfer as_uneven_chamfer { filter:Vec<PlannedEdgeFilter>, reference:FaceName, on:Formula, across:Formula }
    RemoveFaces remove_faces as_remove_faces { faces:Vec<FaceName> }
    Raised raised as_raised { text:String, font:Vec<u8>, height:Formula, depth:Formula, plane:PlannedPlane }
    Engraved engraved as_engraved { text:String, font:Vec<u8>, height:Formula, depth:Formula, plane:PlannedPlane }
    Pierced pierced as_pierced { text:String, font:Vec<u8>, height:Formula, plane:PlannedPlane }
}}

#[derive(Clone, Debug, PartialEq)]
pub struct Wave2EBody {
    pub name: Key,
    pub first: Wave2EShape,
    pub then: Vec<(Key, Wave2EOp)>,
}

impl Wave2EBody {
    pub(in crate::history::parametric) fn constraints<'a>(&'a self) -> Vec<Constraint<'a>> {
        let mut out = vec![];
        let rules = |sketch: &'a PlannedSketch| {
            sketch
                .rules()
                .iter()
                .map(|rule| (&self.name, Origin::Authored, rule))
        };
        use Wave2EShape::*;
        let inputs = match &self.first {
            RoundedPipe { profile, .. }
            | Roof {
                sketch: profile, ..
            } => {
                out.extend(rules(profile));
                vec![]
            }
            Stock { operand } => vec![operand],
            ExtrudeTo { target, sketch, .. } => {
                out.extend(rules(sketch));
                vec![target]
            }
            Minkowski { left, right } => vec![left, right],
            _ => vec![],
        };
        for input in inputs {
            match input {
                Operand::Prism { sketch, .. } => out.extend(rules(sketch)),
                Operand::Construction(body) => body.collect_constraints(&mut out),
                Operand::Shape(shape) => shape.constraints(&self.name, Origin::Authored, &mut out),
                Operand::Mechanical(_) => {}
            }
        }
        out
    }
    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        use Wave2EShape::*;
        let mut all = Vec::new();
        match &mut self.first {
            Stock { operand } => all.extend(operand.formulas_mut()),
            RoundedPipe {
                points,
                bend,
                profile,
            } => {
                all.extend(points.iter_mut().flatten());
                all.push(bend);
                all.extend(profile.formulas_mut());
            }
            ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => {
                all.extend(on.formulas_mut());
                all.extend(sketch.formulas_mut());
                all.extend(target.formulas_mut());
                all.push(into);
            }
            Minkowski { left, right } => {
                all.extend(left.formulas_mut());
                all.extend(right.formulas_mut());
            }
            Bar { from, to, radius } => {
                all.extend(from);
                all.extend(to);
                all.push(radius);
            }
            Frame { points, radius, .. } => {
                all.extend(points.iter_mut().flatten());
                all.push(radius);
            }
            Roof { sketch, angle } => {
                all.extend(sketch.formulas_mut());
                all.push(angle);
            }
            GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => all.extend([teeth, rack, module, thickness, backlash]),
            StepDrive {
                steps,
                distance,
                pin,
            } => all.extend([steps, distance, pin]),
            PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => all.extend([sun, planet, planets, module, thickness, backlash]),
        }
        use Wave2EOp::*;
        for (_, op) in &mut self.then {
            match op {
                Split { plane, .. } => all.extend(plane.formulas_mut()),
                FilletEach { rounds } => {
                    for (filters, r) in rounds {
                        all.extend(filters.iter_mut().flat_map(filter_formulas));
                        all.push(r);
                    }
                }
                VaryingFillet { filter, stops } => {
                    all.extend(filter.iter_mut().flat_map(filter_formulas));
                    for (s, r) in stops {
                        all.extend([s, r]);
                    }
                }
                UnevenChamfer {
                    filter, on, across, ..
                } => {
                    all.extend(filter.iter_mut().flat_map(filter_formulas));
                    all.extend([on, across]);
                }
                RemoveFaces { .. } => {}
                Raised {
                    height,
                    depth,
                    plane,
                    ..
                }
                | Engraved {
                    height,
                    depth,
                    plane,
                    ..
                } => {
                    all.extend([height, depth]);
                    all.extend(plane.formulas_mut());
                }
                Pierced { height, plane, .. } => {
                    all.push(height);
                    all.extend(plane.formulas_mut());
                }
            }
        }
        all
    }
}
fn filter_formulas(filter: &mut PlannedEdgeFilter) -> Vec<&mut Formula> {
    match filter {
        PlannedEdgeFilter::At(p) => p.iter_mut().collect(),
        PlannedEdgeFilter::Along(d) => d.formulas_mut(),
        _ => vec![],
    }
}

impl Build<'_> {
    fn input(
        &self,
        tool: &Operand,
        states: &mut Vec<SketchState>,
    ) -> Result<Arc<Solid>, RebuildError> {
        Ok(match tool {
            Operand::Prism { on, sketch, height } => {
                let sheet = self.sheet(on, sketch, states)?;
                Arc::new(
                    sheet
                        .extrude(self.value(height)?, Tolerance::STANDARD)
                        .map_err(self.step.shape())?,
                )
            }
            Operand::Shape(s) => Arc::new(self.solid(s, states)?),
            Operand::Mechanical(m) => Arc::new(m.solid(self.step, self.parameters)?),
            Operand::Construction(body) => {
                let built = body.built(body.name.as_str(), self.parameters)?;
                states.extend(built.sketches);
                built.solid
            }
        })
    }

    fn rounded(&self, points: &[V3], radius: f64) -> Result<Wire, RebuildError> {
        let mut pieces = vec![];
        let mut start = points[0];
        for triple in points.windows(3) {
            let corner = triple[1];
            let a = Direction::new(corner - triple[0]).map_err(self.step.shape())?;
            let b = Direction::new(triple[2] - corner).map_err(self.step.shape())?;
            // The ratio of difference and sum lengths is tan(turn / 2).
            let trim = radius * ((a.vector() - b.vector()).len() / (a.vector() + b.vector()).len());
            if !(trim > 0. && trim < (corner - start).len() && trim < (triple[2] - corner).len()) {
                return Err(self.failure("bend does not fit the polyline"));
            }
            let before = corner - a.vector() * trim;
            let after = corner + b.vector() * trim;
            pieces.push(Wire::line(start, before).map_err(self.step.shape())?);
            pieces.push(Wire::tangent_arc(before, a, after).map_err(self.step.shape())?);
            start = after;
        }
        pieces.push(Wire::line(start, points[points.len() - 1]).map_err(self.step.shape())?);
        Wire::joined(&pieces).map_err(self.step.shape())
    }

    fn train(
        &self,
        assembly: Result<k::Assembly, k::AssemblyError>,
    ) -> Result<Solid, RebuildError> {
        let parts = assembly
            .map_err(|e| self.failure(e))?
            .placed_parts()
            .map_err(self.step.shape())?;
        Solid::grouped(&parts.into_iter().map(|p| p.solid).collect::<Vec<_>>())
            .map_err(self.step.shape())
    }

    fn source(
        &self,
        shape: &Wave2EShape,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        use Wave2EShape::*;
        let v = |f| self.value(f);
        let count = |f| v(f).map(|n| n as usize);
        let points_of = |points: &[[Formula; 3]]| {
            points
                .iter()
                .map(|p| self.point(p))
                .collect::<Result<Vec<_>, _>>()
        };
        let t = Tolerance::STANDARD;
        match shape {
            Stock { operand } => Ok((*self.input(operand, states)?).clone()),
            RoundedPipe {
                points,
                bend,
                profile,
            } => {
                let wire = self.rounded(&points_of(points)?, v(bend)?)?;
                let sheet = self.sheet(&PlannedPlane::xy(), profile, states)?;
                k::sweep(&self.profile(&sheet)?, &wire, &Default::default())
                    .map_err(|e| self.failure(e))
            }
            ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => {
                let solid = self.input(target, states)?;
                self.sheet(on, sketch, states)?
                    .extrude_to(&solid, v(into)?, t)
                    .map_err(|e| self.failure(e))
            }
            Minkowski { left, right } => self
                .input(left, states)?
                .minkowski(self.input(right, states)?.as_ref())
                .map_err(|e| self.failure(e)),
            Bar { from, to, radius } => {
                k::rod(self.point(from)?, self.point(to)?, v(radius)?, t).map_err(self.step.shape())
            }
            Frame {
                points,
                bars,
                radius,
            } => k::frame(
                &points_of(points)?,
                bars,
                k::BarRadius::Even(v(radius)?),
                &Default::default(),
            )
            .map_err(|e| self.failure(e)),
            Roof { sketch, angle } => self
                .sheet(&PlannedPlane::xy(), sketch, states)?
                .drawing()
                .roof(v(angle)?, t)
                .map_err(self.step.shape()),
            GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => {
                let gear = k::external_gear(
                    k::GearSpec {
                        flank_thinning: v(backlash)? / 2.,
                        ..k::GearSpec::new(count(teeth)?, v(module)?)
                    },
                    v(thickness)?,
                    Default::default(),
                )
                .map_err(|e| self.failure(e))?;
                let rack = k::gear_rack(
                    k::RackSpec {
                        flank_thinning: v(backlash)? / 2.,
                        ..k::RackSpec::new(count(rack)?, v(module)?)
                    },
                    v(thickness)?,
                )
                .map_err(|e| self.failure(e))?;
                self.train(
                    k::mesh_rack(&gear, &rack)
                        .map_err(|e| self.failure(e))?
                        .assembly("drive"),
                )
            }
            StepDrive {
                steps,
                distance,
                pin,
            } => self.train(
                k::geneva_drive(k::GenevaSpec::new(count(steps)?, v(distance)?, v(pin)?))
                    .map_err(|e| self.failure(e))?
                    .assembly("drive"),
            ),
            PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => {
                let spec =
                    k::PlanetarySpec::new(v(module)?, count(sun)?, count(planet)?, count(planets)?);
                self.train(
                    k::planetary_gear(k::PlanetaryGearOptions {
                        backlash: v(backlash)?,
                        ..k::PlanetaryGearOptions::new(spec, v(thickness)?)
                    })
                    .map_err(|e| self.failure(e))?
                    .assembly("drive"),
                )
            }
        }
    }
    fn edit(&self, op: &Wave2EOp, solid: &Solid) -> Result<Solid, RebuildError> {
        use Wave2EOp::*;
        let v = |f| self.value(f);
        let t = Tolerance::STANDARD;
        match op {
            Split { plane, positive } => {
                let halves = solid
                    .halved(self.plane(plane)?)
                    .map_err(self.step.shape())?;
                if *positive { halves.front } else { halves.back }
                    .ok_or_else(|| self.failure("empty split half"))
            }
            FilletEach { rounds } => {
                let rounds = rounds
                    .iter()
                    .map(|(filter, r)| {
                        Ok(k::EdgeRound {
                            edges: self.edges(solid, filter)?,
                            radius: v(r)?,
                        })
                    })
                    .collect::<Result<Vec<_>, RebuildError>>()?;
                solid.fillet_each(&rounds, t).map_err(|e| self.failure(e))
            }
            VaryingFillet { filter, stops } => {
                let stops = stops
                    .iter()
                    .map(|(s, r)| {
                        Ok(k::FilletStop {
                            share: v(s)?,
                            radius: v(r)?,
                        })
                    })
                    .collect::<Result<Vec<_>, RebuildError>>()?;
                solid
                    .fillet_varying(&self.edges(solid, filter)?, &stops, t)
                    .map_err(|e| self.failure(e))
            }
            UnevenChamfer {
                filter,
                reference,
                on,
                across,
            } => solid
                .chamfer(
                    &self.edges(solid, filter)?,
                    k::ChamferSize::Uneven {
                        on: v(on)?,
                        across: v(across)?,
                    },
                    Some(&solid.choose_named(reference).map_err(self.step.lost())?),
                )
                .map_err(|e| self.failure(e)),
            RemoveFaces { faces } => solid
                .without_faces(&self.faces(solid, faces, false)?)
                .map_err(|e| self.failure(e)),
            Raised {
                text,
                font,
                height,
                plane,
                ..
            }
            | Engraved {
                text,
                font,
                height,
                plane,
                ..
            }
            | Pierced {
                text,
                font,
                height,
                plane,
            } => {
                let font = k::Font::parse(font.as_slice()).map_err(|e| self.failure(e))?;
                let drawing = font
                    .draw(
                        text,
                        &k::TextOptions {
                            size: v(height)?,
                            ..Default::default()
                        },
                    )
                    .map_err(|e| self.failure(e))?;
                let plane = self.plane(plane)?;
                let skin = solid
                    .skin_at(plane.origin(), plane.y())
                    .map_err(|e| self.failure(e))?;
                let profiles = drawing.profiles();
                match op {
                    Raised { depth, .. } => solid.raised(profiles, &skin, v(depth)?, t),
                    Engraved { depth, .. } => solid.engraved(profiles, &skin, v(depth)?, t),
                    _ => solid.pierced(profiles, &skin, t),
                }
                .map_err(|e| self.failure(e))
            }
        }
    }
}

impl Wave2EShape {
    pub(in crate::history::parametric) fn build(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
    ) -> Result<Growing, RebuildError> {
        let mut sketches = vec![];
        let made = Build { step, parameters }.source(self, &mut sketches)?;
        let solid = Arc::new(made.named(step.name.as_str()).map_err(step.lost())?);
        Ok(Growing {
            history: History::fixed(solid.clone(), FixedReason::Step("kernel shape")),
            solid,
            sketches,
            tools: Default::default(),
        })
    }
}
impl Wave2EOp {
    pub(in crate::history::parametric) fn apply(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
        stock: &mut Growing,
    ) -> Result<(), RebuildError> {
        let made = Build { step, parameters }.edit(self, &stock.solid)?;
        stock.solid = Arc::new(
            match made.with_new_faces_named(step.name.as_str(), &stock.solid) {
                Ok(named) => named,
                // Healing may only extend the original faces. Their names survive.
                Err(e)
                    if matches!(self, Self::RemoveFaces { .. })
                        && e.kind == k::FaceNameErrorKind::NoNewFace =>
                {
                    made
                }
                Err(e) => return Err(step.lost()(e)),
            },
        );
        stock.history = History::fixed(stock.solid.clone(), FixedReason::Step("kernel operation"));
        Ok(())
    }
}

impl Wave2EBody {
    pub(in crate::history::parametric) fn check(&self, p: &Parameters) -> Result<(), ModelError> {
        use Wave2EShape::*;
        let model = ModelParts {
            parameters: p.clone(),
            ..Default::default()
        };
        let name = &self.name;
        let bad = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let size = |sizes: Vec<Sized<'_>>| model.check_sizes(name.as_str(), sizes);
        let count = |f, min, max| {
            p.integer(f, min..=max)
                .map_err(|why| formula_error(name.as_str(), why))
        };
        let positive = |f| size(vec![Sized::positive("length", f)]);
        let point = |pt: &[Formula; 3]| size(lengths("point", pt).collect());
        let input = |tool: &Operand| {
            size(tool.sizes())?;
            match tool {
                Operand::Construction(body) => {
                    if matches!(body.first.work, FirstWork::Imported(_)) {
                        return Err(ModelError::ImportedTool(name.clone()));
                    }
                    model.check_body(body.name.as_str(), body)
                }
                Operand::Shape(shape) => {
                    if let Some(sketch) = shape.sketch() {
                        size(sketch.sizes())?;
                    }
                    model.check_shape(name, shape)
                }
                Operand::Mechanical(m) => m.check(name.as_str(), p),
                Operand::Prism { sketch, .. } => size(sketch.sizes()),
            }
        };
        match &self.first {
            Stock { operand } => input(operand)?,
            RoundedPipe {
                points,
                bend,
                profile,
            } => {
                if points.len() < 3 {
                    return Err(bad("a bend needs three points"));
                }
                for pt in points {
                    point(pt)?;
                }
                positive(bend)?;
                size(profile.sizes())?;
            }
            ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => {
                size(on.sizes())?;
                size(sketch.sizes())?;
                input(target)?;
                size(vec![Sized::length("into", into)])?;
            }
            Minkowski { left, right } => {
                input(left)?;
                input(right)?;
            }
            Bar { from, to, radius } => {
                point(from)?;
                point(to)?;
                positive(radius)?;
            }
            Frame {
                points,
                bars,
                radius,
            } => {
                if bars.is_empty()
                    || bars
                        .iter()
                        .any(|&(a, b)| a == b || a >= points.len() || b >= points.len())
                {
                    return Err(bad("invalid frame connections"));
                }
                for pt in points {
                    point(pt)?;
                }
                positive(radius)?;
            }
            Roof { sketch, angle } => {
                size(sketch.sizes())?;
                let a = p
                    .as_kind(angle, Dimension::ANGLE)
                    .map_err(|why| formula_error(name.as_str(), why))?;
                if !(1.0..=89.).contains(&a) {
                    return Err(bad("roof slope must be between 1 and 89 degrees"));
                }
            }
            GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => {
                count(teeth, 4, 10000)?;
                count(rack, 2, 10000)?;
                positive(module)?;
                positive(thickness)?;
                positive(backlash)?;
            }
            StepDrive {
                steps,
                distance,
                pin,
            } => {
                count(steps, 3, 24)?;
                positive(distance)?;
                positive(pin)?;
            }
            PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => {
                k::validate_planetary(
                    count(sun, 4, 10000)? as usize,
                    count(planet, 4, 10000)? as usize,
                    count(planets, 1, 10000)? as usize,
                    0.,
                )
                .map_err(|_| bad("incompatible planetary tooth counts"))?;
                positive(module)?;
                positive(thickness)?;
                positive(backlash)?;
            }
        }
        use Wave2EOp::*;
        let filters = |filter: &[PlannedEdgeFilter]| {
            for rule in filter {
                match rule {
                    PlannedEdgeFilter::At(at) => point(at)?,
                    PlannedEdgeFilter::Along(d) => size(d.sizes())?,
                    _ => {}
                }
            }
            Ok::<_, ModelError>(())
        };
        let mut known = std::collections::BTreeSet::from([name.as_str()]);
        for (key, op) in &self.then {
            let bad = |why| ModelError::InvalidShape {
                feature: key.clone(),
                why,
            };
            let face = |f: &FaceName| {
                if known.contains(f.feature_name()) {
                    Ok(())
                } else {
                    Err(ModelError::NotYet {
                        feature: key.clone(),
                        face: f.clone(),
                    })
                }
            };
            match op {
                Split { plane, .. } => size(plane.sizes())?,
                FilletEach { rounds } => {
                    if rounds.is_empty() {
                        return Err(bad("no rounds"));
                    }
                    for (f, r) in rounds {
                        filters(f)?;
                        positive(r)?;
                    }
                }
                VaryingFillet { filter, stops } => {
                    filters(filter)?;
                    let mut last = None;
                    for (s, r) in stops {
                        let at = p
                            .as_kind(s, Dimension::NONE)
                            .map_err(|why| formula_error(key.as_str(), why))?;
                        if last.map_or(at != 0., |prev| at <= prev) {
                            return Err(bad("fillet shares must increase from zero"));
                        }
                        last = Some(at);
                        positive(r)?;
                    }
                    if last != Some(1.) {
                        return Err(bad("fillet shares must end at one"));
                    }
                }
                UnevenChamfer {
                    filter,
                    reference,
                    on,
                    across,
                } => {
                    filters(filter)?;
                    face(reference)?;
                    positive(on)?;
                    positive(across)?;
                }
                RemoveFaces { faces } => {
                    if faces.is_empty() {
                        return Err(bad("no faces to remove"));
                    }
                    for f in faces {
                        face(f)?;
                    }
                }
                Raised {
                    text,
                    font,
                    height,
                    plane,
                    ..
                }
                | Engraved {
                    text,
                    font,
                    height,
                    plane,
                    ..
                }
                | Pierced {
                    text,
                    font,
                    height,
                    plane,
                } => {
                    if text.trim().is_empty() || k::Font::parse(font.as_slice()).is_err() {
                        return Err(bad("empty text or invalid font"));
                    }
                    size(plane.sizes())?;
                    positive(height)?;
                    if let Raised { depth, .. } | Engraved { depth, .. } = op {
                        positive(depth)?;
                    }
                }
            }
            if !known.insert(key.as_str()) {
                return Err(ModelError::Twice { name: key.clone() });
            }
        }
        Ok(())
    }
}
