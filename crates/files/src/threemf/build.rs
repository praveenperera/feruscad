//! Puts the objects of a 3MF file in place

use std::collections::{HashMap, hash_map::Entry};
use std::num::NonZeroU8;
use std::sync::Arc;

use feruscad_kernel::{
    Affine, Color, ORIGIN, Place, ShapeError, ShapeErrorKind::OutOfReach, V3, check_budget,
};

use crate::colored::{ColoredMesh, ColoredTriangles};
use crate::error::{ImportError, ImportErrorKind};
use crate::mesh::MOST_TRIANGLES;
use crate::unit::check_place;
use crate::{MeshAppearance, MeshAxes, MeshInstance};

use super::model::{Corners, MOST_PLACED, Model, Object, Paint, Reference, Shape, Surface};
use super::names::{Label, Names, Role};
use super::{ThreeMf, ThreeMfPart};

/// Most components inside each other
const MOST_DEPTH: usize = 64;

/// The build while its objects are put in place
pub(super) struct Build<'a> {
    models: &'a HashMap<Arc<str>, Model>,
    names: &'a Names,
    out: Output<'a>,
    skipped: usize,
    placed: usize,
    triangles: usize,
    /// The meshes with triangles in the object that the build places now, also those of modifiers
    meshes: usize,
    /// The objects around the one being placed, by their files and numbers
    open: Vec<(&'a str, usize)>,
}

enum Output<'a> {
    Placed(Vec<ThreeMfPart>),
    Local {
        parts: Vec<MeshInstance>,
        bases: HashMap<*const Object, Option<Definition>>,
    },
    Seen(Vec<Seen<'a>>),
}

impl Output<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Placed(all) => all.len(),
            Self::Local { parts, .. } => parts.len(),
            Self::Seen(all) => all.len(),
        }
    }

    /// Gives the filament of an object to its meshes, which are those from `first` on
    fn take_slot_of_object(&mut self, first: usize, whole: Option<NonZeroU8>) {
        match self {
            Self::Placed(all) => all[first..].iter_mut().for_each(|part| part.slot = whole),
            Self::Local { .. } => {}
            Self::Seen(all) => {
                for mesh in all[first..].iter_mut().filter_map(|s| s.mesh.as_mut()) {
                    mesh.idle_slot = mesh.slot.filter(|_| mesh.slot != whole);
                    mesh.slot = whole;
                }
            }
        }
    }
}

/// An object that the build comes to, with what it says about it
pub(super) struct Seen<'a> {
    /// Which object of the build it belongs to, from 0
    pub(super) top: usize,
    /// The file and the number of the object
    pub(super) file: &'a Arc<str>,
    pub(super) number: usize,
    pub(super) object: &'a Object,
    /// The name that counts for it
    pub(super) name: &'a str,
    /// None for an object made of others
    pub(super) mesh: Option<SeenMesh<'a>>,
}

/// A mesh that is not put in its place yet
pub(super) struct SeenMesh<'a> {
    model: &'a Model,
    surface: &'a Surface,
    place: Affine,
    /// The filament that a slicer prints it in, if the file chooses one
    pub(super) slot: Option<NonZeroU8>,
    /// Another one that the file gives to it, where no slicer looks
    pub(super) idle_slot: Option<NonZeroU8>,
}

impl<'a> SeenMesh<'a> {
    /// Its triangles in their places without those that cover nothing, and the numbers of the ones
    /// that stayed
    pub(super) fn placed(&self) -> Result<(ColoredTriangles, Vec<usize>), ImportError> {
        let mut kept = Vec::with_capacity(self.surface.triangles.len());
        let keep = |i| kept.push(i);
        let (triangles, _) = placed(self.model, self.surface, self.place, self.place, keep)?;
        Ok((triangles, kept))
    }

    pub(super) fn triangles(&self) -> &'a [Corners] {
        &self.surface.triangles
    }

    /// What a triangle is painted with, if the file has it
    pub(super) fn paint(&self, t: &Corners) -> Option<&'a Paint> {
        let place = self.surface.paints[t.paint?.row()];
        self.model.paint(place)
    }

    /// What the object says about triangles that name no paint
    pub(super) fn default_paint(&self) -> Option<&'a Paint> {
        self.model.paint(self.surface.default_paint?)
    }

    pub(super) fn appearance(&self) -> MeshAppearance {
        self.model.appearance(self.surface)
    }
}

struct Definition {
    basis: Basis,
    local: Affine,
    mesh: ColoredMesh,
    appearance: MeshAppearance,
}

