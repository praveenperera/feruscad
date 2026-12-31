// SPDX-License-Identifier: Apache-2.0
// Assembly record layouts adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c
// Modified for FerusCAD to represent FreeCAD assembly and joint objects in the local object graph.
// Upstream codec: cadmpeg-codec-freecad by the cadmpeg contributors.

//! The objects of a FreeCAD document, each with what it is made from

use feruscad_kernel::{Affine, Color, Placement, V3, v3};

use super::joint::Joint;
use crate::history::sketch::Sketched;
use crate::history::{Finish, PrimitiveKind};

/// The place of an object in the list of a document
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Id(usize);

impl Id {
    /// Its row in the list
    pub(super) fn row(self) -> usize {
        self.0
    }
}

/// Sketcher uses two internally aligned construction diameters.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ellipse {
    pub center: feruscad_kernel::V2,
    pub major: f64,
    pub minor: f64,
    pub vertical: bool,
}

impl Ellipse {
    pub fn angle(self) -> f64 {
        if self.vertical {
            std::f64::consts::FRAC_PI_2
        } else {
            0.
        }
    }
}

/// An object of a document
#[derive(Clone, Debug)]
pub(super) struct Object {
    /// The name that a person reads. Without one, it says what the object is
    pub(super) label: Option<String>,
    pub(super) cache: Option<super::brep::Surface>,
    pub(super) expressions: Vec<(String, String)>,
    pub(super) kind: Kind,
    pub(super) place: Placement,
    /// One that only another object uses is not shown
    pub(super) is_shown: bool,
    pub(super) color: Option<Color>,
}

/// How far a pocket goes
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Depth {
    /// Through everything on both sides of the sketch
    Through {
        /// The cutter extends beyond both faces without an explicit through instruction
        is_inferred: bool,
    },
    /// Through everything on the cutting side of the sketch only
    OneSided { reversed: bool },
    /// So far along the normal of the sketch, or against it below zero
    Blind(f64),
}

/// A coordinate of the model
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Coordinate {
    X,
    Y,
    Z,
}

/// A sketch on the end of a pad, which goes along when a person changes how long the pad is.
/// Otherwise a longer pad would close a pocket in its end
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ride {
    pub(super) pad: Id,
    /// The coordinate along which the pad grows
    pub(super) along: Coordinate,
    /// Where the pad starts there, in mm
    pub(super) start: f64,
    /// Whether it grows toward lower numbers
    pub(super) is_down: bool,
}

/// What a Boolean does with edges between two faces that are one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seams {
    /// It joins the faces
    Merged,
    /// They stay. FreeCAD would also join flat facets of a finished surface that lean a little
    /// against each other, and what comes out is no solid any more
    Kept,
}

