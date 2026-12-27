//! Independent checks on IGES records and representative solids

use std::collections::HashMap;

use feruscad_files::{IgesAssembly, IgesFile, IgesWriteError, PartName, write_iges};
use feruscad_kernel::{
    Affine, BoxPosition, Direction, EdgeSpline, LoftCourse, LoftOptions, Loop, ORIGIN, Painted,
    Placement, Profile, RectanglePosition, RingOptions, RoundOptions, Section, Solid, Tolerance,
    V3, block, cone, cylinder, extrude, loft_shaped, sphere, torus, v3,
};

fn brick(x: f64, y: f64, z: f64, at: V3) -> Solid {
    block(v3(x, y, z), BoxPosition::Corner(at)).unwrap()
}

fn rod(r: f64, h: f64, at: V3) -> Solid {
    cylinder(
        r,
        h,
        RoundOptions {
            at,
            ..Default::default()
        },
    )
    .unwrap()
}

fn example(tag: &str, paint: &Painted) -> IgesFile {
    let name: PartName = tag.parse().unwrap();
    let mut a = IgesAssembly::new();
    a.colored(name, paint);
    let file = write_iges(&a).unwrap_or_else(|err| panic!("{tag}: {err}"));
    assert_eq!(file.report.solids, 1);
    assert_eq!(file.report.faceted, 0);
    assert_eq!(
        file.report.faces,
        file.report.analytic + file.report.splines
    );
    validate(&file);
    file
}

fn number(field: &str) -> usize {
    field.trim().parse().unwrap()
}

fn real(field: &str) -> f64 {
    field.replace('D', "E").parse().unwrap()
}

fn point(fields: &[&str]) -> V3 {
    v3(real(fields[0]), real(fields[1]), real(fields[2]))
}

fn spline_ends(data: &[&str]) -> [V3; 2] {
    let n = number(data[1]) + 1;
    let degree = number(data[2]);
    let (knots, rest) = data[7..].split_at(n + degree + 1);
    let (weights, rest) = rest.split_at(n);
    let (controls, range) = rest.split_at(n * 3);
    let values = |v: &[&str]| v.iter().map(|s| real(s)).collect::<Vec<_>>();
    let spline = EdgeSpline::weighted(
        degree,
        controls
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| point(p))
            .collect(),
        &values(knots),
        &values(weights),
    )
    .unwrap();
    let (a, b) = (real(range[0]), real(range[1]));
    let (low, high) = spline.domain();
    assert!(low <= a && a < b && b <= high);
    [a, b].map(|t| spline.evaluate(t))
}

// parse each physical record independently to catch split numbers and split strings
fn tokens(mut row: &str) -> Vec<&str> {
    let mut values = Vec::new();
    while !row.is_empty() {
        let digits = row.bytes().take_while(u8::is_ascii_digit).count();
        let end = if row.as_bytes().get(digits) == Some(&b'H') {
            digits + 1 + number(&row[..digits])
        } else {
            let end = row.find([',', ';']).unwrap();
            if end > 0 {
                assert!(
                    row[..end]
                        .replace('D', "E")
                        .parse::<f64>()
                        .unwrap()
                        .is_finite()
                );
            }
            end
        };
        values.push(&row[..end]);
        assert!(matches!(row.as_bytes()[end], b',' | b';'));
        row = &row[end + 1..];
    }
    values
}

