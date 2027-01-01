//! One writer job for every target that keeps boundary surfaces, with one shared output check

use std::sync::Arc;

use feruscad_files::parasolid::intent::{Changed, Intent, Lost};
use feruscad_files::{
    FcstdBody, FcstdBodyReport, FcstdCache, FcstdModel, FcstdPaint, FcstdPart, FixedReason,
    History, IgesAssembly, IgesReport, IgesWriteError, ParasolidAssembly, ParasolidName,
    ParasolidSchema, ParasolidWriteError, PartName, PatchExport, RoundFaces, StepChild, StepGroup,
    StepPart, StepSchema, read_fcstd, read_iges, read_parasolid, read_step, write_fcstd,
    write_iges, write_parasolid_xb, write_parasolid_xt, write_step,
};
use feruscad_kernel::{
    Bounds, Face, Painted, Placement, Solid, Surface, Tolerance, V3, check_budget,
};

use crate::plan::{encoding, readback};
use crate::select::{Colors, SolidPart};
use crate::{Format, Outcome, Refusal, Transfer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Writer {
    Step,
    Xt,
    Xb,
    Iges,
    Fcstd,
}

#[derive(Debug)]
struct Part<'a> {
    id: &'a str,
    name: String,
    shape: &'a Painted,
    places: Vec<Placement>,
}

/// Solids for one file, with names that the target accepts
#[derive(Debug)]
pub(super) struct BrepJob<'a> {
    writer: Writer,
    parts: Vec<Part<'a>>,
    /// Facet distance of the source solids in mm
    source: f64,
    /// Tolerance for reading STEP output back
    tolerance: Tolerance,
}

pub(super) struct Encoded {
    pub bytes: Vec<u8>,
    /// Changes that only the writer can report
    pub changes: Vec<Transfer>,
    /// Whether every patch kept its analytic surface
    exact: bool,
}

/// One closed body in the output, at its place in the assembly
struct Found<'s> {
    solid: &'s Solid,
    place: Placement,
}

/// Facets lie up to twice the chord from a surface that curves both ways
const STANDARD_FACETS: f64 = 0.02;
/// The same distance for the finer Fusion tolerance
#[cfg(feature = "fusion")]
const FUSION_FACETS: f64 = 0.002;
/// Largest error that the shared surface recovery accepts for a fitted patch
const FIT: f64 = 0.025;

impl<'a> BrepJob<'a> {
    /// Retain the rebuilt part's own body names and verify every body at identity.
    pub(super) fn rebuilt_step(
        bodies: &'a [(String, Painted)],
        transfers: &mut Vec<Transfer>,
    ) -> Result<Vec<u8>, Refusal> {
        let job = Self {
            writer: Writer::Step,
            parts: bodies
                .iter()
                .map(|(name, shape)| Part {
                    id: name,
                    name: name.clone(),
                    shape,
                    places: vec![Placement::STILL],
                })
                .collect(),
            source: STANDARD_FACETS,
            tolerance: Tolerance::STANDARD,
        };
        let file = job.step(false)?;
        job.check_step(&file, true)?;
        transfers.extend(file.changes);
        Ok(file.bytes)
    }

    pub fn new(
        solids: Vec<SolidPart<'a>>,
        source: Format,
        writer: Writer,
        transfers: &mut Vec<Transfer>,
    ) -> Self {
        writer.describe(transfers);
        let mut parts = Vec::with_capacity(solids.len());
        let mut copies = 0;
        for own in solids {
            let part = Part {
                id: &own.item.id,
                name: writer.label(&own.item.id, &own.item.name),
                shape: own.shape,
                places: own.places.into_iter().map(|(_, place)| place).collect(),
            };
            copies += part.places.len();
            writer.describe_part(&part, &own.item.name, &own.colors, transfers);
            parts.push(part);
        }
        if copies > 1 {
            transfers.push(
                Transfer::imported(
                    "document",
                    "assembly",
                    Outcome::Translated,
                    "flat_placed_parts",
                )
                .detail("Nested groups become a flat list of placed parts"),
            );
        }
        let (facets, tolerance) = match source {
            #[cfg(feature = "fusion")]
            Format::F3d | Format::F3z => (FUSION_FACETS, crate::fusion::tolerance()),
            _ => (STANDARD_FACETS, Tolerance::STANDARD),
        };
        Self {
            writer,
            parts,
            source: facets,
            tolerance,
        }
    }

