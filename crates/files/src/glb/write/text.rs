//! The text of a GLB file that describes the scene, with the names of the format

use feruscad_kernel::{Affine, Color, FileError, Placement, V3, trig, v3};
use serde::Serialize;

use super::{GlbWriteError, Shape, in_file, upright};
use crate::PartName;
use crate::glb::scene::transform;
use crate::glb::triangle_cover;

/// How dull a part looks, from 0 for a mirror to 1. Printed and painted parts have a soft shine
const ROUGHNESS: f64 = 0.55;

/// The view with places and directions
const CORNERS: usize = 0;
/// The view with the numbers of corners
const ORDER: usize = 1;

const FLOAT_32: u32 = 5126;
const UNSIGNED_16: u32 = 5123;
const UNSIGNED_32: u32 = 5125;

/// The lists of a scene
pub(super) struct Text {
    pub(super) nodes: Vec<Node>,
    pub(super) meshes: Vec<Mesh>,
    pub(super) materials: Vec<Material>,
    pub(super) accessors: Vec<Accessor>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Top<'a> {
    asset: Asset,
    scene: usize,
    scenes: [Scene<'a>; 1],
    nodes: &'a [Node],
    meshes: &'a [Mesh],
    materials: &'a [Material],
    accessors: &'a [Accessor],
    buffer_views: [View; 2],
    buffers: [Buffer; 1],
}

#[derive(Serialize)]
struct Asset {
    version: &'static str,
    generator: &'static str,
}

#[derive(Serialize)]
struct Scene<'a> {
    name: &'a str,
    nodes: [usize; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    buffer: usize,
    byte_offset: usize,
    byte_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    byte_stride: Option<usize>,
    target: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Buffer {
    byte_length: usize,
}

impl Text {
    /// The whole text. `corners` and `order` are the bytes of the two views, one behind the other
    pub(super) fn to_json(&self, name: &PartName, corners: usize, order: usize) -> Vec<u8> {
        const VERTICES: u32 = 34962;
        const INDICES: u32 = 34963;
        let views = [
            View {
                buffer: 0,
                byte_offset: 0,
                byte_length: corners,
                byte_stride: Some(12),
                target: VERTICES,
            },
            View {
                buffer: 0,
                byte_offset: corners,
                byte_length: order,
                byte_stride: None,
                target: INDICES,
            },
        ];
        let top = Top {
            asset: Asset {
                version: "2.0",
                generator: "FerusCAD",
            },
            scene: 0,
            scenes: [Scene {
                name: &name.to_string(),
                nodes: [0],
            }],
            nodes: &self.nodes,
            meshes: &self.meshes,
            materials: &self.materials,
            accessors: &self.accessors,
            buffer_views: views,
            buffers: [Buffer {
                byte_length: corners + order,
            }],
        };
        serde_json::to_vec(&top).expect("names and finite numbers are always JSON")
    }
}

/// A group or a part at its place
#[derive(Serialize)]
pub(super) struct Node {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    mesh: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) children: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rotation: Option<[f64; 4]>,
}

impl Node {
    /// A group that still waits for the numbers of what is in it
    pub(super) fn group(name: &PartName, place: Placement) -> Self {
        let (shift, turn) = (place.point(v3(0.0, 0.0, 0.0)), turn_of(place));
        Self {
            name: name.to_string(),
            mesh: None,
            children: Vec::new(),
            translation: Some(numbers(in_file(shift))).filter(|&n| n != [0.0; 3]),
            rotation: Some(turn).filter(|&n| n != [0.0, 0.0, 0.0, 1.0]),
        }
    }

    pub(super) fn part(name: &PartName, place: Placement, mesh: usize) -> Self {
        Self {
            mesh: Some(mesh),
            ..Self::group(name, place)
        }
    }

