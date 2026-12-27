//! Solid readback and independent fixed-column fixtures.
use feruscad_files::{IgesAssembly, IgesIssue, IgesReadError, read_iges, write_iges};
use feruscad_kernel::{
    Affine, BoxPosition, ORIGIN, Placement, RingOptions, RoundOptions, Solid, ThreadOptions,
    ThreadSize, V3, block, cone, cylinder, sphere, threaded_rod, torus, v3,
};

fn brick(p: V3, s: f64) -> Solid {
    block(v3(s, s, s), BoxPosition::Corner(p)).unwrap()
}
fn export(s: &Solid) -> String {
    let mut a = IgesAssembly::new();
    a.part("Body, with; delimiters".parse().unwrap(), s);
    write_iges(&a).unwrap().into_text()
}
fn roundtrip(s: &Solid) -> Solid {
    let text = export(s);
    let mut m = read_iges(text.as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies.len(), 1);
    let body = m.bodies.pop().unwrap();
    assert_eq!(body.name, "Body, with; delimiters");
    let t = body.solid;
    // Curved surfaces are tessellated afresh. Compare their volumes to
    // within 0.4% and their extrema to within three standard chord errors.
    assert_eq!(s.shell_count(), t.shell_count());
    for (side, &other) in t.pair().numbered() {
        assert_eq!(t.pair()[other], side);
    }
    assert_eq!(s.euler(), t.euler());
    assert!((s.volume() - t.volume()).abs() < 0.004 * s.volume());
    assert!(s.bounds().low.distance_to(t.bounds().low) < 0.03);
    assert!(s.bounds().high.distance_to(t.bounds().high) < 0.03);
    t
}
#[test]
fn boxes_holes_and_voids() {
    let cube = brick(ORIGIN, 10.);
    let t = roundtrip(&cube);
    assert_eq!(t.volume(), cube.volume());
    let inner = brick(v3(2., 2., 2.), 6.);
    let hollow = t.cut(&inner).unwrap();
    assert_eq!(hollow.volume(), 784.);
    assert_eq!(roundtrip(&hollow).volume(), hollow.volume());
    let drill = cylinder(
        2.,
        14.,
        RoundOptions {
            at: v3(5., 5., -2.),
            ..Default::default()
        },
    )
    .unwrap();
    roundtrip(&cube.cut(&drill).unwrap());
}
#[test]
fn rounds() {
    for s in [
        cylinder(5., 10., Default::default()).unwrap(),
        cone(6., 0., 10., Default::default()).unwrap(),
        cone(6., 3., 10., Default::default()).unwrap(),
        sphere(5., RingOptions::default()).unwrap(),
        torus(8., 2., RingOptions::default()).unwrap(),
    ] {
        roundtrip(&s);
    }
}
#[test]
fn cuts() {
    let s = sphere(5., RingOptions::default()).unwrap();
    let cube = brick(ORIGIN, 12.);
    roundtrip(&s.intersect(&cube).unwrap());
    roundtrip(&s.cut(&cube).unwrap());
    roundtrip(&s.cut(&brick(v3(0., 0., -12.), 24.)).unwrap());
    let tool = brick(v3(-20., -20., -20.), 40.)
        .moved(Affine::turn_x(25.))
        .unwrap();
    roundtrip(
        &cylinder(5., 40., Default::default())
            .unwrap()
            .cut(&tool)
            .unwrap(),
    );
}
#[test]
fn thread() {
    let s = threaded_rod(
        ThreadSize {
            diameter: 8.,
            pitch: 1.5,
            length: 8.,
            clearance: 0.2,
        },
        &ThreadOptions {
            lead_in: false,
            ..Default::default()
        },
    )
    .unwrap();
    roundtrip(&s);
}
#[test]
fn colors_names_and_placements() {
    let cube = brick(ORIGIN, 4.);
    let first = cube.face_numbers().iter().next().unwrap();
    let triangles = cube
        .face_numbers()
        .numbered()
        .filter_map(|(t, f)| (f == first).then_some(t))
        .collect::<Vec<_>>();
    let faces = cube.choose_faces(&triangles).unwrap();
    let red = "#fa4080".parse().unwrap();
    let blue = "#123456".parse().unwrap();
    let painted = cube
        .painted()
        .with_color(blue)
        .with_face_color(&faces, red)
        .unwrap();
    let mut a = IgesAssembly::new();
    a.colored("First".parse().unwrap(), &painted).place(
        "Second bracket".parse().unwrap(),
        &painted,
        Placement::shift(v3(12., 0., 0.)).unwrap(),
    );
    let m = read_iges(write_iges(&a).unwrap().text().as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 2);
    assert_eq!(m.bodies[1].name, "Second bracket");
    assert_eq!(m.bodies[1].solid.bounds().low, v3(12., 0., 0.));
    for body in m.bodies {
        assert_eq!(
            body.face_colors
                .iter()
                .filter(|(_, c)| *c == Some(red))
                .count(),
            1
        );
        assert_eq!(
            body.face_colors
                .iter()
                .filter(|(_, c)| *c == Some(blue))
                .count(),
            5
        );
    }
}