fn validate(file: &IgesFile) {
    let text = file.text();
    assert!(text.is_ascii() && text.ends_with('\n'));
    let mut lines = text.lines().peekable();
    let mut section = |id: u8| {
        let mut rows = Vec::new();
        while lines.peek().is_some_and(|row| row.as_bytes()[72] == id) {
            let row = lines.next().unwrap();
            assert_eq!(row.len(), 80, "{row}");
            assert_eq!(number(&row[73..]), rows.len() + 1);
            rows.push(&row[..72]);
        }
        assert!(!rows.is_empty());
        rows
    };
    let s = section(b'S');
    let g = section(b'G');
    let d = section(b'D');
    let p = section(b'P');
    let t = section(b'T');
    assert!(lines.next().is_none());
    assert_eq!(t.len(), 1);
    assert_eq!(
        t[0].trim_end(),
        format!("S{:7}G{:7}D{:7}P{:7}", s.len(), g.len(), d.len(), p.len())
    );
    let global: Vec<_> = g.iter().flat_map(|r| tokens(r.trim_end())).collect();
    assert_eq!(&global[13..15], ["2", "2HMM"]);
    assert_eq!(global[22], "11");
    assert_eq!(d.len() % 2, 0);
    let mut next = 0;
    let mut lists = HashMap::new();
    let mut endpoints = HashMap::new();
    let mut conics = HashMap::new();
    let mut vertices = HashMap::new();
    let mut curves = HashMap::new();
    let mut transforms = HashMap::new();
    for (i, pair) in d.as_chunks::<2>().0.iter().enumerate() {
        let id = i * 2 + 1;
        let kind = number(&pair[0][..8]);
        assert_eq!(number(&pair[1][..8]), kind);
        assert_ne!(kind, 144);
        assert_eq!(number(&pair[0][8..16]), next + 1);
        let end = next + number(&pair[1][24..32]);
        let mut data = Vec::new();
        for (j, r) in p[next..end].iter().enumerate() {
            assert_eq!(number(&r[64..]), i * 2 + 1);
            let row = r[..64].trim_end();
            assert!(row.ends_with(if next + j + 1 == end { ';' } else { ',' }));
            data.extend(tokens(row));
        }
        assert_eq!(number(data[0]), kind);
        let target = |v: &str| {
            let id = number(v);
            assert_eq!(id % 2, 1);
            number(&d[id - 1][..8])
        };
        if let Some(rgb) = pair[1][16..24].trim().strip_prefix('-') {
            assert_eq!(target(rgb), 314);
        }
        match kind {
            100 | 104 => {
                assert_eq!(target(&pair[0][48..56]), 124);
                let m: Affine = transforms[&number(&pair[0][48..56])];
                let z = if kind == 100 { 1 } else { 7 };
                let start = if kind == 100 { 4 } else { 8 };
                let ends = [start, start + 2]
                    .map(|j| m.point(v3(real(data[j]), real(data[j + 1]), real(data[z]))));
                if kind == 104 {
                    assert_ne!(ends[0], ends[1]);
                    if number(&pair[1][32..40]) == 2 {
                        let (a, c) = (real(data[1]), real(data[3]));
                        assert!(a > 0. && c < 0. && real(data[6]) == -1.);
                        assert!(real(data[9]) < real(data[11]));
                        for i in [8, 10] {
                            let (x, y) = (real(data[i]), real(data[i + 1]));
                            // measure the gap in millimeters, independent of the coefficient scale
                            assert!((x - ((1. - c * y * y) / a).sqrt()).abs() < 1e-7);
                        }
                    }
                }
                curves.insert(id, ends);
            }
            110 => {
                curves.insert(id, [point(&data[1..]), point(&data[4..])]);
            }
            124 => {
                let column = |j: usize| v3(real(data[j]), real(data[j + 4]), real(data[j + 8]));
                transforms.insert(
                    id,
                    Affine {
                        x: column(1),
                        y: column(2),
                        z: column(3),
                        origin: column(4),
                    },
                );
            }
            126 => {
                curves.insert(id, spline_ends(&data));
            }
            186 => {
                assert_eq!(target(data[1]), 514);
                for j in 0..number(data[3]) {
                    assert_eq!(target(data[4 + j * 2]), 514);
                }
                assert_eq!(target(data.last().unwrap()), 406);
            }
            514 => {
                assert_eq!(number(&pair[1][32..40]), 1);
                for face in data[2..].as_chunks::<2>().0 {
                    assert_eq!(target(face[0]), 510);
                }
            }
            510 => {
                assert!(matches!(target(data[1]), 190 | 192 | 194 | 196 | 198 | 128));
                for wire in &data[4..] {
                    assert_eq!(target(wire), 508);
                }
            }
            508 => {
                let mut at = 2;
                let mut walk = Vec::new();
                for _ in 0..number(data[1]) {
                    let list = number(data[at + 1]);
                    let index = number(data[at + 2]);
                    assert_eq!(
                        target(data[at + 1]),
                        match data[at] {
                            "0" => 504,
                            "1" => 502,
                            _ => panic!("invalid loop member"),
                        }
                    );
                    assert!((1..=lists[&list]).contains(&index));
                    if let Some(uses) = conics.get_mut(&(list, index)) {
                        *uses += 1;
                    }
                    assert!(matches!(data[at + 3], "0" | "1"));
                    let mut ends = match data[at] {
                        "0" => endpoints[&(list, index)],
                        _ => [(list, index); 2],
                    };
                    if data[at + 3] == "0" {
                        ends.reverse();
                    }
                    walk.push(ends);
                    let curves = number(data[at + 4]);
                    at += 5;
                    for _ in 0..curves {
                        assert!(matches!(target(data[at + 1]), 110 | 126));
                        assert_eq!(&d[number(data[at + 1]) - 1][68..70], "05");
                        at += 2;
                    }
                }
                assert_eq!(at, data.len());
                assert!(!walk.is_empty());
                for (i, ends) in walk.iter().enumerate() {
                    assert_eq!(ends[1], walk[(i + 1) % walk.len()][0]);
                }
            }
            502 => {
                for (j, p) in data[2..].as_chunks::<3>().0.iter().enumerate() {
                    vertices.insert((id, j + 1), point(p));
                }
                lists.insert(2 * i + 1, number(data[1]));
                assert_eq!(data.len(), 2 + 3 * number(data[1]));
            }
            504 => {
                lists.insert(2 * i + 1, number(data[1]));
                assert_eq!(data.len(), 2 + 5 * number(data[1]));
                for (j, edge) in data[2..].as_chunks::<5>().0.iter().enumerate() {
                    assert!(matches!(target(edge[0]), 100 | 104 | 110 | 126));
                    assert_eq!(&d[number(edge[0]) - 1][68..70], "00");
                    if target(edge[0]) == 104 {
                        assert_ne!(edge[1..3], edge[3..5]);
                        conics.insert((2 * i + 1, j + 1), 0);
                    }
                    assert_eq!(target(edge[1]), 502);
                    assert_eq!(target(edge[3]), 502);
                    let ends = [1, 3].map(|k| (number(edge[k]), number(edge[k + 1])));
                    for (p, v) in curves[&number(edge[0])].into_iter().zip(ends) {
                        assert!(
                            p.distance_to(vertices[&v]) <= 1e-7,
                            "curve {} misses vertex {v:?}",
                            edge[0]
                        );
                    }
                    endpoints.insert((id, j + 1), ends);
                }
            }
            406 => assert_eq!(number(&pair[1][32..40]), 15),
            _ => {}
        }
        next = end;
    }
    assert_eq!(next, p.len());
    assert_eq!(conics.len(), count(file, 104));
    assert!(conics.values().all(|&uses| uses == 2));
    assert_eq!(count(file, 186), file.report.solids);
    assert_eq!(count(file, 510), file.report.faces);
}
fn count(file: &IgesFile, kind: usize) -> usize {
    file.text()
        .lines()
        .filter(|l| l.as_bytes()[72] == b'D')
        .step_by(2)
        .filter(|l| l[..8].trim().parse::<usize>() == Ok(kind))
        .count()
}

