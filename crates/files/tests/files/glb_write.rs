//! Solids that go out as GLB files, taken apart by hand and read back

use std::collections::HashMap;

use feruscad_files::{
    FileUnit, Glb, GlbFile, GlbWriteError, MOST_TRIANGLES, PartName, StepChild, StepGroup,
    StepPart, read_glb, read_stl, write_glb,
};
use feruscad_kernel::{
    Affine, Color, FileError, FileMesh, Mesh, Painted, Placement, RingOptions, Solid, Tolerance,
    V3, sphere, v3,
};
use serde_json::{Value, json};

use super::support::{assert_near, cube, plate, rod, stood};

const RED: Color = Color {
    red: 200,
    green: 30,
    blue: 0,
};
const BLUE: Color = Color {
    red: 30,
    green: 144,
    blue: 255,
};

fn named(name: &str) -> PartName {
    name.parse().unwrap()
}

fn group<'a>(name: &str, children: Vec<StepChild<'a>>) -> StepGroup<'a> {
    let name = named(name);
    StepGroup { name, children }
}

fn part<'a>(name: &str, shape: &'a Painted, places: &[Placement]) -> StepChild<'a> {
    StepChild::Part(StepPart {
        name: named(name),
        shape,
        places: places.to_vec(),
    })
}

fn shift(x: f64, y: f64, z: f64) -> Placement {
    Placement::shift(v3(x, y, z)).unwrap()
}

fn write_one(shape: &Painted) -> Result<GlbFile, GlbWriteError> {
    write_glb(&group(
        "part",
        vec![part("part", shape, &[Placement::STILL])],
    ))
}

fn read(file: &GlbFile) -> Glb {
    read_glb(file.bytes(), FileUnit::Meter).unwrap()
}