#[derive(Default)]
struct Fixture(Vec<(String, usize)>);
impl Fixture {
    fn add(&mut self, data: String) -> usize {
        self.0.push((data, 0));
        self.0.len() * 2 - 1
    }
    fn text(&self) -> String {
        use std::fmt::Write;
        let mut file = format!(
            "{:<72}S0000001\n{:<72}G0000001\n",
            "independent", ",,,,,,32,38,6,308,15,,1.0,2,2HMM,1,0.01,,1D-7;"
        );
        let mut params = String::new();
        for (i, (data, matrix)) in self.0.iter().enumerate() {
            let kind = data.split(',').next().unwrap();
            let id = i * 2 + 1;
            assert!(data.len() < 64);
            writeln!(
                file,
                "{kind:>8}{:8}{:32}{matrix:8}{:8}00000000D{id:07}",
                i + 1,
                "",
                ""
            )
            .unwrap();
            writeln!(file, "{kind:>8}{:16}{:8}{:40}D{:07}", "", 1, "", id + 1).unwrap();
            writeln!(params, "{:<64}{id:8}P{:07}", format!("{data};"), i + 1).unwrap();
        }
        file.push_str(&params);
        writeln!(
            file,
            "S{:7}G{:7}D{:7}P{:7}{:40}T0000001",
            1,
            1,
            self.0.len() * 2,
            self.0.len(),
            ""
        )
        .unwrap();
        file
    }
    fn cube(&mut self, bounded: bool, n: usize) -> Vec<usize> {
        let points = [
            "0,0,0", "1,0,0", "1,1,0", "0,1,0", "0,0,1", "1,0,1", "1,1,1", "0,1,1",
        ];
        let mut faces = Vec::new();
        for (corners, z) in [
            ([0, 3, 2, 1], "0,0,-1"),
            ([4, 5, 6, 7], "0,0,1"),
            ([0, 1, 5, 4], "0,-1,0"),
            ([1, 2, 6, 5], "1,0,0"),
            ([2, 3, 7, 6], "0,1,0"),
            ([3, 0, 4, 7], "-1,0,0"),
        ]
        .into_iter()
        .take(n)
        {
            let p = self.add(format!("116,{},0", points[corners[0]]));
            let d = self.add(format!("123,{z}"));
            let s = self.add(format!("190,{p},{d}"));
            let [a, b, c, d] = [0, 1, 2, 3].map(|i| {
                self.add(format!(
                    "110,{},{}",
                    points[corners[i]],
                    points[corners[(i + 1) % 4]]
                ))
            });
            let wire = self.add(format!("102,4,{a},{b},{c},{d}"));
            let face = if bounded {
                let trim = self.add(format!("141,0,1,{s},1,{wire},1,0"));
                self.add(format!("143,0,{s},1,{trim}"))
            } else {
                let trim = self.add(format!("142,0,{s},0,{wire},2"));
                self.add(format!("144,{s},1,0,{trim}"))
            };
            faces.push(face);
        }
        faces
    }
}
#[test]
fn sewn_faces_and_open_sheet() {
    for bounded in [true, false] {
        let mut f = Fixture::default();
        f.cube(bounded, 6);
        let m = read_iges(f.text().as_bytes()).unwrap();
        assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
        assert_eq!(m.bodies[0].solid.volume(), 1.);
    }
    let mut f = Fixture::default();
    f.cube(false, 5);
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert_eq!(m.report.losses[0].issue, IgesIssue::Shell);
}
#[test]
fn instance_and_matrix() {
    let mut f = Fixture::default();
    let faces = f
        .cube(false, 6)
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let def = f.add(format!("308,0,4Hpart,6,{faces}"));
    let matrix = f.add("124,0,-1,0,5,1,0,0,0,0,0,1,0".into());
    let inst = f.add(format!("408,{def},2,0,0,2"));
    f.0[inst / 2].1 = matrix;
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies[0].name, "part");
    assert_eq!(m.bodies[0].solid.bounds().low, v3(3., 2., 0.));
    assert_eq!(m.bodies[0].solid.volume(), 8.);
}
#[test]
fn units_and_scale() {
    let original = export(&brick(ORIGIN, 1.));
    for (spec, size) in [
        ("1.0,1,2HIN", 25.4),
        ("1.0,6,1HM ", 1000.),
        ("1.,10,2HCM", 10.),
        ("0.5,2,2HMM", 2.),
    ] {
        let text = original.replace("1.0,2,2HMM", spec);
        let m = read_iges(text.as_bytes()).unwrap();
        assert_eq!(m.bodies[0].solid.bounds().high, v3(size, size, size));
    }
}
#[test]
fn hostile_and_loose() {
    let mut f = Fixture::default();
    f.add("110,0,0,0,1,1,1".into());
    let text = f.text();
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert_eq!(m.report.losses[0].issue, IgesIssue::NonSolid);
    for i in 0..text.len() - 1 {
        assert!(read_iges(&text.as_bytes()[..i]).is_err())
    }
    assert!(read_iges(text.replace(",,,,,,", "1H,,1H").as_bytes()).is_err());
    f.add("124,1,0,0,0,0,1,0,0,0,0,1,0".into());
    f.0[1].1 = 3;
    assert!(matches!(
        read_iges(f.text().as_bytes()),
        Err(IgesReadError::Cycle)
    ));
    let mut f = Fixture::default();
    f.cube(false, 6);
    f.0[3].0 = "126,2,999999999".into();
    assert!(matches!(
        read_iges(f.text().as_bytes()),
        Err(IgesReadError::Limit)
    ));
}

