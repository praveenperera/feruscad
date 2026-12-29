//! Solids as a GLB file, for a page or a phone that shows them

mod text;

use std::collections::HashMap;
use std::ptr;

use feruscad_kernel::{
    Color, FileError, FileMesh, Id, Limit, Mesh as TriangleMesh, Painted, Place, PlaceOrder,
    Placement, ShapeError, ShapeErrorKind, Side, Solid, V3, in_parallel, join_in_file, limit_now,
    v3,
};
use thiserror::Error;

use super::chunks::MOST_TEXT;
use super::normals::corner_normals;
use super::{MOST_GROUPS, from_file, triangle_cover};
use crate::step::{StepChild, StepGroup};
use crate::{FileUnit, MOST_BYTES, MOST_TRIANGLES, PartName};

use text::{Accessor, Material, Mesh, Node, Primitive, Text};

/// What a triangle without a color of its own looks like, a light gray
const UNPAINTED: Color = Color {
    red: 200,
    green: 200,
    blue: 200,
};

/// Why shapes cannot be written as a GLB file
#[derive(Clone, Copy, Debug, PartialEq, Error)]
pub enum GlbWriteError {
    /// No part to write, or only groups without any
    #[error("there is no part to write")]
    Empty,
    /// Two surfaces of a part share an edge or lie in one place there, once coordinates are rounded to 32 bits, so
    /// the part in the file would not be closed
    #[error(
        "a wall, a slit or an edge is too thin for the 32-bit numbers of a GLB file, near ({}, {}, {})",
        .0.x, .0.y, .0.z
    )]
    TooThin(V3),
    /// A part that no file with 32-bit numbers can hold, such as one with a wall that rounding presses flat
    #[error("in a file, {0}")]
    Unsound(FileError),
    /// A part goes to a place beyond [`REACH`](feruscad_kernel::REACH), or to one that is no number
    #[error("a part lies more than 1 km from the origin")]
    OutOfReach,
    /// More triangles over all placed parts than a reader accepts
    #[error("the parts have {triangles} triangles, and a file takes at most {most}")]
    TooManyTriangles {
        /// How many there are, with those of every copy
        triangles: usize,
        /// The most that a file takes
        most: usize,
    },
    /// More placed parts than a reader accepts, where one of several colors counts once for each
    #[error("there are {parts} parts and colors on them, and a file takes at most {most}")]
    TooManyParts {
        /// How many there are, with every copy
        parts: usize,
        /// The most that a file takes
        most: usize,
    },
    /// More bytes than a reader accepts
    #[error("the file would have {bytes} bytes, and at most {most} are read")]
    TooLong {
        /// How long it would be
        bytes: usize,
        /// The most that is read
        most: usize,
    },
    /// The budget is used up
    #[error(transparent)]
    OverBudget(#[from] Limit),
}

impl From<FileError> for GlbWriteError {
    fn from(e: FileError) -> Self {
        match e {
            FileError::OverBudget(limit) => Self::OverBudget(limit),
            _ => Self::Unsound(e),
        }
    }
}

/// A finished GLB file, and what is in it
#[derive(Clone, Debug, PartialEq)]
pub struct GlbFile {
    bytes: Vec<u8>,
    /// Placed parts, with every copy
    pub parts: usize,
    /// Different shapes. Copies share theirs
    pub meshes: usize,
    /// Triangles of all placed parts, with those of every copy
    pub triangles: usize,
    /// Different colors
    pub colors: usize,
}