fn parameters(file: &IgesFile) -> String {
    file.text()
        .lines()
        .filter(|s| s.as_bytes()[72] == b'P')
        .map(|s| s[..64].trim_end())
        .collect()
}

#[test]
fn primitives() {
    for (name, shape, kind, n) in [
        ("box", brick(10., 8., 6., ORIGIN), 190, 6),
        ("cylinder", rod(3., 8., ORIGIN), 192, 3),
        (
            "frustum",
            cone(6., 3., 10., RoundOptions::default()).unwrap(),
            194,
            3,
        ),
        (
            "tip",
            cone(6., 0., 10., RoundOptions::default()).unwrap(),
            194,
            2,
        ),
        (
            "sphere",
            sphere(5., RingOptions::default()).unwrap(),
            196,
            1,
        ),
        (
            "torus",
            torus(8., 2., RingOptions::default()).unwrap(),
            198,
            1,
        ),
    ] {
        let file = example(name, &shape.painted());
        assert_eq!(file.report.faces, n);
        assert!(count(&file, kind) > 0);
        // only the 3D seam on a cone needs a line. Both torus seams are circles
        if matches!(kind, 194 | 198) {
            assert_eq!(count(&file, 110), usize::from(kind == 194));
        }
    }
}

#[test]
fn drilled_sphere() {
    let ball = sphere(5., RingOptions::default()).unwrap();
    let drilled = ball.cut(&rod(1., 14., v3(1.5, 0., -7.))).unwrap();
    let file = example("drilled", &drilled.painted());
    assert_eq!(count(&file, 196), 1);
    assert_eq!(count(&file, 192), 1);
}