    /// Triangles behind the shapes in the file, which IGES and FreeCAD store for every copy
    pub fn encoded_triangles(&self) -> usize {
        self.parts
            .iter()
            .map(|part| {
                let copies = match self.writer {
                    Writer::Step | Writer::Xt | Writer::Xb => 1,
                    Writer::Iges | Writer::Fcstd => part.places.len(),
                };
                part.shape.solid().triangle_count().saturating_mul(copies)
            })
            .fold(0, usize::saturating_add)
    }

    pub fn encode(&self) -> Result<Encoded, Refusal> {
        match self.writer {
            Writer::Step => self.step(true),
            Writer::Xt => {
                let file = write_parasolid_xt(&self.parasolid()?, ParasolidSchema::default())
                    .map_err(parasolid_error)?;
                Ok(self.transmitted(file.data.into_bytes(), &file.report.intent))
            }
            Writer::Xb => {
                let file = write_parasolid_xb(&self.parasolid()?, ParasolidSchema::default())
                    .map_err(parasolid_error)?;
                Ok(self.transmitted(file.data, &file.report.intent))
            }
            Writer::Iges => self.iges(),
            Writer::Fcstd => self.fcstd(),
        }
    }

    fn step(&self, allow_facets: bool) -> Result<Encoded, Refusal> {
        let children = self.parts.iter().map(|part| {
            Ok(StepChild::Part(StepPart {
                name: part.label()?,
                shape: part.shape,
                places: part.places.clone(),
            }))
        });
        let group = StepGroup {
            name: assembly_name(),
            children: children.collect::<Result<_, Refusal>>()?,
        };
        let file = write_step(&group, RoundFaces::Exact, StepSchema::Ap242).map_err(encoding)?;
        let mut changes = Vec::new();
        if file.curved.facets > 0 {
            if !allow_facets {
                return Err(encoding("STEP would replace curved surfaces with facets"));
            }
            changes.push(approximated("step_facets").detail(format!(
                "{} curved patches became facets",
                file.curved.facets
            )));
        }
        let fits = file.patch_exports.iter().filter_map(|patch| match patch {
            PatchExport::Smooth { max_error } => Some(*max_error),
            _ => None,
        });
        let fit = fits.reduce(f64::max);
        if let Some(error) = fit.filter(|&error| error > 0.) {
            changes.push(
                approximated("step_smooth_fit")
                    .detail(format!("Maximum STEP smooth patch fit error {error} mm")),
            );
        }
        Ok(Encoded {
            exact: file.curved.facets == 0 && fit.is_none(),
            bytes: file.into_text().into_bytes(),
            changes,
        })
    }