impl GlbFile {
    /// The contents, for a file that ends in `.glb`
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The same as [`bytes`](Self::bytes), without a copy
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Solids as a GLB file, the binary form of glTF 2.0, for a page, a phone or a program that renders
///
/// The file is in meters with y up, as the format wants it, and the front of a model, which looks along -y, faces the
/// viewer. [`read_glb`](crate::read_glb) turns both back. Groups and parts are nodes with their names and
/// places. A part that is at several places, or several parts that borrow the same shape, share one mesh. A single part
/// that stays where it is has no group around it, and groups without any part are left out
///
/// Each corner has the direction of its surface: round faces look round, and edges stay sharp. Faces have the colors
/// of their paint as plain materials, and those without any are light gray
///
/// Whatever comes out can be read again: each mesh is closed, and nothing is beyond the limits of the reader
pub fn write_glb(group: &StepGroup) -> Result<GlbFile, GlbWriteError> {
    let mut plan = Plan::default();
    let root = plan.group(group).ok_or(GlbWriteError::Empty)?;
    let shapes: Vec<Shape> = in_parallel(&plan.shapes, |shown| Shape::of(shown.paint))
        .into_iter()
        .collect::<Result<_, _>>()?;
    let placed = || plan.shapes.iter().zip(&shapes);
    let total = |size: fn(&Shape) -> usize| -> usize {
        placed().map(|(shown, s)| shown.copies * size(s)).sum()
    };
    let triangles = total(Shape::triangle_count);
    if triangles > MOST_TRIANGLES {
        let most = MOST_TRIANGLES;
        return Err(GlbWriteError::TooManyTriangles { triangles, most });
    }
    let pieces = total(|s| s.groups.len());
    if pieces > MOST_GROUPS {
        let most = MOST_GROUPS;
        return Err(GlbWriteError::TooManyParts {
            parts: pieces,
            most,
        });
    }

    let mut nodes = Vec::new();
    let is_alone = matches!(&root.children[..], [only] if only.place == Placement::STILL
        && matches!(only.what, What::Shape(_)));
    match root.children.first() {
        Some(only) if is_alone => only.write(&mut nodes),
        _ => root.write(group.name.clone(), Placement::STILL, &mut nodes),
    };
    nodes[0].check_reach(&nodes, &shapes, from_file(FileUnit::Meter))?;
    let mut out = Contents::default();
    let meshes = placed().map(|(shown, s)| out.mesh(shown.name, s)).collect();
    let (parts, meshes_count) = (total(|_| 1), shapes.len());
    let colors = out.materials.len();
    let bytes = out.into_file(&group.name, nodes, meshes)?;
    Ok(GlbFile {
        bytes,
        parts,
        meshes: meshes_count,
        triangles,
        colors,
    })
}

/// A shape that some part of the file has
struct Shown<'a> {
    /// The name of the first part that has it
    name: &'a PartName,
    paint: &'a Painted,
    /// How many placed parts have it
    copies: usize,
}

/// The shapes that the parts have, each once
#[derive(Default)]
struct Plan<'a> {
    shapes: Vec<Shown<'a>>,
}

/// A group with something in it
struct Group {
    children: Vec<Placed>,
}

/// Something in a group
struct Placed {
    name: PartName,
    place: Placement,
    what: What,
}

enum What {
    /// A shape by its number
    Shape(usize),
    Group(Group),
}

impl<'a> Plan<'a> {
    /// The group with everything in it, or nothing where no part is
    fn group(&mut self, group: &'a StepGroup<'a>) -> Option<Group> {
        let mut children = Vec::new();
        for child in &group.children {
            match child {
                StepChild::Part(part) => {
                    for &place in &part.places {
                        children.push(Placed {
                            name: part.name.clone(),
                            place,
                            what: What::Shape(self.shape(&part.name, part.shape)),
                        });
                    }
                }
                StepChild::Kept(part) => {
                    for copy in &part.copies {
                        children.push(Placed {
                            name: part.name.clone(),
                            place: copy.place,
                            what: What::Shape(self.shape(&part.name, part.shape)),
                        });
                    }
                }
                StepChild::Group(inner, place)
                | StepChild::KeptGroup {
                    group: inner,
                    place,
                    ..
                } => {
                    if let Some(found) = self.group(inner) {
                        children.push(Placed {
                            name: inner.name.clone(),
                            place: *place,
                            what: What::Group(found),
                        });
                    }
                }
            }
        }
        (!children.is_empty()).then_some(Group { children })
    }

    /// The number of a shape for one more part that has it
    fn shape(&mut self, name: &'a PartName, paint: &'a Painted) -> usize {
        let known = self.shapes.iter().position(|s| ptr::eq(s.paint, paint));
        let number = known.unwrap_or(self.shapes.len());
        match self.shapes.get_mut(number) {
            Some(shown) => shown.copies += 1,
            None => self.shapes.push(Shown {
                name,
                paint,
                copies: 1,
            }),
        }
        number
    }
}

impl Group {
    /// Adds a node with all that is in the group, and gives its number
    fn write(&self, name: PartName, place: Placement, nodes: &mut Vec<Node>) -> usize {
        let number = nodes.len();
        nodes.push(Node::group(&name, place));
        let children = self.children.iter().map(|c| c.write(nodes)).collect();
        nodes[number].children = children;
        number
    }
}

impl Placed {
    fn write(&self, nodes: &mut Vec<Node>) -> usize {
        match &self.what {
            What::Shape(shape) => {
                nodes.push(Node::part(&self.name, self.place, *shape));
                nodes.len() - 1
            }
            What::Group(group) => group.write(self.name.clone(), self.place, nodes),
        }
    }
}