#[test]
fn alternate_surfaces() {
    for kind in [118, 122, 120] {
        let mut f = Fixture::default();
        f.cube(false, 6);
        // Replace the base plane by an equivalent parametric sheet.
        let end = f.add("110,1,0,0,1,1,0".into());
        let axis = f.add("110,0,0,0,0,0,1".into());
        let radius = f.add("110,0,0,0,2,0,0".into());
        f.0[2].0 = match kind {
            118 => format!("118,7,{end},0,1"),
            122 => "122,7,1,0,0".into(),
            _ => format!("120,{axis},{radius},0,6.283185307179586"),
        };
        let m = read_iges(f.text().as_bytes()).unwrap();
        assert_eq!(m.bodies.len(), 1, "{kind}: {:?}", m.report.losses);
        assert_eq!(m.bodies[0].solid.volume(), 1.);
    }
}
#[test]
fn unsupported_geometry_and_recursive_assembly() {
    for (slot, kind, issue) in [(2, "114", IgesIssue::Surface), (3, "112", IgesIssue::Curve)] {
        let mut f = Fixture::default();
        f.cube(false, 6);
        f.0[slot].0 = format!("{kind},0");
        let m = read_iges(f.text().as_bytes()).unwrap();
        assert!(m.bodies.is_empty());
        assert!(
            m.report
                .losses
                .iter()
                .any(|l| l.issue == issue && l.entity == 2 * slot + 1)
        );
    }
    let mut f = Fixture::default();
    f.add("308,0,4Hloop,1,3".into());
    f.add("408,1,0,0,0,1".into());
    assert!(matches!(
        read_iges(f.text().as_bytes()),
        Err(IgesReadError::Cycle)
    ));
}
#[test]
fn conic_sections() {
    let shape = cone(5., 0., 10., Default::default()).unwrap();
    roundtrip(&shape.cut(&brick(v3(0.5, -100., -100.), 200.)).unwrap());
}

#[test]
fn custom_delimiters_and_reference_geometry() {
    let mut f = Fixture::default();
    f.cube(true, 6);
    let loose = f.add("116,3,4,5,0".into());
    f.add("212,1,3H^!x".into());
    let text = f.text().replace(',', "^").replace(';', "!");
    let mut rows = text.lines().map(str::to_owned).collect::<Vec<_>>();
    let global = rows[1][..72].trim_end().replacen("^^", "1H^^1H!^", 1);
    rows[1] = format!("{global:<72}G0000001");
    let m = read_iges(rows.join("\r\n").as_bytes()).unwrap();
    assert_eq!(m.bodies[0].solid.volume(), 1.);
    assert_eq!(m.report.losses.len(), 2);
    assert_eq!(m.report.losses[0].entity, loose);
    assert_eq!(m.report.entities[&143], 6);
}
#[test]
fn repeated_face_is_non_manifold() {
    let mut f = Fixture::default();
    let face = f.cube(true, 6)[0];
    f.add(f.0[face / 2].0.clone());
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert_eq!(m.report.losses[0].issue, IgesIssue::Shell);
}