    fn parasolid(&self) -> Result<ParasolidAssembly<'a>, Refusal> {
        let mut children = Vec::new();
        for part in &self.parts {
            for &place in &part.places {
                let leaf = ParasolidAssembly::part(&part.name, part.shape).map_err(encoding)?;
                children.push((place, leaf));
            }
        }
        // a single part in its own frame opens as a part, not as an assembly
        if let [(Placement::STILL, _)] = children.as_slice() {
            return Ok(children.remove(0).1);
        }
        Ok(ParasolidAssembly::Group {
            name: ParasolidName::new("assembly").map_err(encoding)?,
            children,
        })
    }

    fn transmitted(&self, bytes: Vec<u8>, intent: &Intent) -> Encoded {
        let mut changes = Vec::new();
        let mut change = |outcome, property, reason, count, what: &str| {
            if count > 0 {
                changes.push(
                    Transfer::imported("document", property, outcome, reason)
                        .detail(format!("{what}: {count}")),
                );
            }
        };
        use Outcome::{Translated, Unsupported};
        let geometry = "surface_geometry";
        let conics = intent.changed(Changed::ConicsAsSplines);
        change(
            Translated,
            geometry,
            "parasolid_conic_splines",
            conics,
            "Hyperbolas and parabolas written as exact splines",
        );
        let faces = intent.changed(Changed::FacesFromCuts);
        change(
            Translated,
            geometry,
            "parasolid_faces_split",
            faces,
            "Faces added where the format needed a cut",
        );
        let edges = intent.changed(Changed::EdgesFromCuts);
        change(
            Translated,
            geometry,
            "parasolid_edges_split",
            edges,
            "Edges added where the format needed a cut",
        );
        let groups = intent.changed(Changed::PartsAsGroups);
        change(
            Translated,
            "assembly",
            "parasolid_part_groups",
            groups,
            "Parts with several bodies written as groups",
        );
        let names = intent.lost(Lost::FaceNames);
        change(
            Unsupported,
            "name",
            "parasolid_face_names_omitted",
            names,
            "Face names omitted",
        );
        Encoded {
            exact: !self.may_fit(),
            bytes,
            changes,
        }
    }

    fn iges(&self) -> Result<Encoded, Refusal> {
        let mut assembly = IgesAssembly::new();
        for part in &self.parts {
            for &place in &part.places {
                assembly.place(part.label()?, part.shape, place);
            }
        }
        let file = write_iges(&assembly).map_err(iges_error)?;
        let report = &file.report;
        let mut changes = Vec::new();
        if report.faceted > 0 {
            changes.push(
                approximated("iges_facets")
                    .detail(format!("{} faces became facets", report.faceted)),
            );
        }
        if report.max_fit_error > 0. {
            changes.push(approximated("iges_smooth_fit").detail(format!(
                "Maximum IGES spline fit error {} mm",
                report.max_fit_error
            )));
        }
        // the writer lists names in occurrence order, and copies share theirs
        for part in &self.parts {
            let own = report.names.iter();
            if let Some(change) = own
                .into_iter()
                .find(|n| n.original.to_string() == part.name)
            {
                changes.push(renamed(part.id, "iges_ascii_name", &change.written));
            }
        }
        Ok(Encoded {
            exact: report.splines == 0,
            changes,
            bytes: file.into_text().into_bytes(),
        })
    }

    fn fcstd(&self) -> Result<Encoded, Refusal> {
        let solids: Vec<_> = self
            .parts
            .iter()
            .map(|part| {
                let solid = Arc::new(part.shape.solid().clone());
                let history = History::fixed(Arc::clone(&solid), FixedReason::Imported);
                (solid, history)
            })
            .collect();
        let mut parts = Vec::new();
        for (part, (solid, history)) in self.parts.iter().zip(&solids) {
            let name = part.label()?;
            for &place in &part.places {
                parts.push(FcstdPart {
                    name: name.clone(),
                    place,
                    bodies: vec![FcstdBody {
                        name: name.clone(),
                        solid,
                        history,
                        paint: Paint::of(part.shape).fcstd(),
                    }],
                });
            }
        }
        let file = write_fcstd(&FcstdModel {
            name: assembly_name(),
            parts,
        })
        .map_err(encoding)?;
        let mut changes = Vec::new();
        let mut reports = file.bodies.iter();
        let mut exact = !self.may_fit();
        for part in &self.parts {
            // all copies of a part have the same faces
            let Some(report) = reports.by_ref().take(part.places.len()).last() else {
                continue;
            };
            if let Some(change) = part.facets(report)? {
                exact = false;
                changes.push(change);
            }
        }
        Ok(Encoded {
            bytes: file.bytes,
            changes,
            exact,
        })
    }

    /// Whether the writer may fit a spline to a surface without a formula
    fn may_fit(&self) -> bool {
        self.parts.iter().any(|part| part.is_free_form())
    }

    /// Reads the file with its own reader and compares every placed body with its source
    pub fn check(&self, file: &Encoded) -> Result<(), Refusal> {
        match self.writer {
            Writer::Step => self.check_step(file, false),
            Writer::Xt | Writer::Xb => {
                let model = read_parasolid(&file.bytes).map_err(readback)?;
                if !model.report.missing.is_empty() || !model.report.missing_occurrences.is_empty()
                {
                    return Err(readback("missing Parasolid body"));
                }
                let found = model.occurrences.iter().map(|copy| {
                    let body = model.bodies.iter().find(|body| body.id == copy.body);
                    let body = body.ok_or_else(|| readback("missing Parasolid body"))?;
                    Ok(Found {
                        solid: &body.solid,
                        place: copy.placement,
                    })
                });
                self.compare(found.collect::<Result<_, Refusal>>()?, true, file.exact)
            }
            Writer::Iges => {
                let model = read_iges(&file.bytes).map_err(readback)?;
                if let Some(loss) = model.report.losses.first() {
                    return Err(readback(format!(
                        "IGES entity {} (type {}): {:?}",
                        loss.entity, loss.kind, loss.issue
                    )));
                }
                let found = model.bodies.iter().map(|body| Found {
                    solid: &body.solid,
                    place: Placement::STILL,
                });
                self.compare(found.collect(), false, file.exact)
            }
            Writer::Fcstd => {
                let model = read_fcstd(&file.bytes).map_err(readback)?;
                let mut found = Vec::new();
                for object in &model.objects {
                    match &object.cache {
                        FcstdCache::NotSolid => {}
                        FcstdCache::Solids(solids) => {
                            found.extend(solids.iter().map(|solid| Found {
                                solid,
                                place: Placement::STILL,
                            }))
                        }
                        FcstdCache::Fault(error) => return Err(readback(error)),
                        FcstdCache::Unrecomputed | FcstdCache::Missing(_) => {
                            return Err(readback("missing FreeCAD shape"));
                        }
                    }
                }
                self.compare(found, false, file.exact)
            }
        }
    }

    fn check_step(&self, file: &Encoded, rebuilt: bool) -> Result<(), Refusal> {
        let model = read_step(&file.bytes, self.tolerance).map_err(readback)?;
        let whole = model.whole().map_err(readback)?;
        let mut bodies = whole.bodies().iter();
        let mut found = Vec::new();
        for part in &self.parts {
            let own: Vec<_> = bodies.by_ref().take(part.body_count()?).collect();
            if own
                .iter()
                .any(|body| body.copies.len() != part.places.len())
            {
                return Err(readback("STEP placement count changed"));
            }
            for copy in 0..part.places.len() {
                found.extend(own.iter().map(|body| Found {
                    solid: body.painted.solid(),
                    place: body.copies[copy].place,
                }));
            }
            if rebuilt {
                let saved = own.iter().map(|body| body.painted.solid());
                check_surfaces(part.shape.solid(), saved)?;
            }
            #[cfg(feature = "fusion")]
            if file.exact
                && self.source == FUSION_FACETS
                && let [body] = own.as_slice()
            {
                let source = part.shape.solid().topology().map_err(readback)?;
                let saved = body.painted.solid().topology().map_err(readback)?;
                if !crate::exact::matches(&source, &saved).map_err(readback)? {
                    return Err(readback("STEP analytic faces or edges changed"));
                }
            }
        }
        if bodies.next().is_some() {
            return Err(readback("extra STEP body"));
        }
        self.compare(found, true, file.exact)
    }

    /// Bodies come in part order, with all bodies of one copy next to each other
    fn compare(&self, found: Vec<Found<'_>>, placed: bool, exact: bool) -> Result<(), Refusal> {
        let target = match self.writer {
            #[cfg(feature = "fusion")]
            Writer::Step if self.source == FUSION_FACETS => FUSION_FACETS,
            _ => STANDARD_FACETS,
        };
        let distance = self.source + target + if exact { 0. } else { FIT };
        let mut found = found.into_iter();
        for part in &self.parts {
            let count = part.body_count()?;
            for &place in &part.places {
                let own: Vec<_> = found.by_ref().take(count).collect();
                if own.len() != count {
                    return Err(readback("body count changed"));
                }
                if placed && own.iter().any(|body| !same_place(body.place, place)) {
                    return Err(readback("placement changed"));
                }
                check_shape(part.shape.solid(), place, &own, distance)?;
            }
        }
        if found.next().is_some() {
            return Err(readback("body count changed"));
        }
        Ok(())
    }
}