/// What an object is
#[derive(Clone, Debug)]
pub(super) enum Kind {
    Sheet(Vec<(String, String)>),
    Loft(Vec<Id>),
    Mirror {
        source: Id,
        base: V3,
        normal: V3,
    },
    Variables(Vec<(String, f64)>),
    Base(super::brep::Surface),
    /// `App::Part`, which holds other objects at its place
    Group {
        origin: Id,
        children: Vec<Id>,
    },
    /// `Assembly::AssemblyObject`, which holds parts and the joints between them
    Assembly {
        origin: Id,
        children: Vec<Id>,
    },
    /// The folder in which an assembly looks for its joints
    JointGroup(Vec<Id>),
    Joint(Joint),
    /// Keeps a part from moving
    Ground(Id),
    /// `PartDesign::Body`: features on top of each other. `tip` is the last one
    Body {
        origin: Id,
        children: Vec<Id>,
        tip: Id,
    },
    Origin([Id; 6]),
    /// A line or a plane of an origin
    Datum(Datum),
    Sketch {
        drawn: Sketched,
        ellipse: Option<Ellipse>,
        /// None for one that stays where it is
        rides: Option<Ride>,
    },
    /// `PartDesign::Pad`. Against the normal below zero
    Pad {
        seams: Seams,
        sketch: Id,
        on: Option<Id>,
        length: f64,
    },
    Pocket {
        seams: Seams,
        sketch: Id,
        on: Id,
        depth: Depth,
    },
    /// `PartDesign::Revolution` around the y axis of the sketch
    Revolution {
        sketch: Id,
        on: Option<Id>,
        degrees: f64,
    },
    Groove {
        sketch: Id,
        on: Id,
        degrees: f64,
    },
    /// `PartDesign::Fillet` or `PartDesign::Chamfer`
    Dressed {
        on: Id,
        edges: Vec<usize>,
        finish: Finish,
    },
    Primitive(PrimitiveKind),
    /// `Part::Extrusion`
    Extrusion {
        sketch: Id,
        length: f64,
    },
    /// `Part::Revolution` around a line
    Turned {
        sketch: Id,
        through: V3,
        along: V3,
        degrees: f64,
    },
    Cut {
        base: Id,
        tool: Id,
        seams: Seams,
    },
    Fuse {
        all: Vec<Id>,
        seams: Seams,
    },
    Common {
        of: [Id; 2],
        seams: Seams,
    },
    /// `Part::Fillet` or `Part::Chamfer`
    Finished {
        of: Id,
        edges: Vec<usize>,
        finish: Finish,
    },
    /// `Part::Feature` with a finished surface, in the text form of Open CASCADE
    Fixed(super::brep::Surface),
}

/// The lines and planes of an origin
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Datum {
    XAxis,
    YAxis,
    ZAxis,
    XyPlane,
    XzPlane,
    YzPlane,
}

impl Datum {
    pub(super) const ALL: [Self; 6] = [
        Self::XAxis,
        Self::YAxis,
        Self::ZAxis,
        Self::XyPlane,
        Self::XzPlane,
        Self::YzPlane,
    ];

    pub(super) fn role(self) -> &'static str {
        match self {
            Self::XAxis => "X_Axis",
            Self::YAxis => "Y_Axis",
            Self::ZAxis => "Z_Axis",
            Self::XyPlane => "XY_Plane",
            Self::XzPlane => "XZ_Plane",
            Self::YzPlane => "YZ_Plane",
        }
    }

    pub(super) fn is_plane(self) -> bool {
        matches!(self, Self::XyPlane | Self::XzPlane | Self::YzPlane)
    }

    /// Where it goes: a line runs along its own x, and a plane faces its own z
    fn place(self) -> Placement {
        let axes = |x: V3, y: V3| Affine {
            x,
            y,
            z: x.cross(y),
            origin: v3(0.0, 0.0, 0.0),
        };
        let (x, y, z) = (v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0));
        let map = match self {
            Self::XAxis | Self::XyPlane => axes(x, y),
            Self::YAxis | Self::YzPlane => axes(y, z),
            Self::ZAxis => axes(z, x * -1.0),
            Self::XzPlane => axes(x, z),
        };
        // the axes above are all square
        Placement::new(map).unwrap_or(Placement::STILL)
    }
}

/// The objects of a document in an order where each one comes after all that it is made from
#[derive(Clone, Debug, Default)]
pub(super) struct Objects {
    entries: Vec<Object>,
    pub(super) comment: String,
}

impl Objects {
    pub(super) fn add(&mut self, object: Object) -> Id {
        self.entries.push(object);
        Id(self.entries.len() - 1)
    }

    /// An object that only another one uses, at the origin
    pub(super) fn add_hidden(&mut self, kind: Kind) -> Id {
        self.add_placed(kind, Placement::STILL)
    }

    pub(super) fn add_placed(&mut self, kind: Kind, place: Placement) -> Id {
        self.add(Object {
            label: None,
            cache: None,
            expressions: Vec::new(),
            kind,
            place,
            is_shown: false,
            color: None,
        })
    }