/// A place or a direction of a model as the file has it: y is up, and what faced the front looks along z
fn upright(p: V3) -> V3 {
    v3(p.x, p.z, -p.y)
}

/// A place in millimeters as the file has it, in meters
fn in_file(p: V3) -> V3 {
    // by a division, which gives the number that is nearest to the decimal one
    let p = upright(p);
    v3(p.x / 1000.0, p.y / 1000.0, p.z / 1000.0)
}

/// Three numbers of 32 bits, with one zero
fn short(p: V3) -> [f32; 3] {
    [p.x, p.y, p.z].map(|x| x as f32 + 0.0)
}

/// A solid as the file has it: closed triangles that face outward, by their colors
struct Shape {
    groups: Vec<Colored>,
}

/// The triangles of one color
struct Colored {
    color: Color,
    corners: Vec<Corner>,
    /// The number of a corner for each corner of each triangle
    order: Vec<u32>,
}

/// A place and the direction of the surface there. A place on an edge has one for each side of it
#[derive(Clone, Copy)]
struct Corner {
    place: [f32; 3],
    normal: [f32; 3],
}

impl Corner {
    /// Corners are one where all of their bits are
    fn key(self) -> [u32; 6] {
        let [x, y, z] = self.place.map(f32::to_bits);
        let [u, v, w] = self.normal.map(f32::to_bits);
        [x, y, z, u, v, w]
    }
}

impl Shape {
    fn of(paint: &Painted) -> Result<Self, GlbWriteError> {
        limit_now().map_or(Ok(()), Err)?;
        let s = paint.solid();
        let count = s.triangle_count();
        if count > MOST_TRIANGLES {
            return Err(GlbWriteError::TooManyTriangles {
                triangles: count,
                most: MOST_TRIANGLES,
            });
        }
        // meters and millimeters lose precision at different places
        FileMesh::new([s])?;
        check_meter_mesh(s)?;
        let normals = corner_normals(s);
        limit_now().map_or(Ok(()), Err)?;
        let colors = paint.triangle_colors();

        let mut groups: Vec<Colored> = Vec::new();
        let mut known: HashMap<(usize, [u32; 6]), u32> = HashMap::with_capacity(count);
        for t in s.triangles() {
            let color = colors[t].unwrap_or(UNPAINTED);
            let number = groups.iter().position(|g| g.color == color);
            let number = number.unwrap_or_else(|| {
                groups.push(Colored {
                    color,
                    corners: Vec::new(),
                    order: Vec::new(),
                });
                groups.len() - 1
            });
            let group = &mut groups[number];
            for h in t.sides() {
                let corner = Corner {
                    place: short(in_file(s.points()[s.corners()[h]])),
                    normal: short(upright(normals[h])),
                };
                let next = group.corners.len() as u32;
                let i = *known.entry((number, corner.key())).or_insert(next);
                if i == next {
                    group.corners.push(corner);
                }
                group.order.push(i);
            }
        }
        Ok(Self { groups })
    }

    fn triangle_count(&self) -> usize {
        self.groups.iter().map(|g| g.order.len() / 3).sum()
    }
}

/// Checks the solid after rounding in meters and converting back to millimeters
fn check_meter_mesh(s: &Solid) -> Result<(), GlbWriteError> {
    let number = |h: Side| s.corners()[h].row() as u32;
    let joined = join_in_file(
        s.points().iter().map(|&p| in_file(p)),
        s.triangles().map(|t| t.sides().map(number)),
        PlaceOrder::Given,
    );
    if joined.triangles.len() != s.triangle_count() {
        return Err(FileError::FlatTriangle.into());
    }
    let back = from_file(FileUnit::Meter);
    let points = joined.points.into_iter().map(|p| back.point(p)).collect();
    let fault = |error: ShapeError| match (error.kind, error.place) {
        (ShapeErrorKind::OutOfReach, _) => GlbWriteError::OutOfReach,
        (ShapeErrorKind::OverBudget(limit), _) => GlbWriteError::OverBudget(limit),
        (ShapeErrorKind::Open, Some(Place::Space(at))) => GlbWriteError::TooThin(at),
        _ => GlbWriteError::Unsound(FileError::FoldedTriangles),
    };
    let mesh = TriangleMesh::new(points, joined.triangles).map_err(fault)?;
    if mesh
        .places()
        .any(|[a, b, c]| (b - a).cross(c - a).len() == 0.0)
        || !mesh.places().any(|t| triangle_cover(t).1)
    {
        return Err(FileError::FlatTriangle.into());
    }
    mesh.to_solid().map_err(fault)?;
    Ok(())
}