impl Part<'_> {
    fn label(&self) -> Result<PartName, Refusal> {
        self.name.parse().map_err(encoding)
    }

    /// Separate bodies of the shape, each with its cavities
    fn body_count(&self) -> Result<usize, Refusal> {
        let solid = self.shape.solid();
        if solid.shell_count() == 1 {
            return Ok(1);
        }
        Ok(solid.bodies()?.len())
    }

    fn is_free_form(&self) -> bool {
        let solid = self.shape.solid();
        let numbers = solid.face_numbers();
        let mut last = None;
        numbers.iter().any(|&face| {
            last.replace(face) != Some(face)
                && matches!(
                    solid.surface(face),
                    Some(Surface::Free | Surface::Turned { .. })
                )
        })
    }

    /// Finds curved faces that the FreeCAD writer replaced, since it reports only totals
    fn facets(&self, report: &FcstdBodyReport) -> Result<Option<Transfer>, Refusal> {
        let topology = self.shape.solid().topology().map_err(encoding)?;
        let (mut flat, mut curved) = (0, 0);
        for face in topology.faces().iter() {
            match face.surface() {
                Surface::Flat { .. } | Surface::Unknown { .. } => flat += 1,
                _ => curved += 1,
            }
        }
        if report.curved_faces >= curved || report.planar_faces <= flat {
            return Ok(None);
        }
        Ok(Some(
            Transfer::imported(
                self.id,
                "surface_geometry",
                Outcome::Approximated,
                "fcstd_facets",
            )
            .detail(format!(
                "Some curved faces became flat facets. The solid has {} curved and {} flat faces, from {curved} and {flat}",
                report.curved_faces, report.planar_faces
            )),
        ))
    }
}