    /// Checks the encoded positions with the same turns and shifts as the reader
    pub(super) fn check_reach(
        &self,
        nodes: &[Node],
        shapes: &[Shape],
        around: Affine,
    ) -> Result<(), GlbWriteError> {
        let place = transform(None, self.rotation, self.translation)
            .expect("a placement has a unit quaternion");
        let at = place.then(around);
        if let Some(mesh) = self.mesh {
            let mut covers = false;
            for group in &shapes[mesh].groups {
                for corner in &group.corners {
                    let [x, y, z] = corner.place.map(f64::from);
                    if !at.point(v3(x, y, z)).is_in_reach() {
                        return Err(GlbWriteError::OutOfReach);
                    }
                }
                for &tri in group.order.as_chunks::<3>().0 {
                    let places = tri.map(|i| {
                        let [x, y, z] = group.corners[i as usize].place.map(f64::from);
                        at.point(v3(x, y, z))
                    });
                    covers |= triangle_cover(places).1;
                }
            }
            if !covers {
                return Err(FileError::FlatTriangle.into());
            }
        }
        for &child in &self.children {
            nodes[child].check_reach(nodes, shapes, at)?;
        }
        Ok(())
    }
}

/// The three parts of a vector, with one zero
fn numbers(v: V3) -> [f64; 3] {
    [v.x, v.y, v.z].map(|x| x + 0.0)
}

/// The turn of a place as the file has it: the axis times the sine of half the angle, and then its cosine
fn turn_of(place: Placement) -> [f64; 4] {
    let m = place.map();
    let (x, y, z) = (m.x, m.y, m.z);
    // four times the square of each part. The largest one is at least 1, so its root divides well
    let squares = [
        1.0 + x.x - y.y - z.z,
        1.0 - x.x + y.y - z.z,
        1.0 - x.x - y.y + z.z,
        1.0 + x.x + y.y + z.z,
    ];
    let rows = [
        [squares[0], x.y + y.x, z.x + x.z, y.z - z.y],
        [x.y + y.x, squares[1], y.z + z.y, z.x - x.z],
        [z.x + x.z, y.z + z.y, squares[2], x.y - y.x],
        [y.z - z.y, z.x - x.z, x.y - y.x, squares[3]],
    ];
    let largest = (0..4).fold(
        3,
        |best, i| {
            if squares[i] > squares[best] { i } else { best }
        },
    );
    let row = rows[largest];
    let long = row.iter().map(|n| n * n).sum::<f64>().sqrt();
    // a turn and its opposite are the same, so the last part is never below zero
    let long = if row[3] < 0.0 { -long } else { long };
    let [a, b, c, w] = row.map(|n| n / long + 0.0);
    let [a, b, c] = numbers(upright(v3(a, b, c)));
    [a, b, c, w]
}

#[derive(Serialize)]
pub(super) struct Mesh {
    name: String,
    primitives: Vec<Primitive>,
}

impl Mesh {
    pub(super) fn new(name: &PartName, primitives: Vec<Primitive>) -> Self {
        Self {
            name: name.to_string(),
            primitives,
        }
    }
}

/// The triangles of one color
#[derive(Serialize)]
pub(super) struct Primitive {
    attributes: Attributes,
    indices: usize,
    material: usize,
}

#[derive(Serialize)]
struct Attributes {
    #[serde(rename = "POSITION")]
    places: usize,
    #[serde(rename = "NORMAL")]
    normals: usize,
}

impl Primitive {
    /// By the numbers of the accessors with places, directions and the order of the corners
    pub(super) fn new([places, normals, indices]: [usize; 3], material: usize) -> Self {
        Self {
            attributes: Attributes { places, normals },
            indices,
            material,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Accessor {
    buffer_view: usize,
    byte_offset: usize,
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    width: &'static str,
    /// Exactly the numbers of the file, so as 64 bits write them
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<[f64; 3]>,
}

impl Accessor {
    /// Places that start at a byte of their view, with the box around them
    pub(super) fn places(start: usize, places: impl ExactSizeIterator<Item = [f32; 3]>) -> Self {
        let count = places.len();
        let none = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let (low, high) = places.fold(none, |(mut low, mut high), place| {
            for (i, x) in place.into_iter().enumerate() {
                low[i] = low[i].min(x);
                high[i] = high[i].max(x);
            }
            (low, high)
        });
        Self {
            min: Some(low.map(f64::from)),
            max: Some(high.map(f64::from)),
            ..Self::normals(start, count)
        }
    }

    pub(super) fn normals(start: usize, count: usize) -> Self {
        Self {
            buffer_view: CORNERS,
            byte_offset: start,
            component_type: FLOAT_32,
            count,
            width: "VEC3",
            min: None,
            max: None,
        }
    }

    pub(super) fn order(start: usize, count: usize, is_short: bool) -> Self {
        Self {
            buffer_view: ORDER,
            byte_offset: start,
            component_type: if is_short { UNSIGNED_16 } else { UNSIGNED_32 },
            count,
            width: "SCALAR",
            min: None,
            max: None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Material {
    name: String,
    pbr_metallic_roughness: Look,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Look {
    base_color_factor: [f64; 4],
    metallic_factor: f64,
    roughness_factor: f64,
}

impl Material {
    /// A plain color without any metal
    pub(super) fn plain(color: Color) -> Self {
        let Color { red, green, blue } = color;
        let [red, green, blue] = [red, green, blue].map(light);
        Self {
            name: color.to_string(),
            pbr_metallic_roughness: Look {
                base_color_factor: [red, green, blue, 1.0],
                metallic_factor: 0.0,
                roughness_factor: ROUGHNESS,
            },
        }
    }
}

/// How much light a part of a color stands for. Screens follow the eye, while the file counts light
fn light(seen: u8) -> f64 {
    let x = f64::from(seen) / 255.0;
    if x <= 0.040_45 {
        x / 12.92
    } else {
        trig::pow((x + 0.055) / 1.055, 2.4)
    }
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::{Affine, Axis, Direction, ORIGIN};

    use super::*;
    use crate::glb::scene::on_screen;

    #[test]
    fn every_color_comes_back() {
        for seen in 0..=u8::MAX {
            assert_eq!(on_screen(light(seen)), seen);
        }
        // half of what the eye sees is a fifth of the light
        assert!((light(128) - 0.215_861).abs() < 1e-6);
    }

    #[test]
    fn a_turn_is_that_of_the_model_seen_with_y_up() {
        let half = 0.5f64.sqrt();
        let turn = |map: Affine| turn_of(Placement::new(map).unwrap());
        let near = |found: [f64; 4], wanted: [f64; 4]| {
            let off = found.iter().zip(wanted).map(|(a, b)| (a - b).abs());
            assert!(off.fold(0.0, f64::max) < 1e-12, "{found:?}");
        };
        assert_eq!(turn(Affine::IDENTITY), [0.0, 0.0, 0.0, 1.0]);
        // z of the model is y of the file, and y is -z
        near(turn(Affine::turn_z(90.0)), [0.0, half, 0.0, half]);
        near(turn(Affine::turn_y(90.0)), [0.0, 0.0, -half, half]);
        near(turn(Affine::turn_x(-90.0)), [-half, 0.0, 0.0, half]);
        near(turn(Affine::turn_z(180.0)), [0.0, 1.0, 0.0, 0.0]);
        // a turn by more than half goes the shorter way back
        let around = Direction::new(v3(1.0, 2.0, 2.0)).unwrap();
        let axis = Axis {
            through: ORIGIN,
            direction: around,
        };
        let (s, c) = trig::sin_cos_degrees(50.0);
        let third = s / 3.0;
        near(
            turn(Affine::turn(260.0, axis)),
            [-third, -2.0 * third, 2.0 * third, c],
        );
    }
}
