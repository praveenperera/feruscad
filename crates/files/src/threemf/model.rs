//! One model file inside a 3MF file

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::num::NonZeroU32;
use std::sync::Arc;

use feruscad_kernel::{Affine, Color, V3, v3};

use crate::MeshAppearance;
use crate::error::{ImportError, ImportErrorKind};
use crate::mesh::MOST_TRIANGLES;
use crate::text::number;
use crate::unit::{FileUnit, check_place};
use crate::xml::{Element, Step, Walk};

use super::{LONGEST_NAME, name_in, path_in_archive};

/// Most placed objects and components
pub(super) const MOST_PLACED: usize = 100_000;
/// Most colors in all lists, as each triangle can name one of its own
const MOST_PAINTS: usize = MOST_TRIANGLES;
/// The namespaces whose content the reader knows, or that carry no shape
const KNOWN: [&str; 3] = [
    "http://schemas.microsoft.com/3dmanufacturing/core/2015/02",
    "http://schemas.microsoft.com/3dmanufacturing/material/2015/02",
    "http://schemas.microsoft.com/3dmanufacturing/production/2015/06",
];

/// What all model files together may still say. An object or a list without content takes a few letters
/// in the file and much more in memory
pub(super) struct Room {
    objects: usize,
    lists: usize,
    paints: usize,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            objects: MOST_PLACED,
            lists: MOST_PLACED,
            paints: MOST_PAINTS,
        }
    }
}

/// Takes one of what is left of `most`
fn take_one(left: &mut usize, most: usize) -> Result<(), ImportErrorKind> {
    let rest = left.checked_sub(1);
    *left = rest.ok_or(ImportErrorKind::TooMany { most })?;
    Ok(())
}

/// One model file, in millimeters. Another file may have another unit, so nothing leaves here
/// without it
#[derive(Default)]
pub(super) struct Model {
    pub(super) scale: f64,
    pub(super) metadata: bool,
    /// In the order of the file, with their numbers
    pub(super) objects: Vec<(usize, Object)>,
    /// Where each number stands in the list
    places: HashMap<usize, usize>,
    /// What the build places
    pub(super) items: Vec<Reference>,
    /// Color lists by their numbers
    palettes: HashMap<usize, Vec<Paint>>,
}

pub(super) struct Object {
    pub(super) name: String,
    /// It is solid material and no support or the like
    pub(super) is_solid: bool,
    pub(super) shape: Shape,
}

/// A mesh or a list of other objects
pub(super) enum Shape {
    Surface(Surface),
    Group(Vec<Reference>),
}

#[derive(Default)]
pub(super) struct Surface {
    /// What paints triangles that name nothing else
    default_paint: Option<PaintPlace>,
    pub(super) points: Vec<V3>,
    pub(super) triangles: Vec<Corners>,
    /// The places in color lists that triangles name
    pub(super) paints: Vec<PaintPlace>,
    /// First and other corners that name different entries, to compare once all lists are read
    comparisons: Vec<[PaintNumber; 2]>,
    /// A triangle names a property without enough information to locate it
    incomplete_paint: bool,
}

/// A triangle by the numbers of its points, which exist
pub(super) struct Corners {
    pub(super) points: [u32; 3],
    pub(super) paint: Option<PaintNumber>,
}

/// A place in the paints of a surface
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PaintNumber(NonZeroU32);

impl PaintNumber {
    /// The number behind the first `count` ones
    fn after(count: usize) -> Option<Self> {
        let number = u32::try_from(count).ok()?.checked_add(1)?;
        NonZeroU32::new(number).map(Self)
    }

    pub(super) fn row(self) -> usize {
        self.0.get() as usize - 1
    }
}