#[test]
fn sphere_poles_clear_the_trim_and_face_the_kept_side() {
    let ball = sphere(5., RingOptions::default()).unwrap();
    let cube = brick(12., 12., 12., ORIGIN);
    let cut = ball.cut(&cube).unwrap();
    let cavity = brick(14., 14., 14., v3(-7., -7., -7.)).cut(&cut).unwrap();
    let wedge = brick(12., 12., 24., v3(0., 0., -12.));
    for (solid, inside, corners) in [
        (
            cut,
            v3(-1., -1., -1.),
            vec![Direction::X, Direction::Y, Direction::Z],
        ),
        (
            cavity,
            v3(-1., -1., -1.),
            vec![Direction::X, Direction::Y, Direction::Z],
        ),
        (
            ball.intersect(&cube).unwrap(),
            v3(1., 1., 1.),
            vec![Direction::X, Direction::Y, Direction::Z],
        ),
        (
            ball.cut(&wedge).unwrap(),
            v3(-1., -1., 0.),
            vec![Direction::Z],
        ),
    ] {
        let file = example("trim", &solid.painted());
        let params = parameters(&file);
        let data: Vec<_> = params
            .split_terminator(';')
            .map(|v| v.split(',').collect::<Vec<_>>())
            .collect();
        let sphere = data.iter().find(|v| v[0] == "196").unwrap();
        let [z, x] = [3, 4].map(|i| point(&data[number(sphere[i]) / 2][1..]));
        assert!(z.dot(inside.unit()) > 0.99);
        for corner in corners {
            let p = corner.vector();
            assert!(p.cross(z).len() > 0.5);
            assert!(p.dot(x) < 0. || p.dot(z.cross(x)).abs() > 0.1);
        }
    }
}

#[test]
fn a_plane_near_the_cone_axis_makes_hyperbolic_arcs() {
    for (r, h, d) in [
        (5., 10., 0.01),
        (5., 10., 0.3),
        (5., 10., 0.5),
        (50., 60., 0.1),
        (50., 60., 1.),
    ] {
        let cone = cone(r, 0., h, RoundOptions::default()).unwrap();
        let cut = cone
            .cut(&brick(200., 200., 200., v3(d, -100., -100.)))
            .unwrap();
        let file = example("hyperbola", &cut.painted());
        assert_eq!(count(&file, 126), 0);
        let forms: Vec<_> = file
            .text()
            .lines()
            .filter(|row| row.as_bytes()[72] == b'D')
            .skip(1)
            .step_by(2)
            .filter(|row| number(&row[..8]) == 104)
            .map(|row| number(&row[32..40]))
            .collect();
        assert_eq!(forms, [2, 2]);
    }
}