fn number(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// A corner of a triangle in the file: its place and the direction of light there
type Corner = ([f32; 3], [f32; 3]);

/// A file taken apart without the reader
struct Raw {
    text: Value,
    body: Vec<u8>,
}

impl Raw {
    fn of(file: &GlbFile) -> Self {
        let bytes = file.bytes();
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!((number(bytes, 4), number(bytes, 8)), (2, bytes.len()));
        let text_end = 20 + number(bytes, 12);
        assert_eq!(&bytes[16..20], b"JSON");
        assert_eq!((text_end % 4, bytes.len() % 4), (0, 0));
        let text = std::str::from_utf8(&bytes[20..text_end]).unwrap();
        // only blanks fill the text up
        assert!(text.trim_end_matches(' ').ends_with('}'));
        assert_eq!(&bytes[text_end + 4..text_end + 8], b"BIN\0");
        assert_eq!(number(bytes, text_end), bytes.len() - text_end - 8);
        let raw = Self {
            text: serde_json::from_str(text).unwrap(),
            body: bytes[text_end + 8..].to_vec(),
        };
        assert_eq!(raw.text["buffers"], json!([{"byteLength": raw.body.len()}]));
        raw
    }

    fn accessor(&self, i: &Value) -> (&Value, usize) {
        let accessor = &self.text["accessors"][i.as_u64().unwrap() as usize];
        let view = accessor["bufferView"].as_u64().unwrap() as usize;
        let number = |v: &Value| v.as_u64().unwrap() as usize;
        let start = number(&self.text["bufferViews"][view]["byteOffset"]);
        (accessor, start + number(&accessor["byteOffset"]))
    }

    fn rows(&self, i: &Value) -> Vec<[f32; 3]> {
        let (accessor, start) = self.accessor(i);
        assert_eq!(accessor["componentType"], 5126);
        assert_eq!(accessor["type"], "VEC3");
        let count = accessor["count"].as_u64().unwrap() as usize;
        let row = |k: usize| {
            [0, 4, 8].map(|c| {
                let at = start + 12 * k + c;
                f32::from_le_bytes(self.body[at..at + 4].try_into().unwrap())
            })
        };
        (0..count).map(row).collect()
    }

    /// The corners of the triangles of a mesh, in threes, and what is true of any good file
    fn corners(&self, mesh: usize) -> Vec<Corner> {
        let mut out = Vec::new();
        for group in self.text["meshes"][mesh]["primitives"].as_array().unwrap() {
            let places = self.rows(&group["attributes"]["POSITION"]);
            let normals = self.rows(&group["attributes"]["NORMAL"]);
            assert_eq!(places.len(), normals.len());
            let (accessor, _) = self.accessor(&group["attributes"]["POSITION"]);
            for (key, pick) in [
                ("min", f32::min as fn(f32, f32) -> f32),
                ("max", f32::max as fn(f32, f32) -> f32),
            ] {
                let found = [0, 1, 2].map(|c| {
                    let column = places.iter().map(|p| p[c]);
                    f64::from(column.reduce(pick).unwrap())
                });
                assert_eq!(accessor[key], json!(found));
            }
            let (accessor, start) = self.accessor(&group["indices"]);
            let count = accessor["count"].as_u64().unwrap() as usize;
            assert_eq!(count % 3, 0);
            let is_short = accessor["componentType"] == 5123;
            assert_eq!(start % if is_short { 2 } else { 4 }, 0);
            let mut is_used = vec![false; places.len()];
            for k in 0..count {
                let i = if is_short {
                    let at = start + 2 * k;
                    let i = u16::from_le_bytes(self.body[at..at + 2].try_into().unwrap());
                    assert_ne!(i, u16::MAX);
                    usize::from(i)
                } else {
                    number(&self.body, start + 4 * k)
                };
                is_used[i] = true;
                out.push((places[i], normals[i]));
            }
            assert!(is_used.iter().all(|&is| is), "a corner that nothing uses");
        }
        assert_closed(&out);
        out
    }
}

fn wide(p: [f32; 3]) -> V3 {
    let [x, y, z] = p.map(f64::from);
    v3(x, y, z)
}

/// Every edge goes both ways once, and every corner has a unit direction to the outer side of its triangle
#[track_caller]
fn assert_closed(corners: &[Corner]) {
    let mut ways: HashMap<[[u32; 3]; 2], usize> = HashMap::new();
    for t in corners.as_chunks::<3>().0 {
        let at = t.map(|(place, _)| place.map(f32::to_bits));
        for i in 0..3 {
            *ways.entry([at[i], at[(i + 1) % 3]]).or_default() += 1;
        }
        let [a, b, c] = t.map(|(place, _)| wide(place));
        let facet = (b - a).cross(c - a).unit();
        for (_, normal) in t {
            let normal = wide(*normal);
            assert_near(normal.len(), 1.0, 1e-6);
            assert!(normal.dot(facet) > 0.7, "{normal:?} on {facet:?}");
        }
    }
    for ([from, to], count) in &ways {
        assert_eq!((*count, ways.get(&[*to, *from])), (1, Some(&1)));
    }
}

/// Whether a mesh that came back is the solid at its place
#[track_caller]
fn assert_same(glb: &Glb, part: usize, solid: &Solid, place: Placement) {
    let found = glb.parts[part].mesh.mesh();
    let wanted = solid.moved(place.map()).unwrap();
    assert_eq!(found.triangles().len(), wanted.triangle_count());
    let (b, w) = (found.bounds().unwrap(), wanted.bounds());
    assert!(b.low.distance_to(w.low) < 2e-5, "{b:?}, not {w:?}");
    assert!(b.high.distance_to(w.high) < 2e-5, "{b:?}, not {w:?}");
    // the triangles come in their order, unless colors part them, so this also tells turns and mirrors apart
    let near = |p: V3, q: V3| p.distance_to(q) < 2e-5;
    if glb.parts[part]
        .mesh
        .colors()
        .windows(2)
        .all(|two| two[0] == two[1])
    {
        for (f, w) in found.places().zip(wanted.places()) {
            assert!(
                f.iter().zip(w).all(|(&p, q)| near(p, q)),
                "{f:?}, not {w:?}"
            );
        }
    }
    let [back] = &found.clone().to_solids().unwrap()[..] else {
        panic!("it is no longer one body");
    };
    assert_near(back.volume(), wanted.volume(), 1e-6 * wanted.volume());
}

/// A plate with a hole
fn bored() -> Solid {
    let hole = rod(4.0, 20.0, v3(12.0, 10.0, -5.0));
    plate(40.0, 20.0, 6.0).cut(&hole).unwrap()
}

#[test]
fn a_part_comes_back_upright_with_a_round_hole_and_sharp_edges() {
    let solid = bored();
    let file = write_one(&solid.painted().with_color(BLUE)).unwrap();
    assert_eq!((file.parts, file.meshes, file.colors), (1, 1, 1));
    assert_eq!(file.triangles, solid.triangle_count());
    let glb = read(&file);
    assert_eq!((glb.parts.len(), glb.skipped), (1, 0));
    assert_eq!(glb.parts[0].name, "part");
    assert_eq!(glb.parts[0].color, Some(BLUE));
    assert_same(&glb, 0, &solid, Placement::STILL);

    let raw = Raw::of(&file);
    let node = json!({"name": "part", "mesh": 0});
    assert_eq!(raw.text["nodes"], json!([node]));
    assert_eq!(raw.text["asset"]["version"], "2.0");
    // meters, with the height of 6 mm along y and the depth of 20 mm away from the viewer
    let places = &raw.text["accessors"][0];
    let wanted = [[0.0f32, 0.0, -0.02], [0.04, 0.006, 0.0]].map(|p| p.map(f64::from));
    assert_eq!(
        (&places["min"], &places["max"]),
        (&json!(wanted[0]), &json!(wanted[1]))
    );

    // the wall of the hole faces its axis at each corner, and everything else is as flat as it looks
    let axis = v3(0.012, 0.0, -0.01);
    let corners = raw.corners(0);
    let mut on_wall = 0;
    for t in corners.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|(place, _)| wide(place));
        let facet = (b - a).cross(c - a).unit();
        for &(place, normal) in t {
            let from = wide(place) - axis;
            let from = v3(from.x, 0.0, from.z);
            let is_wall = from.len() < 0.0041 && facet.y.abs() < 0.5;
            let wanted = if is_wall { -from.unit() } else { facet };
            assert!(wide(normal).distance_to(wanted) < 2e-5);
            on_wall += usize::from(is_wall);
        }
    }
    assert!(on_wall > 100, "{on_wall} corners on the wall");
}