/// One local unit for all copies, so kernel tolerances apply at the first copy's size
struct Basis {
    definition: usize,
    scale: f64,
}

impl Basis {
    fn new(definition: usize, at: Affine) -> Self {
        // check_place excludes singular maps. Fold only a common scale beyond
        // rotation rounding, leaving stretches, reflections and unit rotations intact
        const UNIT_BAND: f64 = 2e-6;
        let max = at.x.len().max(at.y.len()).max(at.z.len());
        let min = at.x.len().min(at.y.len()).min(at.z.len());
        let scale = if min > 1. + UNIT_BAND {
            min
        } else if max < 1. - UNIT_BAND {
            max
        } else {
            1.
        };
        Self { definition, scale }
    }

    fn residual(&self, at: Affine) -> Affine {
        let inverse = self.scale.recip();
        Affine {
            x: at.x * inverse,
            y: at.y * inverse,
            z: at.z * inverse,
            origin: at.origin,
        }
    }
}

/// What the objects around a mesh say about it
#[derive(Clone, Copy)]
struct Around<'a> {
    place: Affine,
    /// The file that the object is in
    file: &'a Arc<str>,
    /// Which object of the build it is
    object: usize,
    name: &'a str,
    slot: Option<NonZeroU8>,
}

/// The first name that says something
pub(super) fn first_name<const N: usize>(names: [&str; N]) -> &str {
    names.into_iter().find(|n| !n.is_empty()).unwrap_or("")
}

impl<'a> Build<'a> {
    pub(super) fn new(models: &'a HashMap<Arc<str>, Model>, names: &'a Names) -> Self {
        Self {
            models,
            names,
            out: Output::Placed(Vec::new()),
            skipped: 0,
            placed: 0,
            triangles: 0,
            meshes: 0,
            open: Vec::new(),
        }
    }

    /// Places the items of the first model, or every mesh as it is when there are none
    pub(super) fn place_all(mut self, start: &'a Arc<str>) -> Result<ThreeMf, ImportError> {
        self.walk(start)?;
        let Output::Placed(parts) = self.out else {
            unreachable!()
        };
        if parts.is_empty() {
            return Err(ImportErrorKind::Empty.into());
        }
        Ok(ThreeMf {
            parts,
            skipped: self.skipped,
        })
    }

    pub(super) fn instances(
        mut self,
        start: &'a Arc<str>,
    ) -> Result<(Vec<MeshInstance>, usize), ImportError> {
        self.out = Output::Local {
            parts: Vec::new(),
            bases: HashMap::new(),
        };
        self.walk(start)?;
        let Output::Local { parts, .. } = self.out else {
            unreachable!()
        };
        if parts.is_empty() {
            return Err(ImportErrorKind::Empty.into());
        }
        Ok((parts, self.skipped))
    }