#[test]
fn a_tip_finds_a_free_seam_before_the_cylinder() {
    let tip = cone(
        5.,
        0.,
        10.,
        RoundOptions {
            at: v3(0., 0., 20.),
            ..Default::default()
        },
    )
    .unwrap();
    let pin = rod(5., 20., ORIGIN).union(&tip).unwrap();
    let drill = |axis, at, length| {
        cylinder(
            0.8,
            length,
            RoundOptions {
                axis,
                at,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let y = v3(0., -10., 23.);
    for length in [10., 20.] {
        let part = pin.cut(&drill(Direction::Y, y, length)).unwrap();
        let file = example("pin", &part.painted());
        assert_eq!(count(&file, 194), 1);
        assert_eq!(count(&file, 192), 2);
    }
    let bottom = cone(
        0.,
        5.,
        10.,
        RoundOptions {
            at: v3(0., 0., -10.),
            ..Default::default()
        },
    )
    .unwrap();
    let double = pin
        .union(&bottom)
        .unwrap()
        .cut(&drill(Direction::Y, y, 20.))
        .unwrap()
        .cut(&drill(Direction::X, v3(-10., 0., -3.), 20.))
        .unwrap();
    let file = example("double", &double.painted());
    assert_eq!(count(&file, 194), 2);
    assert_eq!(count(&file, 192), 3);
}

#[test]
fn holes_and_fillets() {
    let outline = Loop::rounded_rectangle(40., 30., 3., RectanglePosition::default()).unwrap();
    let plate = extrude(&Profile::new(outline).unwrap(), 8., Tolerance::STANDARD)
        .unwrap()
        .cut(&rod(2., 12., v3(-10., 0., -2.)))
        .unwrap()
        .cut(&rod(4., 6., v3(9., 0., 5.)))
        .unwrap();
    let file = example("plate", &plate.painted());
    assert_eq!(count(&file, 192), 6);
}

#[test]
fn hollow() {
    let shell = brick(10., 10., 10., ORIGIN)
        .cut(&brick(6., 6., 6., v3(2., 2., 2.)))
        .unwrap();
    let file = example("hollow", &shell.painted());
    assert_eq!(count(&file, 514), 2);
}

#[test]
fn ellipse() {
    let cutter = block(v3(40., 40., 40.), BoxPosition::Center(ORIGIN))
        .unwrap()
        .moved(Affine::turn_x(25.))
        .unwrap();
    let slanted = rod(5., 40., ORIGIN).cut(&cutter).unwrap();
    let file = example("ellipse", &slanted.painted());
    assert_eq!(count(&file, 104), 2);
}

#[test]
fn loft() {
    let sections: Vec<_> = [8., 9.75, 10.5, 9.75, 8.]
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            Section::at_height(
                Profile::new(Loop::circle(r).unwrap()).unwrap(),
                i as f64 * 4.,
            )
        })
        .collect();
    let shape = loft_shaped(
        &sections,
        &LoftOptions {
            course: LoftCourse::SMOOTH,
            ..Default::default()
        },
    )
    .unwrap();
    let file = example("loft", &shape.painted());
    assert!(file.report.splines > 0);
    assert_eq!(count(&file, 128), file.report.splines);
    assert!(count(&file, 126) > 0);
}

#[test]
fn colors_and_placements() {
    let solid = brick(10., 8., 6., ORIGIN);
    let first = solid.face_numbers().iter().next().copied().unwrap();
    let triangles: Vec<_> = solid
        .face_numbers()
        .numbered()
        .filter_map(|(t, &f)| (f == first).then_some(t))
        .collect();
    let faces = solid.choose_faces(&triangles).unwrap();
    let painted = solid
        .painted()
        .with_color("#123456".parse().unwrap())
        .with_face_color(&faces, "#fa4080".parse().unwrap())
        .unwrap();
    let file = example("painted", &painted);
    assert_eq!(count(&file, 314), 2);
    let pin = rod(2., 6., ORIGIN)
        .painted()
        .with_color("#20c080".parse().unwrap());
    let mut a = IgesAssembly::new();
    let turn = Placement::new(Affine::turn_z(90.))
        .unwrap()
        .then(Placement::shift(v3(30., 10., 2.)).unwrap());
    a.colored("Left bracket".parse().unwrap(), &painted)
        .place("Right bracket".parse().unwrap(), &painted, turn)
        .place(
            "Pin".parse().unwrap(),
            &pin,
            Placement::shift(v3(15., 0., 0.)).unwrap(),
        );
    let file = write_iges(&a).unwrap();
    assert_eq!(file.report.solids, 3);
    assert!(
        file.text()
            .lines()
            .any(|line| &line[72..73] == "D" && &line[56..64] == "     Pin")
    );
    assert_eq!(count(&file, 314), 3);
    assert_eq!(file.text(), write_iges(&a).unwrap().text());
    validate(&file);
}

#[test]
fn names() {
    let mut a = IgesAssembly::new();
    assert!(matches!(write_iges(&a), Err(IgesWriteError::Empty)));
    let solid = brick(5., 6., 7., ORIGIN);
    let name = "a,b;c'Ø".to_owned() + &"X".repeat(52);
    a.part(name.parse().unwrap(), &solid);
    let file = write_iges(&a).unwrap();
    assert_eq!(file.report.names[0].written, name.replace('Ø', "_"));
    validate(&file);
}

#[test]
fn part_of_a_ring() {
    let ring = torus(8., 2., RingOptions::default()).unwrap();
    let half = ring
        .intersect(&brick(24., 12., 8., v3(-12., 0., -4.)))
        .unwrap();
    let file = example("half", &half.painted());
    assert_eq!(count(&file, 198), 1);
    assert_eq!(file.report.faces, 3);
}

#[test]
fn chamfered_nut() {
    let hex = Profile::new(Loop::polysides(10., 6, 0.).unwrap()).unwrap();
    let taper = cone(
        18.,
        0.,
        18.,
        RoundOptions {
            at: v3(0., 0., -1.),
            ..Default::default()
        },
    )
    .unwrap();
    let nut = extrude(&hex, 8., Tolerance::STANDARD)
        .unwrap()
        .intersect(&taper)
        .unwrap();
    let file = example("nut", &nut.painted());
    assert_eq!(count(&file, 194), 6);
    assert_eq!(count(&file, 104), 12);
}

#[test]
fn unrecorded_mesh_faces_are_refused() {
    let solids = sphere(5., RingOptions::default())
        .unwrap()
        .to_mesh()
        .to_solids()
        .unwrap();
    let mut a = IgesAssembly::new();
    a.part(PartName::default(), &solids[0]);
    assert!(matches!(
        write_iges(&a),
        Err(IgesWriteError::UnknownSurface)
    ));
}

#[test]
fn rational_sweep() {
    use feruscad_kernel::{
        CompressionSpec, Hand, SpringEnds, SpringRise, SpringShape, SpringWire, compression_spring,
    };
    let spring = compression_spring(&CompressionSpec {
        wire: SpringWire::Round(1.2),
        coil: 10.0,
        shape: SpringShape::Even,
        turns: 3.0,
        rise: SpringRise::Length(16.0),
        ends: SpringEnds::Open,
        hand: Hand::Right,
        tolerance: Tolerance::STANDARD,
    })
    .unwrap()
    .solid()
    .unwrap();
    let file = example("spring", &spring.painted());
    assert!(file.report.splines >= 2);
    assert!(
        file.text()
            .lines()
            .any(|row| row.starts_with("128,") && row.split(',').nth(7) == Some("0"))
    );
}

fn oblique_shapes() -> [(&'static str, Solid, usize); 7] {
    let plane = |z: f64, degrees: f64, side: f64| {
        block(v3(60., 60., 60.), BoxPosition::Center(ORIGIN))
            .unwrap()
            .moved(
                Affine::shift(v3(0., 0., 30. * side))
                    .then(Affine::turn_x(degrees))
                    .then(Affine::shift(v3(0., 0., z))),
            )
            .unwrap()
    };
    let ends = rod(5., 40., v3(0., 0., -20.))
        .cut(&plane(8., 25., 1.))
        .unwrap()
        .intersect(&plane(-8., -20., 1.))
        .unwrap();
    let mitre = rod(3., 20., v3(0., 0., -10.))
        .cut(&plane(6., 22.5, 1.))
        .unwrap()
        .cut(&plane(-6., -22.5, -1.))
        .unwrap();
    let taper = cone(10., 0., 20., RoundOptions::default()).unwrap();
    let slice = plane(6., 15., 1.);
    let bore = cylinder(
        1.,
        20.,
        RoundOptions {
            at: v3(-10., 0., -20.),
            axis: Direction::X,
            ..Default::default()
        },
    )
    .unwrap();
    let cross = rod(5., 40., v3(0., 0., -30.))
        .cut(&plane(0., 25., 1.))
        .unwrap()
        .cut(&bore)
        .unwrap();
    let plate = brick(30., 30., 10., v3(-15., -15., -10.))
        .moved(Affine::turn_x(15.))
        .unwrap();
    let drill = |r: f64| {
        cone(
            0.,
            r,
            r,
            RoundOptions {
                at: v3(0., 0., -r / 2.),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let through = plate
        .cut(&rod(2., 60., v3(0., 0., -30.)))
        .unwrap()
        .cut(&drill(10.))
        .unwrap();
    [
        ("slant_both", ends, 4),
        ("mid_coplanar", mitre, 4),
        ("cone_oblique_base", taper.cut(&slice).unwrap(), 2),
        ("slant_sidehole", cross, 2),
        // the drill also crosses the sloping underside
        ("countersink_slope", through, 4),
        ("cone_oblique_tip", taper.intersect(&slice).unwrap(), 2),
        ("drill_tip_slope", plate.cut(&drill(8.)).unwrap(), 2),
    ]
}

#[test]
fn oblique_rims_share_two_arcs_in_any_position() {
    let tilt = Affine::turn_x(33.)
        .then(Affine::turn_z(21.))
        .then(Affine::shift(v3(3., 5., 7.)));
    for (name, solid, arcs) in oblique_shapes() {
        for shape in [solid.clone(), solid.moved(tilt).unwrap()] {
            let file = example(name, &shape.painted());
            assert_eq!(count(&file, 104), arcs, "{name}");
        }
    }
}

#[test]
fn threads_trim_the_spline_to_each_edge() {
    use feruscad_kernel::{ThreadOptions, ThreadSize, threaded_rod};
    for (diameter, pitch, length) in [(8., 1.5, 8.), (10., 5., 23.)] {
        let thread = threaded_rod(
            ThreadSize {
                diameter,
                pitch,
                length,
                clearance: 0.2,
            },
            &ThreadOptions {
                lead_in: false,
                ..Default::default()
            },
        )
        .unwrap();
        let flat = brick(30., 30., 60., v3(diameter * 0.38, -15., -30.));
        let drill = cylinder(
            diameter * 0.12,
            30.,
            RoundOptions {
                axis: Direction::X,
                at: v3(-15., 0., length * 0.4),
                ..Default::default()
            },
        )
        .unwrap();
        for part in [
            thread.cut(&flat).unwrap(),
            thread.cut(&drill).unwrap(),
            thread,
        ] {
            let file = example("thread", &part.painted());
            assert!(count(&file, 126) > 0);
            assert!(file.report.splines > 0);
        }
    }
}

#[test]
fn cut_cones_retain_a_pole_and_the_other_loops() {
    let taper = cone(10., 0., 20., RoundOptions::default()).unwrap();
    let hole = |x| {
        cylinder(
            1.5,
            60.,
            RoundOptions {
                axis: Direction::X,
                at: v3(x, 0., 6.),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let notch = brick(20., 3., 6., v3(0., -1.5, -3.));
    for (tool, loops) in [(hole(-30.), 3), (hole(5.), 2), (notch, 1)] {
        let file = example("cone", &taper.cut(&tool).unwrap().painted());
        let params = parameters(&file);
        let data: Vec<_> = params
            .split_terminator(';')
            .map(|s| s.split(',').collect::<Vec<_>>())
            .collect();
        let entity = |id: &str| &data[number(id) / 2];
        let cone = data
            .iter()
            .find(|v| v[0] == "510" && entity(v[1])[0] == "194")
            .unwrap();
        assert_eq!(number(cone[2]), loops);
        assert_eq!(cone[3], "1");
        let rim = entity(cone[4]);
        assert_eq!(rim[2], "1");
        assert_eq!(entity(rim[3])[0], "502");
        let last = rim.len() - 5;
        assert_eq!(rim[8..10], rim[last + 1..last + 3]);
        assert_ne!(rim[10], rim[last + 3]);
    }
}

#[test]
fn thin_walls_identify_the_output_format() {
    let plate = brick(10., 10., 1., ORIGIN)
        .moved(Affine::scale(1., 1., 1e-7, ORIGIN))
        .unwrap();
    let mut assembly = IgesAssembly::new();
    assembly.part(PartName::default(), &plate);
    let error = write_iges(&assembly).unwrap_err();
    assert!(matches!(error, IgesWriteError::TooThin(_)));
    assert!(error.to_string().contains("IGES"));
}