/// The numbers of the file and the entries that lead to them
#[derive(Default)]
struct Contents {
    /// Places and directions, 12 bytes each
    corners: Vec<u8>,
    /// Numbers of corners. Each run begins at a multiple of 4 bytes
    order: Vec<u8>,
    accessors: Vec<Accessor>,
    materials: Vec<Material>,
    colors: HashMap<Color, usize>,
}

impl Contents {
    fn mesh(&mut self, name: &PartName, shape: &Shape) -> Mesh {
        let primitives = shape.groups.iter().map(|g| self.primitive(g)).collect();
        Mesh::new(name, primitives)
    }

    fn primitive(&mut self, group: &Colored) -> Primitive {
        let material = *self.colors.entry(group.color).or_insert_with(|| {
            self.materials.push(Material::plain(group.color));
            self.materials.len() - 1
        });
        let count = group.corners.len();
        let places = Accessor::places(self.corners.len(), group.corners.iter().map(|c| c.place));
        self.add_corners(group.corners.iter().map(|c| c.place));
        let normals = Accessor::normals(self.corners.len(), count);
        self.add_corners(group.corners.iter().map(|c| c.normal));

        // the largest number of 16 bits starts a new strip, so no corner may have it
        let is_short = count <= usize::from(u16::MAX);
        let order = Accessor::order(self.order.len(), group.order.len(), is_short);
        if is_short {
            let numbers = group.order.iter();
            self.order
                .extend(numbers.flat_map(|&i| (i as u16).to_le_bytes()));
            self.order.resize(self.order.len().next_multiple_of(4), 0);
        } else {
            self.order
                .extend(group.order.iter().flat_map(|i| i.to_le_bytes()));
        }
        let first = self.accessors.len();
        self.accessors.extend([places, normals, order]);
        Primitive::new([first, first + 1, first + 2], material)
    }

    fn add_corners(&mut self, rows: impl Iterator<Item = [f32; 3]>) {
        self.corners
            .extend(rows.flatten().flat_map(f32::to_le_bytes));
    }

    /// The header and the two chunks, each filled up to a multiple of 4 bytes
    fn into_file(
        self,
        name: &PartName,
        nodes: Vec<Node>,
        meshes: Vec<Mesh>,
    ) -> Result<Vec<u8>, GlbWriteError> {
        let (corners, order) = (self.corners, self.order);
        let text = Text {
            nodes,
            meshes,
            materials: self.materials,
            accessors: self.accessors,
        };
        let mut text = text.to_json(name, corners.len(), order.len());
        text.resize(text.len().next_multiple_of(4), b' ');
        if text.len() > MOST_TEXT {
            return Err(GlbWriteError::TooLong {
                bytes: text.len(),
                most: MOST_TEXT,
            });
        }
        let body = corners.len() + order.len();
        let whole = 12 + 8 + text.len() + 8 + body;
        if whole > MOST_BYTES {
            return Err(GlbWriteError::TooLong {
                bytes: whole,
                most: MOST_BYTES,
            });
        }
        let mut out = Vec::with_capacity(whole);
        // all of them are below `MOST_BYTES`, which 32 bits hold
        let word = |n: usize| (n as u32).to_le_bytes();
        out.extend(b"glTF");
        out.extend(word(2));
        out.extend(word(whole));
        out.extend(word(text.len()));
        out.extend(b"JSON");
        out.extend(text);
        out.extend(word(body));
        out.extend(b"BIN\0");
        out.extend(corners);
        out.extend(order);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json, to_value};

    use super::*;

    #[test]
    fn no_corner_has_the_number_that_starts_a_new_strip() {
        let accessor = |count: u32| -> Value {
            let corner = Corner {
                place: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
            };
            let mut out = Contents::default();
            let group = Colored {
                color: UNPAINTED,
                corners: vec![corner; count as usize],
                order: vec![0, 1, count - 1],
            };
            out.primitive(&group);
            let last = &out.order[out.order.len() - 4..];
            let expected = if count <= 65535 {
                // two bytes fill the run up to a multiple of four
                [(count - 1) as u16, 0].map(u16::to_le_bytes).concat()
            } else {
                (count - 1).to_le_bytes().to_vec()
            };
            assert_eq!(last, expected);
            to_value(&out.accessors[2]).unwrap()
        };
        let wanted = |kind: u32| json!({"bufferView": 1, "byteOffset": 0, "componentType": kind, "count": 3, "type": "SCALAR"});
        // the largest number is 65534, 65535 and one more
        assert_eq!(accessor(65_535), wanted(5123));
        assert_eq!(accessor(65_536), wanted(5125));
        assert_eq!(accessor(65_537), wanted(5125));
    }
}