    /// Every object that the build comes to, also those that are no solid material
    pub(super) fn seen(mut self, start: &'a Arc<str>) -> Result<Vec<Seen<'a>>, ImportError> {
        self.out = Output::Seen(Vec::new());
        self.walk(start)?;
        let Output::Seen(all) = self.out else {
            unreachable!()
        };
        Ok(all)
    }

    fn walk(&mut self, start: &'a Arc<str>) -> Result<(), ImportError> {
        let first = &self.models[start];
        let top = |object| Around {
            place: Affine::IDENTITY,
            file: start,
            object,
            name: "",
            slot: None,
        };
        for (i, item) in first.items.iter().enumerate() {
            self.place_whole(top(i), item.object, |build, at| {
                build.place(item, at, start)
            })?;
        }
        if first.items.is_empty() {
            let meshes = first.objects.iter().filter_map(|(n, o)| match &o.shape {
                Shape::Surface(s) => Some((*n, o, s)),
                Shape::Group(_) => None,
            });
            for (i, (number, object, surface)) in meshes.enumerate() {
                self.count()?;
                self.place_whole(top(i), number, |build, at| {
                    build.place_surface(first, number, object, surface, at)
                })?;
            }
        }
        Ok(())
    }

    /// Places an object of the build with all that is in it
    ///
    /// Slicers of the Orca and Bambu family forget the filament of a mesh that is alone in its object,
    /// and take the one of the object
    fn place_whole(
        &mut self,
        at: Around<'a>,
        number: usize,
        place: impl FnOnce(&mut Self, Around<'a>) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        let before = self.out.len();
        self.meshes = 0;
        place(self, at)?;
        if self.meshes == 1 {
            let whole = self.names.objects.get(&number).and_then(|l| l.slot);
            self.out.take_slot_of_object(before, whole);
        }
        Ok(())
    }

    fn count(&mut self) -> Result<(), ImportErrorKind> {
        self.placed += 1;
        if self.placed > MOST_PLACED {
            return Err(ImportErrorKind::TooMany { most: MOST_PLACED });
        }
        Ok(check_budget()?)
    }

    /// Places an object that `r` names in the file `from`
    fn place(
        &mut self,
        r: &'a Reference,
        around: Around<'a>,
        from: &str,
    ) -> Result<(), ImportError> {
        let fault = |kind: ImportErrorKind| kind.on_line(r.line).in_file(from);
        let own = (&*r.file, r.object);
        if self.open.contains(&own) {
            return Err(fault(ImportErrorKind::Cycle));
        }
        if self.open.len() == MOST_DEPTH {
            return Err(fault(ImportErrorKind::TooDeep { most: MOST_DEPTH }));
        }
        self.count().map_err(fault)?;
        let missing = || fault(ImportErrorKind::Missing);
        let model = self.models.get(&r.file).ok_or_else(missing)?;
        let object = model.object(r.object).ok_or_else(missing)?;
        let at = Around {
            place: r.place.then(around.place),
            file: &r.file,
            ..around
        };
        check_place(at.place).map_err(fault)?;
        match &object.shape {
            Shape::Surface(surface) => {
                let placed = self.place_surface(model, r.object, object, surface, at);
                placed.map_err(|e| if e.place.is_none() { fault(e.kind) } else { e })
            }
            Shape::Group(all) => {
                // Core assigns the type to each mesh and ignores it on component groups
                let whole = self.label(r.object);
                let inner = Around {
                    name: first_name([&object.name, whole.map_or("", |l| &l.name), at.name]),
                    slot: whole.and_then(|l| l.slot).or(at.slot),
                    ..at
                };
                if let Output::Seen(all) = &mut self.out {
                    all.push(Seen {
                        top: at.object,
                        file: at.file,
                        number: r.object,
                        object,
                        name: inner.name,
                        mesh: None,
                    });
                }
                self.open.push(own);
                for c in all {
                    self.place(c, inner, &r.file)?;
                }
                self.open.pop();
                Ok(())
            }
        }
    }

    /// What the names say about an object, if the build places it
    fn label(&self, number: usize) -> Option<&'a Label> {
        let label = self.names.objects.get(&number);
        label.filter(|_| self.open.is_empty())
    }

    /// What the names say about a mesh in the object that the build places
    ///
    /// Slicers only name objects of the build. The same object inside another one is a part of that
    /// one, and what it is called or printed in by itself does not count there
    fn role(&self, number: usize) -> Option<&'a Role> {
        // a mesh that is placed by itself has its own number for both
        let object = self.open.first().map_or(number, |(_, n)| *n);
        self.names.parts.get(&(object, number))
    }