#[test]
fn each_color_of_a_part_has_triangles_and_a_material_of_its_own() {
    let brick = |x: f64| stood(10.0, 10.0, 10.0, v3(x, 0.0, 0.0)).painted();
    // the first one has no color, so its faces stay without
    let joined = brick(0.0)
        .union(&brick(10.0).with_color(RED))
        .unwrap()
        .union(&brick(20.0).with_color(BLUE))
        .unwrap();
    let file = write_one(&joined).unwrap();
    assert_eq!((file.parts, file.meshes, file.colors), (1, 1, 3));
    let raw = Raw::of(&file);
    raw.corners(0);
    let groups = raw.text["meshes"][0]["primitives"].as_array().unwrap();
    assert_eq!(groups.len(), 3);
    let materials = raw.text["materials"].as_array().unwrap();
    let names: Vec<&str> = materials
        .iter()
        .filter_map(|m| m["name"].as_str())
        .collect();
    assert_eq!(names, ["#C8C8C8", "#C81E00", "#1E90FF"]);
    // the file counts light, where 200 of 255 is 0.578
    let red = &materials[1]["pbrMetallicRoughness"];
    let factor: Vec<f64> = (0..4)
        .map(|i| red["baseColorFactor"][i].as_f64().unwrap())
        .collect();
    for (found, wanted) in factor.iter().zip([0.577_580, 0.012_983, 0.0, 1.0]) {
        assert_near(*found, wanted, 1e-6);
    }
    assert_eq!(red["metallicFactor"], 0.0);

    let glb = read(&file);
    assert_same(&glb, 0, joined.solid(), Placement::STILL);
    let colors = glb.parts[0].mesh.colors();
    let gray = Color {
        red: 200,
        green: 200,
        blue: 200,
    };
    let wanted = joined.triangle_colors();
    for color in [RED, BLUE, gray] {
        let found = colors.iter().filter(|&&c| c == Some(color)).count();
        let own = wanted.iter().filter(|c| c.unwrap_or(gray) == color);
        assert_eq!(found, own.count(), "{color}");
    }
}