/// An entry in a color list
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PaintPlace {
    list: usize,
    index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Paint {
    pub(super) name: String,
    pub(super) color: Color,
    transparent: bool,
}

/// An object by its file and number, with its place
#[derive(Clone)]
pub(super) struct Reference {
    pub(super) file: Arc<str>,
    pub(super) object: usize,
    pub(super) place: Affine,
    pub(super) line: usize,
}

impl Model {
    pub(super) fn object(&self, number: usize) -> Option<&Object> {
        let place = *self.places.get(&number)?;
        Some(&self.objects[place].1)
    }

    /// The paint at a place. One that no list has gives no color
    pub(super) fn paint(&self, at: PaintPlace) -> Option<&Paint> {
        self.palettes.get(&at.list)?.get(at.index)
    }

    /// Only plain color and base material entries resolve to paints. Other properties
    /// can carry texture coordinates, so unequal indices alone do not imply a gradient
    pub(super) fn appearance(&self, surface: &Surface) -> MeshAppearance {
        let mut changes = MeshAppearance {
            non_plain: surface.incomplete_paint,
            ..MeshAppearance::default()
        };
        // add_triangle already resolves an inherited default and records all referenced corners
        for &place in &surface.paints {
            if let Some(paint) = self.paint(place) {
                changes.transparent |= paint.transparent;
                changes.named_material |=
                    !paint.name.is_empty() && paint.name.parse::<Color>().ok() != Some(paint.color);
            } else {
                changes.non_plain = true;
            }
        }
        let paint = |number: PaintNumber| self.paint(surface.paints[number.row()]);
        changes.gradients = surface.comparisons.iter().any(|&[first, other]| {
            paint(first)
                .zip(paint(other))
                .is_some_and(|(a, b)| a.color != b.color)
        });
        changes
    }

    /// Every object that an item or a component names
    pub(super) fn references(&self) -> impl Iterator<Item = &Reference> {
        let groups = self.objects.iter().filter_map(|(_, o)| match &o.shape {
            Shape::Group(all) => Some(all),
            Shape::Surface(_) => None,
        });
        groups.flatten().chain(&self.items)
    }

    pub(super) fn read(text: &str, path: &Arc<str>, room: &mut Room) -> Result<Self, ImportError> {
        let mut walk = Walk::new(text);
        let mut reader = Reader {
            path,
            room,
            scale: 1.0,
            model: Self::default(),
            open: None,
            palette: None,
            references: 0,
        };
        loop {
            match walk.next()? {
                Step::Open(e) => reader.open(&walk, &e)?,
                Step::Close { .. } => reader.close(&walk)?,
                Step::End => break,
            }
        }
        if walk.is_blank() {
            return Err(ImportErrorKind::BadSyntax.on_line(1));
        }
        Ok(reader.model)
    }
}

/// An object whose element is still open
struct OpenObject {
    /// Open elements around it
    depth: usize,
    number: usize,
    name: String,
    is_solid: bool,
    surface: Surface,
    known: HashMap<PaintPlace, PaintNumber>,
    group: Vec<Reference>,
}

struct Reader<'a> {
    path: &'a Arc<str>,
    room: &'a mut Room,
    /// Millimeters in the unit of the file
    scale: f64,
    model: Model,
    open: Option<OpenObject>,
    /// The number of the color list that came last
    palette: Option<usize>,
    /// Components and items so far
    references: usize,
}