    fn place_surface(
        &mut self,
        model: &'a Model,
        number: usize,
        object: &'a Object,
        surface: &'a Surface,
        at: Around<'a>,
    ) -> Result<(), ImportError> {
        let whole = self.label(number);
        let role = self.role(number);
        let slot = role.and_then(|r| r.label.slot).or(at.slot);
        self.meshes += usize::from(!surface.triangles.is_empty());
        let is_solid = object.is_solid && role.is_none_or(|r| r.is_solid);
        if !is_solid && !matches!(self.out, Output::Seen(_)) {
            self.skipped += 1;
            return Ok(());
        }
        self.triangles += surface.triangles.len();
        if self.triangles > MOST_TRIANGLES {
            let most = MOST_TRIANGLES;
            return Err(ImportErrorKind::TooMany { most }.into());
        }
        let name = first_name([
            &object.name,
            role.map_or("", |r| &r.label.name),
            whole.map_or("", |l| &l.name),
            at.name,
        ]);
        match &mut self.out {
            Output::Seen(all) => all.push(Seen {
                top: at.object,
                file: at.file,
                number,
                object,
                name,
                mesh: Some(SeenMesh {
                    model,
                    surface,
                    place: at.place,
                    slot,
                    idle_slot: None,
                }),
            }),
            Output::Local { parts, bases } => {
                let next = bases.len();
                let cached = match bases.entry(std::ptr::from_ref(object)) {
                    Entry::Vacant(entry) => {
                        let basis = Basis::new(next, at.place);
                        let k = basis.scale;
                        let map = Affine::scale(k, k, k, ORIGIN);
                        let (triangles, _) = placed(model, surface, map, at.place, |_| {})?;
                        let definition = if triangles.is_empty() {
                            None
                        } else {
                            let (mesh, local) = triangles.finish_local()?;
                            Some(Definition {
                                basis,
                                local,
                                mesh,
                                appearance: model.appearance(surface),
                            })
                        };
                        entry.insert(definition)
                    }
                    Entry::Occupied(entry) => {
                        // include corners of collapsed triangles, even for an empty definition
                        for t in &surface.triangles {
                            world_points(t.points.map(|i| surface.points[i as usize]), at.place)?;
                        }
                        entry.into_mut()
                    }
                };
                let Some(Definition {
                    basis,
                    local,
                    mesh,
                    appearance,
                }) = cached
                else {
                    self.skipped += 1;
                    return Ok(());
                };
                let place = local.then(basis.residual(at.place));
                if *local != Affine::IDENTITY
                    && mesh
                        .mesh()
                        .points()
                        .iter()
                        .any(|&p| !place.point(p).is_in_reach())
                {
                    return Err(ShapeError::from(OutOfReach).into());
                }
                parts.push(MeshInstance {
                    definition: basis.definition,
                    name: name.into(),
                    appearance: *appearance,
                    collapsed: surface.triangles.len() - mesh.mesh().triangles().len(),
                    mesh: mesh.clone(),
                    place,
                    axes: MeshAxes::Matrix,
                });
            }
            Output::Placed(parts) => {
                let (triangles, paint) = placed(model, surface, at.place, at.place, |_| {})?;
                if triangles.is_empty() {
                    self.skipped += 1;
                    return Ok(());
                }
                let material = paint.map(|p| p.name.as_str()).filter(|n| !n.is_empty());
                parts.push(ThreeMfPart {
                    name: name.into(),
                    object: at.object,
                    color: paint.map(|p| p.color),
                    material: material.map(str::to_owned),
                    slot,
                    mesh: triangles.finish()?,
                });
            }
        }
        Ok(())
    }
}

fn world_points(corners: [V3; 3], world: Affine) -> Result<[V3; 3], ImportError> {
    let positions = corners.map(|p| world.point(p));
    if let Some(&far) = positions.iter().find(|p| !p.is_in_reach()) {
        return Err(ShapeError {
            kind: OutOfReach,
            place: Some(Place::Space(far)),
        }
        .into());
    }
    Ok(positions)
}

/// The triangles of a surface at a place with the paint of its largest area, or nothing if it has
/// none. `keep` gets the number of each triangle that stays
fn placed<'a>(
    model: &'a Model,
    surface: &Surface,
    at: Affine,
    world: Affine,
    mut keep: impl FnMut(usize),
) -> Result<(ColoredTriangles, Option<&'a Paint>), ImportError> {
    let paints: Vec<_> = surface.paints.iter().map(|&p| model.paint(p)).collect();
    let mut areas = vec![0.0; paints.len()];
    let is_mirrored = at.mirrors();
    let mut out = ColoredTriangles::default();
    for (i, t) in surface.triangles.iter().enumerate() {
        // only triangles are limited over all placements, so a point without one must cost nothing
        let corners = t.points.map(|i| surface.points[i as usize]);
        let positions = world_points(corners, world)?;
        let [a, b, c] = if at == world {
            positions
        } else {
            corners.map(|p| at.point(p))
        };
        let turned = if is_mirrored { [a, c, b] } else { [a, b, c] };
        let row = t.paint.map(|p| p.row());
        let color = row.and_then(|r| paints[r]).map(|p| p.color);
        if out.push(turned, color) {
            keep(i);
            if let Some(row) = row {
                areas[row] += (b - a).cross(c - a).len();
            }
        }
    }
    Ok((out, largest(&paints, &areas)))
}

/// The color of the largest area, with the name that most of it has
fn largest<'a>(paints: &[Option<&'a Paint>], areas: &[f64]) -> Option<&'a Paint> {
    // two entries may hold one color, and two of these may have one name
    let mut colors: HashMap<Color, f64> = HashMap::new();
    let mut names: HashMap<&Paint, f64> = HashMap::new();
    let found = || {
        paints
            .iter()
            .zip(areas)
            .filter_map(|(p, a)| Some(((*p)?, a)))
    };
    for (paint, area) in found() {
        *colors.entry(paint.color).or_default() += area;
        *names.entry(paint).or_default() += area;
    }
    let mut best = None;
    let mut most = (0.0, 0.0);
    for (paint, _) in found() {
        let share = (colors[&paint.color], names[paint]);
        if share > most {
            (most, best) = (share, Some(paint));
        }
    }
    best
}