#[test]
fn groups_names_and_places_stay_and_copies_share_a_mesh() {
    let base = bored().painted().with_color(RED);
    // nothing about it is the same from two sides, so a mirror image would be told
    let hook = plate(9.0, 3.0, 2.0)
        .union(&plate(2.0, 3.0, 7.0))
        .unwrap()
        .painted();
    let turned = |x: f64, y: f64, z: f64, to: V3| {
        let turn = Affine::turn_x(x)
            .then(Affine::turn_y(y))
            .then(Affine::turn_z(z));
        Placement::new(turn.then(Affine::shift(to))).unwrap()
    };
    let (one, two) = (
        shift(5.0, -7.0, 40.0),
        turned(25.0, 200.0, -70.0, v3(1.0, 2.0, 3.0)),
    );
    let arm = turned(0.0, 90.0, 30.0, v3(-60.0, 10.0, 0.0));
    let hand = turned(180.0, 0.0, 0.0, v3(0.0, 0.0, 12.5));
    let machine = group(
        "crane é",
        vec![
            part("base", &base, &[Placement::STILL]),
            part("hook", &hook, &[one, two]),
            StepChild::Group(group("nothing", Vec::new()), Placement::STILL),
            StepChild::Group(
                group(
                    "arm",
                    vec![
                        part("left hook", &hook, &[one]),
                        StepChild::Group(group("hand", vec![part("base", &base, &[two])]), hand),
                    ],
                ),
                arm,
            ),
        ],
    );
    let file = write_glb(&machine).unwrap();
    assert_eq!((file.parts, file.meshes, file.colors), (5, 2, 2));
    let raw = Raw::of(&file);
    raw.corners(0);
    raw.corners(1);
    let nodes = raw.text["nodes"].as_array().unwrap();
    let tree: Vec<(&str, &Value, &Value)> = nodes
        .iter()
        .map(|n| (n["name"].as_str().unwrap(), &n["mesh"], &n["children"]))
        .collect();
    let none = Value::Null;
    assert_eq!(
        tree,
        [
            ("crane é", &none, &json!([1, 2, 3, 4])),
            ("base", &json!(0), &none),
            ("hook", &json!(1), &none),
            ("hook", &json!(1), &none),
            ("arm", &none, &json!([5, 6])),
            ("left hook", &json!(1), &none),
            ("hand", &none, &json!([7])),
            ("base", &json!(0), &none),
        ]
    );
    assert_eq!(
        raw.text["scenes"],
        json!([{"name": "crane é", "nodes": [0]}])
    );

    let glb = read(&file);
    let hook = hook.solid();
    let wanted = [
        ("base", base.solid(), Placement::STILL),
        ("hook", hook, one),
        ("hook", hook, two),
        ("left hook", hook, one.then(arm)),
        ("base", base.solid(), two.then(hand).then(arm)),
    ];
    assert_eq!(glb.parts.len(), wanted.len());
    for (i, (name, solid, place)) in wanted.into_iter().enumerate() {
        assert_eq!(glb.parts[i].name, name);
        assert_same(&glb, i, solid, place);
    }
    let triangles: usize = glb.parts.iter().map(|p| p.mesh.colors().len()).sum();
    assert_eq!(file.triangles, triangles);
}

#[test]
fn a_single_part_somewhere_else_keeps_its_group() {
    let shape = cube(10.0, 0.0, 0.0, 0.0).painted();
    let place = shift(100.0, 0.0, 50.0);
    let file = write_glb(&group("stand", vec![part("foot", &shape, &[place])])).unwrap();
    let nodes = json!([
        {"name": "stand", "children": [1]},
        {"name": "foot", "mesh": 0, "translation": [0.1, 0.05, 0.0]},
    ]);
    assert_eq!(Raw::of(&file).text["nodes"], nodes);
}