impl Reader<'_> {
    fn open(&mut self, walk: &Walk<'_>, e: &Element<'_>) -> Result<(), ImportError> {
        let syntax = || e.fault(ImportErrorKind::BadSyntax);
        if walk.depth() == 1 {
            if e.name() != "model" {
                return Err(syntax());
            }
            check_extensions(e)?;
            self.scale = unit(e)?.millimeters();
            self.model.scale = self.scale;
            return Ok(());
        }
        match e.name() {
            "metadata" | "metadatagroup" => {
                self.model.metadata = true;
                Ok(())
            }
            "triangle" if walk.is_inside(&["triangles", "triangle"]) => {
                self.open.as_mut().ok_or_else(syntax)?.add_triangle(e)
            }
            "vertex" if walk.is_inside(&["vertices", "vertex"]) => {
                let object = self.open.as_mut().ok_or_else(syntax)?;
                object.add_point(e, self.scale)
            }
            "object" if walk.is_inside(&["resources", "object"]) => {
                if self.open.is_some() {
                    return Err(syntax());
                }
                take_one(&mut self.room.objects, MOST_PLACED).map_err(|kind| e.fault(kind))?;
                self.open = Some(OpenObject::new(e, walk.depth() - 1)?);
                Ok(())
            }
            "component" if walk.is_inside(&["components", "component"]) => {
                let reference = self.reference(e)?;
                let object = self.open.as_mut().ok_or_else(syntax)?;
                object.group.push(reference);
                Ok(())
            }
            "item" if walk.is_inside(&["build", "item"]) => {
                let reference = self.reference(e)?;
                self.model.items.push(reference);
                Ok(())
            }
            "colorgroup" | "basematerials"
                if walk.is_inside(&["resources", "colorgroup"])
                    || walk.is_inside(&["resources", "basematerials"]) =>
            {
                take_one(&mut self.room.lists, MOST_PLACED).map_err(|kind| e.fault(kind))?;
                let number = e.index("id")?;
                match self.model.palettes.entry(number) {
                    Entry::Occupied(_) => return Err(syntax()),
                    Entry::Vacant(place) => place.insert(Vec::new()),
                };
                self.palette = Some(number);
                Ok(())
            }
            // only a list among the resources is one, so an entry anywhere else does not belong to the
            // last of them
            "color" if walk.is_inside(&["resources", "colorgroup", "color"]) => {
                self.add_paint(e, "color")
            }
            "base" if walk.is_inside(&["resources", "basematerials", "base"]) => {
                self.add_paint(e, "displaycolor")
            }
            _ => Ok(()),
        }
    }

    fn close(&mut self, walk: &Walk<'_>) -> Result<(), ImportError> {
        let Some(object) = self.open.take_if(|o| o.depth == walk.depth()) else {
            return Ok(());
        };
        let number = object.number;
        let shape = object.shape().map_err(|kind| walk.fault(kind))?;
        let place = self.model.objects.len();
        if self.model.places.insert(number, place).is_some() {
            return Err(walk.fault(ImportErrorKind::BadSyntax));
        }
        self.model.objects.push((number, shape));
        Ok(())
    }

    fn reference(&mut self, e: &Element<'_>) -> Result<Reference, ImportError> {
        self.references += 1;
        if self.references > MOST_PLACED {
            return Err(e.fault(ImportErrorKind::TooMany { most: MOST_PLACED }));
        }
        let mut place = match e.text("transform")? {
            Some(text) => transform(&text).map_err(|kind| e.fault(kind))?,
            None => Affine::IDENTITY,
        };
        place.origin = place.origin * self.scale;
        // the production extension names another file in an attribute with a prefix of its own
        let file = match e.local_text("path")? {
            // no file in the archive has a longer name
            Some(path) if path.len() > LONGEST_NAME + 1 => {
                return Err(e.fault(ImportErrorKind::Missing));
            }
            Some(path) => path_in_archive(&path),
            None => self.path.clone(),
        };
        Ok(Reference {
            file,
            object: e.index("objectid")?,
            place,
            line: e.line(),
        })
    }

    fn add_paint(&mut self, e: &Element<'_>, key: &str) -> Result<(), ImportError> {
        let syntax = || e.fault(ImportErrorKind::BadSyntax);
        let list = self.palette.ok_or_else(syntax)?;
        take_one(&mut self.room.paints, MOST_PAINTS).map_err(|kind| e.fault(kind))?;
        let (color, transparent) = e
            .text(key)?
            .and_then(|text| color(text.trim()))
            .ok_or_else(syntax)?;
        let paint = Paint {
            name: name_in(e, "name")?,
            color,
            transparent,
        };
        self.model.palettes.entry(list).or_default().push(paint);
        Ok(())
    }
}

impl OpenObject {
    fn new(e: &Element<'_>, depth: usize) -> Result<Self, ImportError> {
        let number = e.index("id")?;
        if number == 0 {
            return Err(e.fault(ImportErrorKind::BadNumber));
        }
        let paint = match e.count("pid")? {
            Some(list) => Some(PaintPlace {
                list,
                index: e.count("pindex")?.unwrap_or(0),
            }),
            None => None,
        };
        Ok(Self {
            depth,
            number,
            name: name_in(e, "name")?,
            is_solid: e.text("type")?.is_none_or(|kind| kind == "model"),
            surface: Surface {
                default_paint: paint,
                ..Surface::default()
            },
            known: HashMap::new(),
            group: Vec::new(),
        })
    }

    fn add_point(&mut self, e: &Element<'_>, scale: f64) -> Result<(), ImportError> {
        const MOST_POINTS: usize = 3 * MOST_TRIANGLES;
        if self.surface.points.len() == MOST_POINTS {
            return Err(e.fault(ImportErrorKind::TooMany { most: MOST_POINTS }));
        }
        let p = v3(e.number("x")?, e.number("y")?, e.number("z")?);
        self.surface.points.push(p * scale);
        Ok(())
    }

    fn add_triangle(&mut self, e: &Element<'_>) -> Result<(), ImportError> {
        if self.surface.triangles.len() == MOST_TRIANGLES {
            let most = MOST_TRIANGLES;
            return Err(e.fault(ImportErrorKind::TooMany { most }));
        }
        let corner = |key| {
            let number = e.index(key)?;
            u32::try_from(number).map_err(|_| e.fault(ImportErrorKind::Missing))
        };
        let points = [corner("v1")?, corner("v2")?, corner("v3")?];
        let paint = self.triangle_paint(e)?;
        self.surface.triangles.push(Corners { points, paint });
        Ok(())
    }