    /// The axes and planes that every group and body has
    pub(super) fn add_origin(&mut self) -> Id {
        let datums = Datum::ALL.map(|own| self.add_placed(Kind::Datum(own), own.place()));
        self.add_hidden(Kind::Origin(datums))
    }

    pub(super) fn cache(&mut self, id: Id, surface: super::brep::Surface) {
        self.entries[id.row()].cache = Some(surface);
    }

    pub(super) fn bind(&mut self, id: Id, expressions: Vec<(String, String)>) {
        self.entries[id.row()].expressions = expressions;
    }

    pub(super) fn name(&mut self, id: Id, label: String) {
        self.entries[id.0].label = Some(label);
    }

    pub(super) fn show(&mut self, id: Id) {
        self.entries[id.0].is_shown = true;
    }

    pub(super) fn paint(&mut self, id: Id, color: Color) {
        self.entries[id.0].color = Some(color);
    }

    pub(super) fn all(&self) -> impl ExactSizeIterator<Item = (Id, &Object)> {
        self.entries.iter().enumerate().map(|(i, own)| (Id(i), own))
    }

    pub(super) fn get(&self, id: Id) -> &Object {
        &self.entries[id.0]
    }

    pub(super) fn at(&self, row: usize) -> Option<&Object> {
        self.entries.get(row)
    }

    /// Puts more objects into an assembly
    pub(super) fn enclose(&mut self, assembly: Id, more: impl IntoIterator<Item = Id>) {
        if let Kind::Assembly { children, .. } = &mut self.entries[assembly.0].kind {
            children.extend(more);
        }
    }

    /// All from the one with this number on
    pub(super) fn from(&self, first: usize) -> impl Iterator<Item = Id> {
        (first..self.entries.len()).map(Id)
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Takes everything from the object with this number on away again
    pub(super) fn truncate(&mut self, len: usize) {
        self.entries.truncate(len);
    }

    /// Those that a person can change, without the frames around them
    pub(super) fn features_from(&self, first: usize) -> usize {
        self.entries[first..]
            .iter()
            .filter(|own| own.is_feature())
            .count()
    }

    /// Pockets inferred from cutters extending past both faces of the part
    pub(super) fn inferred_pockets_from(&self, first: usize) -> usize {
        let is_inferred = |own: &&Object| {
            let through = Depth::Through { is_inferred: true };
            matches!(own.kind, Kind::Pocket { depth, .. } if depth == through)
        };
        self.entries[first..].iter().filter(is_inferred).count()
    }

    pub(super) fn sketches_from(&self, first: usize) -> impl Iterator<Item = &Sketched> {
        self.entries[first..]
            .iter()
            .filter_map(|own| match &own.kind {
                Kind::Sketch { drawn, .. } => Some(drawn),
                _ => None,
            })
    }
}

impl Object {
    /// Whether it makes or changes a shape from sizes that a person can edit
    fn is_feature(&self) -> bool {
        match self.kind {
            Kind::Group { .. }
            | Kind::Assembly { .. }
            | Kind::JointGroup(_)
            | Kind::Joint(_)
            | Kind::Ground(_)
            | Kind::Body { .. }
            | Kind::Origin(_)
            | Kind::Datum(_)
            | Kind::Sketch { .. }
            | Kind::Sheet(_)
            | Kind::Variables(_)
            | Kind::Base(_)
            | Kind::Fixed(_) => false,
            Kind::Pad { .. }
            | Kind::Pocket { .. }
            | Kind::Revolution { .. }
            | Kind::Groove { .. }
            | Kind::Dressed { .. }
            | Kind::Loft(_)
            | Kind::Mirror { .. }
            | Kind::Primitive(_)
            | Kind::Extrusion { .. }
            | Kind::Turned { .. }
            | Kind::Cut { .. }
            | Kind::Fuse { .. }
            | Kind::Common { .. }
            | Kind::Finished { .. } => true,
        }
    }
}