/// How the colors of a shape fit a format with one color per solid
enum Paint {
    Plain,
    Whole(feruscad_kernel::Color),
    Faces(Option<feruscad_kernel::Color>),
}

impl Paint {
    fn of(shape: &Painted) -> Self {
        let colors = shape.triangle_colors();
        let mut all = colors.iter();
        let first = all.next().copied().flatten();
        if all.any(|&color| color != first) {
            return Self::Faces(shape.color());
        }
        first.map_or(Self::Plain, Self::Whole)
    }

    fn fcstd(&self) -> FcstdPaint {
        match *self {
            // an unpainted solid with a few painted faces has no color of its own to write
            Self::Plain | Self::Faces(None) => FcstdPaint::Plain,
            Self::Whole(color) => FcstdPaint::Whole(color),
            Self::Faces(Some(main)) => FcstdPaint::Faces { main },
        }
    }
}

fn assembly_name() -> PartName {
    "assembly".parse().expect("fixed part name")
}

fn approximated(reason: &'static str) -> Transfer {
    Transfer::imported(
        "document",
        "surface_geometry",
        Outcome::Approximated,
        reason,
    )
}

fn renamed(id: &str, reason: &'static str, name: &str) -> Transfer {
    Transfer::imported(id, "name", Outcome::Translated, reason)
        .detail(format!("Output name is {name}"))
}

fn iges_error(error: IgesWriteError) -> Refusal {
    match error {
        // a list with one entry per patch can be longer than the report
        IgesWriteError::Facets(reasons) => encoding(format!(
            "{} curved patches would need flat facets, which this format does not get",
            reasons.len()
        )),
        IgesWriteError::TooLarge => Refusal::LimitExceeded,
        error => encoding(error),
    }
}

fn parasolid_error(error: ParasolidWriteError) -> Refusal {
    match error {
        ParasolidWriteError::Faces(error) => iges_error(error),
        error => encoding(error),
    }
}