    fn triangle_paint(&mut self, e: &Element<'_>) -> Result<Option<PaintNumber>, ImportError> {
        let default = self.surface.default_paint;
        let pid = e.count("pid")?;
        let p1 = e.count("p1")?;
        let indices = [e.count("p2")?, e.count("p3")?];
        let Some(list) = pid.or(default.map(|p| p.list)) else {
            // No properties at all is a valid unpainted triangle.
            self.surface.incomplete_paint |= p1.is_some() || indices != [None; 2];
            return Ok(None);
        };

        let too_many = || {
            let most = MOST_TRIANGLES;
            e.fault(ImportErrorKind::TooMany { most })
        };
        // Explicit corners belong to the triangle's list even when only the object
        // supplies a display color. Keep their opacity and material labels.
        let mut others = [None; 2];
        for (other, index) in others.iter_mut().zip(indices) {
            if let Some(index) = index {
                let place = PaintPlace { list, index };
                *other = Some(self.number_of(place).ok_or_else(too_many)?);
            }
        }
        let first = match (p1, default) {
            (Some(index), _) => PaintPlace { list, index },
            (None, Some(paint)) if paint.list == list => paint,
            (None, fallback) => {
                // The object index cannot be transferred to a different list or
                // compared with its entries to infer a gradient.
                self.surface.incomplete_paint = true;
                return fallback
                    .map(|p| self.number_of(p).ok_or_else(too_many))
                    .transpose();
            }
        };
        let number = self.number_of(first).ok_or_else(too_many)?;
        for other in others.into_iter().flatten() {
            if other != number {
                self.surface.comparisons.push([number, other]);
            }
        }
        Ok(Some(number))
    }

    fn number_of(&mut self, place: PaintPlace) -> Option<PaintNumber> {
        match self.known.entry(place) {
            Entry::Occupied(known) => Some(*known.get()),
            Entry::Vacant(new) => {
                let number = PaintNumber::after(self.surface.paints.len())?;
                self.surface.paints.push(place);
                Some(*new.insert(number))
            }
        }
    }

    fn shape(self) -> Result<Object, ImportErrorKind> {
        let shape = if self.group.is_empty() {
            let count = self.surface.points.len();
            let mut corners = self.surface.triangles.iter().flat_map(|t| t.points);
            if corners.any(|c| c as usize >= count) {
                return Err(ImportErrorKind::Missing);
            }
            Shape::Surface(self.surface)
        } else {
            if !self.surface.triangles.is_empty() {
                return Err(ImportErrorKind::BadSyntax);
            }
            Shape::Group(self.group)
        };
        Ok(Object {
            name: self.name,
            is_solid: self.is_solid,
            shape,
        })
    }
}

/// Fails when the file requires an extension that the reader does not know
fn check_extensions(e: &Element<'_>) -> Result<(), ImportError> {
    let prefixes = e.text("requiredextensions")?.unwrap_or_default();
    for prefix in prefixes.split_whitespace() {
        let space = e.text(&format!("xmlns:{prefix}"))?;
        if !space.is_some_and(|s| KNOWN.contains(&s.as_ref())) {
            return Err(e.fault(ImportErrorKind::Unsupported));
        }
    }
    Ok(())
}

/// The unit of a model file. The format says that one without a unit is in millimeters
fn unit(e: &Element<'_>) -> Result<FileUnit, ImportError> {
    Ok(match e.text("unit")?.as_deref() {
        None | Some("millimeter") => FileUnit::Millimeter,
        Some("micron") => FileUnit::Micron,
        Some("centimeter") => FileUnit::Centimeter,
        Some("inch") => FileUnit::Inch,
        Some("foot") => FileUnit::Foot,
        Some("meter") => FileUnit::Meter,
        Some(_) => return Err(e.fault(ImportErrorKind::BadUnit)),
    })
}

/// Twelve numbers: the images of the three axes and of the origin
fn transform(text: &str) -> Result<Affine, ImportErrorKind> {
    let mut words = text.split_whitespace();
    let mut n = [0.0; 12];
    for x in &mut n {
        let word = words.next().and_then(|word| number(word.as_bytes()));
        *x = word.ok_or(ImportErrorKind::BadNumber)?;
    }
    if words.next().is_some() {
        return Err(ImportErrorKind::BadNumber);
    }
    let m = Affine {
        x: v3(n[0], n[1], n[2]),
        y: v3(n[3], n[4], n[5]),
        z: v3(n[6], n[7], n[8]),
        origin: v3(n[9], n[10], n[11]),
    };
    check_place(m)?;
    Ok(m)
}

/// A color such as `#1E90FF` or `#1E90FF80`, where the last two digits say how solid it looks
fn color(text: &str) -> Option<(Color, bool)> {
    let (color, rest) = text.split_at_checked(7)?;
    let alpha = match rest.len() {
        0 => 255,
        2 if rest.bytes().all(|b| b.is_ascii_hexdigit()) => u8::from_str_radix(rest, 16).ok()?,
        _ => return None,
    };
    Some((color.parse().ok()?, alpha < 255))
}