#[test]
fn a_part_with_many_corners_counts_them_in_32_bits() {
    let options = RingOptions {
        tolerance: Tolerance::new(0.001, 1.0).unwrap(),
        ..RingOptions::default()
    };
    let ball = sphere(30.0, options).unwrap();
    let file = write_one(&ball.painted()).unwrap();
    let raw = Raw::of(&file);
    let count = raw.text["accessors"][0]["count"].as_u64().unwrap();
    // facets of a ball share their corners, as light goes over it without a crease
    assert_eq!(count as usize, ball.points().len());
    assert!(count > 65_535);
    assert_eq!(raw.text["accessors"][2]["componentType"], 5125);
    raw.corners(0);
    assert_same(&read(&file), 0, &ball, Placement::STILL);
}

#[test]
fn what_no_file_can_hold_is_refused() {
    let nothing = group(
        "nothing",
        vec![StepChild::Group(group("a", vec![]), shift(1.0, 0.0, 0.0))],
    );
    assert_eq!(write_glb(&nothing), Err(GlbWriteError::Empty));

    let shape = cube(10.0, 0.0, 0.0, 0.0).painted();
    let nowhere = group("nowhere", vec![part("cube", &shape, &[])]);
    assert_eq!(write_glb(&nowhere), Err(GlbWriteError::Empty));

    // each place is in reach, and both together are not
    let far = shift(600_000.0, 0.0, 0.0);
    let inner = group("inner", vec![part("cube", &shape, &[far])]);
    let outer = |place| {
        write_glb(&group(
            "outer",
            vec![StepChild::Group(inner.clone(), place)],
        ))
    };
    assert_eq!(outer(far), Err(GlbWriteError::OutOfReach));
    assert!(outer(Placement::STILL).is_ok());

    // 32 bits put both sides of this wall into one place
    let foil = stood(10.0, 10.0, 1e-4, v3(0.0, 0.0, 5000.0)).painted();
    let refused = GlbWriteError::Unsound(FileError::TouchingSurfaces);
    assert_eq!(write_one(&foil), Err(refused));

    let copies = |count: usize| {
        let places = vec![Placement::STILL; count];
        write_glb(&group("many", vec![part("cube", &shape, &places)]))
    };
    assert_eq!(
        copies(333_334),
        Err(GlbWriteError::TooManyTriangles {
            triangles: 4_000_008,
            most: MOST_TRIANGLES,
        })
    );
    assert_eq!(
        copies(100_001),
        Err(GlbWriteError::TooManyParts {
            parts: 100_001,
            most: 100_000,
        })
    );
    assert_eq!(read(&copies(1000).unwrap()).parts.len(), 1000);
}

#[test]
fn a_tetrahedron_flattened_by_meter_rounding_is_refused() {
    let (n, f) = (1_010.000_061_035_156_2, 1_010.000_122_070_312_5);
    let points = vec![
        v3(n, 0.0, 0.0),
        v3(n, 0.005, 0.0),
        v3(n, 0.0, 0.005),
        v3(f, 0.0015, 0.0015),
    ];
    let faces = vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
    let solid = Mesh::new(points, faces).unwrap().to_solid().unwrap();
    assert_eq!(
        write_one(&solid.painted()).err(),
        Some(GlbWriteError::Unsound(FileError::FoldedTriangles))
    );
}

#[test]
fn reach_includes_meter_rounding_at_the_placed_corner() {
    let shape = stood(1.0, 1.0, 1.0, v3(0.0, 0.0, 0.0)).painted();
    let at = |x| {
        write_glb(&group(
            "edge",
            vec![part("cube", &shape, &[shift(x, 0.0, 0.0)])],
        ))
    };
    let inside = 999_998.999;
    assert_same(
        &read(&at(inside).unwrap()),
        0,
        shape.solid(),
        shift(inside, 0.0, 0.0),
    );
    for x in [999_999.0, 999_999.001] {
        assert_eq!(at(x).err(), Some(GlbWriteError::OutOfReach));
    }

    // the shift of the child now counts along the y axis of the parent
    let inner = group("inner", vec![part("cube", &shape, &[shift(9.0, 0.0, 0.0)])]);
    let turn = Placement::new(Affine::turn_z(90.0)).unwrap();
    let place = turn.then(shift(0.0, 999_990.0, 0.0));
    let outer = group("outer", vec![StepChild::Group(inner, place)]);
    assert_eq!(write_glb(&outer).err(), Some(GlbWriteError::OutOfReach));
}