pub(super) fn same_place(a: Placement, b: Placement) -> bool {
    let (a, b) = (a.map().columns(), b.map().columns());
    a.into_iter().zip(b).all(|(a, b)| a.distance_to(b) < 1e-6)
}

fn placed_bounds(solid: &Solid, place: Placement) -> Bounds {
    if place == Placement::STILL {
        return solid.bounds();
    }
    let points = solid.points().iter().map(|&p| place.point(p));
    points.fold(Bounds::NONE, |all, p| all.join(Bounds { low: p, high: p }))
}

// Two free surfaces cannot be identified by their Surface::Free tag. Match
// the complete oriented control net, allowing for unit conversion roundoff.
pub(super) fn same_surface(a: &Face, b: &Face) -> bool {
    match (a.spline(), b.spline()) {
        (None, None) => a.surface().is_flush_with(b.surface()),
        (Some((x, left)), Some((y, right))) => {
            left == right
                && x.u_degree() == y.u_degree()
                && x.v_degree() == y.v_degree()
                && same_numbers(x.u_knots(), y.u_knots())
                && same_numbers(x.v_knots(), y.v_knots())
                && same_numbers(x.weights(), y.weights())
                && x.control_rows()
                    .into_iter()
                    .flatten()
                    .zip(y.control_rows().into_iter().flatten())
                    .all(|(&p, &q)| near(p, q))
        }
        _ => false,
    }
}

pub(super) fn same_numbers(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12)
}

pub(super) fn near(a: V3, b: V3) -> bool {
    a.distance_to(b) < 1e-6
}

// STEP may consolidate adjacent faces on a single spline. Check the
// supporting surfaces independently of the tessellation and seam layout.
pub(super) fn check_surfaces<'a>(
    source: &Solid,
    saved: impl Iterator<Item = &'a Solid>,
) -> Result<(), Refusal> {
    let before = source.topology().map_err(readback)?;
    let after = saved
        .map(Solid::topology)
        .collect::<Result<Vec<_>, _>>()
        .map_err(readback)?;
    if source.euler() != after.iter().map(|t| t.solid().euler()).sum::<i64>() {
        return Err(readback("boundary topology changed"));
    }
    let mut remaining: Vec<_> = after.iter().flat_map(|t| t.faces().iter()).collect();
    let mut used_splines = Vec::new();
    for face in before.faces().iter() {
        check_budget().map_err(readback)?;
        if face.spline().is_none()
            && !matches!(
                face.surface(),
                Surface::Cylinder { .. }
                    | Surface::Cone { .. }
                    | Surface::Sphere { .. }
                    | Surface::Torus { .. }
            )
        {
            continue;
        }
        if let Some(i) = remaining
            .iter()
            .position(|f| (f.is_exact() || f.spline().is_some()) && same_surface(face, f))
        {
            let found = remaining.swap_remove(i);
            if found.spline().is_some() {
                used_splines.push(found);
            }
        } else if !used_splines.iter().any(|f| same_surface(face, f)) {
            return Err(readback(format!(
                "changed supporting surface {:?}",
                face.surface()
            )));
        }
    }
    Ok(())
}

/// Two facet meshes of one boundary can differ in volume by its area times their joint distance
/// from it, and in each direction by that distance
fn check_shape(
    source: &Solid,
    place: Placement,
    found: &[Found<'_>],
    distance: f64,
) -> Result<(), Refusal> {
    check_budget().map_err(readback)?;
    let bounds = found
        .iter()
        .map(|body| placed_bounds(body.solid, body.place));
    let bounds = bounds.fold(Bounds::NONE, Bounds::join);
    let expected = placed_bounds(source, place);
    let off = |a: feruscad_kernel::V3, b: feruscad_kernel::V3| {
        let d = a - b;
        d.x.abs().max(d.y.abs()).max(d.z.abs())
    };
    let gap = off(bounds.low, expected.low).max(off(bounds.high, expected.high));
    if gap.is_nan() || gap > distance {
        return Err(readback(format!("placed bounds changed by {gap} mm")));
    }
    let volume: f64 = found.iter().map(|body| body.solid.volume()).sum();
    let delta = (volume - source.volume()).abs();
    if delta.is_nan() || delta > source.area() * distance {
        return Err(readback(format!("solid volume changed by {delta} mm³")));
    }
    Ok(())
}

impl Writer {
    /// The name in the file. Parasolid keeps longer names than the other targets
    fn label(self, id: &str, name: &str) -> String {
        if !matches!(self, Self::Xt | Self::Xb) {
            return crate::output::label(id, name).to_string();
        }
        let short = PartName::from_label(name).map(|name| name.to_string());
        [Some(name.to_owned()), short.ok()]
            .into_iter()
            .flatten()
            .find(|name| ParasolidName::new(name).is_ok())
            .unwrap_or_else(|| id.into())
    }

    /// Limits of the format that do not depend on the parts
    fn describe(self, transfers: &mut Vec<Transfer>) {
        let mut document = |property, outcome, reason, detail| {
            transfers
                .push(Transfer::imported("document", property, outcome, reason).detail(detail));
        };
        match self {
            Self::Step => {}
            Self::Xt | Self::Xb => {
                document(
                    "validation",
                    Outcome::Unsupported,
                    "parasolid_unverified",
                    "Only the FerusCAD reader checks the file. Opening it in a licensed Parasolid program or SOLIDWORKS is not verified",
                );
                document(
                    "feature_history",
                    Outcome::Unsupported,
                    "fixed_brep",
                    "The file holds fixed solids without editable features",
                );
            }
            Self::Iges => document(
                "feature_history",
                Outcome::Unsupported,
                "fixed_brep",
                IgesReport::SCOPE,
            ),
            Self::Fcstd => document(
                "feature_history",
                Outcome::Unsupported,
                "fcstd_fixed_brep",
                "Each solid is a fixed shape. FreeCAD gets no sketches, features or sizes to edit",
            ),
        }
    }

    fn describe_part(
        self,
        part: &Part<'_>,
        name: &str,
        colors: &Colors,
        transfers: &mut Vec<Transfer>,
    ) {
        if part.name != name {
            transfers.push(match self {
                Self::Step => {
                    Transfer::imported(part.id, "name", Outcome::Translated, "step_label")
                        .detail(part.name.as_str())
                }
                _ => renamed(part.id, "part_name_sanitized", &part.name),
            });
        }
        if part.places.len() > 1 {
            let (outcome, reason) = match self {
                Self::Step | Self::Xt | Self::Xb => {
                    (Outcome::Preserved, "shared_solids_and_placements")
                }
                Self::Iges | Self::Fcstd => (Outcome::Translated, "independent_copies"),
            };
            transfers.push(Transfer::imported(part.id, "instances", outcome, reason));
        }
        transfers.extend(colors.loss(part.id));
        let (outcome, reason) = match (Paint::of(part.shape), self) {
            (Paint::Plain, _) => return,
            (Paint::Faces(_), Self::Fcstd) => (Outcome::Unsupported, "fcstd_face_colors_omitted"),
            _ if !matches!(colors, Colors::Exact) => return,
            _ => (Outcome::Preserved, "face_colors"),
        };
        transfers.push(Transfer::imported(part.id, "color", outcome, reason));
    }
}

#[cfg(test)]
mod tests {
    use super::check_surfaces;
    use feruscad_kernel::{cone, sphere, torus};

    #[test]
    fn a_chord_allowance_cannot_hide_a_changed_support() {
        let bodies = |r| {
            [
                cone(5., r, 6., Default::default()).unwrap(),
                sphere(r, Default::default()).unwrap(),
                torus(5., r, Default::default()).unwrap(),
            ]
        };
        for (source, changed) in bodies(2.).iter().zip(bodies(2.001)) {
            check_surfaces(source, std::iter::once(source)).unwrap();
            assert!(check_surfaces(source, std::iter::once(&changed)).is_err());
        }
    }
}