#[test]
fn two_edges_that_only_meters_put_into_one_place_are_told() {
    // neighbors among the numbers of 32 bits. A thousandth of each rounds to the same number
    let (near, far) = (1_010.000_061_035_156_2, 1_010.000_122_070_312_5);
    assert_ne!(near as f32, far as f32);
    assert_eq!((near / 1000.0) as f32, (far / 1000.0) as f32);
    let one = stood(10.0, 10.0, 10.0, v3(near - 10.0, near - 10.0, 0.0));
    let two = stood(10.0, 10.0, 10.0, v3(far, far, 0.0));
    let places: Vec<[V3; 3]> = one.places().chain(two.places()).collect();
    let both = Mesh::from_places(&places).unwrap().to_solid().unwrap();
    let Err(GlbWriteError::TooThin(at)) = write_one(&both.painted()) else {
        panic!("it is not refused");
    };
    assert!(
        (at.x - near).abs() < 1e-3 && (at.y - near).abs() < 1e-3,
        "{at:?}"
    );
}

#[test]
fn needle_only_solid_that_reader_drops_is_refused() {
    let faces = vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
    let needle = Mesh::new(
        vec![
            v3(0.0, 0.0, 0.0),
            v3(1_000_000.0, 0.0, 0.0),
            v3(1_000_000.0 / 3.0, 0.0001, 0.0),
            v3(2_000_000.0 / 3.0, 0.0, 0.0001),
        ],
        faces.clone(),
    )
    .unwrap()
    .to_solid()
    .unwrap();
    assert_eq!(
        write_one(&needle.painted()).err(),
        Some(GlbWriteError::Unsound(FileError::FlatTriangle))
    );

    let wider = Mesh::new(
        vec![
            v3(0.0, 0.0, 0.0),
            v3(1_000_000.0, 0.0, 0.0),
            v3(1_000_000.0 / 3.0, 1.0, 0.0),
            v3(2_000_000.0 / 3.0, 0.0, 1.0),
        ],
        faces,
    )
    .unwrap()
    .to_solid()
    .unwrap();
    let written = write_one(&wider.painted()).unwrap();
    let glb = read(&written);
    assert_eq!((glb.parts.len(), glb.skipped), (1, 0));
}

#[test]
fn the_same_parts_give_the_same_bytes() {
    let shape = bored().painted().with_color(RED);
    assert_eq!(write_one(&shape).unwrap(), write_one(&shape).unwrap());
}

#[test]
fn a_motor_facet_reverses_when_millimeters_become_float_meters() {
    // the first triangle is from the motor at x = 2000 mm. Complete its top
    // with two neighbors and close the underside with a pyramid
    let a = v3(2_016.737_792_968_75, 23.326_034_545_898_438, 42.);
    let b = v3(2_017.150_024_414_062_5, 29.149_999_618_530_273, 42.);
    let c = v3(2_016.75, 23.5, 42.);
    let area = |[a, b, c]: [V3; 3]| (b - a).cross(c - a).z;
    assert!(area([a, b, c]) > 0.);
    let meters = |x: f64| f64::from((x / 1000.) as f32);
    assert!(area([a, b, c].map(|p| v3(meters(p.x), meters(p.y), meters(p.z)))) < 0.);
    let points = vec![a, b, c, v3(2010., 24., 42.), v3(2016., 24., 40.)];
    let faces = vec![
        [0, 1, 2],
        [1, 3, 2],
        [3, 0, 2],
        [1, 0, 4],
        [3, 1, 4],
        [0, 3, 4],
    ];
    let solid = Mesh::new(points, faces).unwrap().to_solid().unwrap();
    let bytes = FileMesh::new([&solid]).unwrap().to_stl();
    let back = read_stl(&bytes, FileUnit::Millimeter)
        .unwrap()
        .to_solid()
        .unwrap();
    assert_eq!(back.triangle_count(), 6);
    assert_eq!(
        write_one(&back.painted()),
        Err(GlbWriteError::Unsound(FileError::FoldedTriangles))
    );
}
