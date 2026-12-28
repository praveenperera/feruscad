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
                .filter(|source| source.color == Some(red))
                .count(),
            1
        );
        assert_eq!(
            body.face_colors
                .iter()
                .filter(|source| source.color == Some(blue))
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
        let mut records = 0;
        for (i, (data, matrix)) in self.0.iter().enumerate() {
            let kind = data.split(',').next().unwrap();
            let id = i * 2 + 1;
            let data = format!("{data};");
            let count = data.len().div_ceil(64);
            writeln!(
                file,
                "{kind:>8}{:8}{:32}{matrix:8}{:8}00000000D{id:07}",
                records + 1,
                "",
                ""
            )
            .unwrap();
            writeln!(file, "{kind:>8}{:16}{count:8}{:40}D{:07}", "", "", id + 1).unwrap();
            for row in data.as_bytes().chunks(64) {
                records += 1;
                writeln!(
                    params,
                    "{:<64}{id:8}P{records:07}",
                    str::from_utf8(row).unwrap()
                )
                .unwrap();
            }
        }
        file.push_str(&params);
        writeln!(
            file,
            "S{:7}G{:7}D{:7}P{:7}{:40}T0000001",
            1,
            1,
            self.0.len() * 2,
            records,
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
fn iges_open_shell_losses_share_an_index_only_within_one_placement() {
    let mut f = Fixture::default();
    let faces = f.cube(false, 5);
    let def = f.add(format!("308,0,4Hpart,5,{}", list(&faces)));
    f.add(format!("408,{def},0,0,0,1"));
    f.add(format!("408,{def},2,0,0,1"));
    let model = read_iges(f.text().as_bytes()).unwrap();
    let losses = model.report.losses;
    assert_eq!(losses.len(), 10);
    assert_ne!(losses[0].occurrence, losses[5].occurrence);
    for shell in losses.as_chunks::<5>().0 {
        assert!(
            shell.iter().all(
                |loss| loss.issue == IgesIssue::Shell && loss.occurrence == shell[0].occurrence
            )
        );
    }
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
        ("1.0,3,2HFT", 304.8),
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
                .any(|l| l.issue == issue && l.entity.number() == 2 * slot + 1)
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
    assert_eq!(m.report.losses[0].entity.number(), loose);
    assert_eq!(m.report.entity_count(143), 6);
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

const REVOLUTION: &str = include_str!("files/iges/revspline.brep.igs");

fn check_cut(s: &Solid) {
    let bounds = s.bounds();
    let low = bounds.low - v3(1., 1., 1.);
    let mut size = bounds.high - low + v3(1., 1., 1.);
    size.x *= 0.47;
    let tool = block(size, BoxPosition::Corner(low)).unwrap();
    let left = s.cut(&tool).unwrap();
    let right = s.intersect(&tool).unwrap();
    assert!(left.volume() > 0. && right.volume() > 0.);
    assert!(((left.volume() + right.volume()) / s.volume() - 1.).abs() < 1e-6);
}

#[test]
fn open_cascade_solids_survive_cuts() {
    // Open CASCADE 7.9.3.1 volumes before export, in cubic millimeters
    for (file, volume, shells) in [
        (include_str!("files/iges/hollowbox.trim.igs"), 936., 2),
        (
            include_str!("files/iges/hollowsphere.trim.igs"),
            1614.902664,
            2,
        ),
        (include_str!("files/iges/ballvoid.trim.igs"), 7476.401224, 2),
        (include_str!("files/iges/hex5.trim.igs"), 2335.849773, 1),
        (include_str!("files/iges/loft.trim.igs"), 823.097277, 1),
        (include_str!("files/iges/drilled.trim.igs"), 1858.628331, 1),
        (include_str!("files/iges/drill0.trim.igs"), 1447.698578, 1),
        (
            include_str!("files/iges/partialtorus4.trim.igs"),
            175.459634,
            1,
        ),
        (REVOLUTION, 1330.368017, 1),
    ] {
        let m = read_iges(file.as_bytes()).unwrap();
        assert!(
            m.report.losses.is_empty(),
            "{volume}: {:?}",
            m.report.losses
        );
        assert_eq!(m.bodies.len(), 1);
        let b = &m.bodies[0];
        assert_eq!(b.solid.shell_count(), shells);
        assert!((b.solid.volume() / volume - 1.).abs() < 0.004);
        assert_eq!(b.face_colors.len(), b.boundary.faces.len());
        if shells == 2 {
            assert!(!b.solid.contains(b.solid.bounds().center()));
        }
        check_cut(&b.solid);
    }
}

fn list(ids: &[usize]) -> String {
    ids.iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

impl Fixture {
    fn placed_cube(&mut self, scale: usize, x: usize, y: usize, z: usize, n: usize) -> Vec<usize> {
        let matrix = self.add(format!("124,{scale},,,{x},,{scale},,{y},,,{scale},{z}"));
        let faces = self.cube(false, n);
        for id in &faces {
            self.0[id / 2].1 = matrix;
        }
        faces
    }
}

#[test]
fn closed_inner_shell_is_a_void_either_way() {
    for reverse in [false, true] {
        let mut f = Fixture::default();
        f.placed_cube(10, 0, 0, 0, 6);
        let start = f.0.len();
        f.placed_cube(4, 3, 3, 3, 6);
        if reverse {
            for (data, _) in &mut f.0[start..] {
                if let Some(normal) = data.strip_prefix("123,") {
                    *data = format!(
                        "123,{}",
                        normal
                            .split(',')
                            .map(|x| (-x.parse::<i32>().unwrap()).to_string())
                            .collect::<Vec<_>>()
                            .join(",")
                    );
                }
            }
        }
        let m = read_iges(f.text().as_bytes()).unwrap();
        // the loops of both loose shells face out, so the missing ownership is reported
        assert_eq!(m.report.losses.len(), 1);
        assert_eq!(m.report.losses[0].issue, IgesIssue::Ambiguous);
        assert_eq!(m.bodies.len(), 1);
        let s = &m.bodies[0].solid;
        assert_eq!(s.volume(), 936.);
        assert!(!s.contains(v3(5., 5., 5.)));
        assert_eq!(s.shell_count(), 2);
    }
}

#[test]
fn incomplete_or_crossing_shell_cannot_leave_a_filled_box() {
    for (x, n) in [(3, 5), (8, 6)] {
        let mut f = Fixture::default();
        let a = f.placed_cube(10, 0, 0, 0, 6);
        let b = f.placed_cube(4, x, 3, 3, n);
        let outer = f.add(format!("402,6,{}", list(&a)));
        let inner = f.add(format!("402,{n},{}", list(&b)));
        f.add(format!("402,2,{outer},{inner}"));
        let m = read_iges(f.text().as_bytes()).unwrap();
        assert!(m.bodies.is_empty());
        assert!(
            m.report
                .losses
                .iter()
                .any(|l| l.root.number() == a[0] && l.issue == IgesIssue::Shell)
        );
    }
}

fn directory(text: &mut String, id: usize, offset: usize, value: &str) {
    let start = text
        .lines()
        .position(|line| line.as_bytes()[72] == b'D')
        .unwrap();
    let i = (start + id - 1) * 81 + offset;
    text.replace_range(i..i + 8, &format!("{value:>8}"));
}

#[test]
fn touching_groups_keep_their_names_and_placements() {
    for y in [0, 5] {
        let mut f = Fixture::default();
        let mut props = Vec::new();
        for (x, y, name) in [(0, 0, "Left"), (5, y, "Right")] {
            let faces = f.placed_cube(5, x, y, 0, 6);
            let prop = f.add(format!("406,1,{}H{name}", name.len()));
            props.push(prop);
            f.add(format!("402,6,{},0,1,{prop}", list(&faces)));
        }
        let mut text = f.text();
        for id in props {
            directory(&mut text, id + 1, 32, "15")
        }
        let m = read_iges(text.as_bytes()).unwrap();
        assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
        assert_eq!(m.bodies.len(), 2);
        assert_eq!(m.bodies[0].name, "Left");
        assert_eq!(m.bodies[1].name, "Right");
        assert_eq!(m.bodies[1].solid.volume(), 125.);
        assert_eq!(m.bodies[1].solid.bounds().low, v3(5., y as f64, 0.));
        assert_eq!(m.report.group_names[&m.bodies[1].groups[0]], "Right");
    }
}

#[test]
fn instance_properties_defaults_and_color_losses() {
    let mut f = Fixture::default();
    let a = f.cube(false, 6);
    let def = f.add(format!("308,0,4Hpart,6,{}", list(&a)));
    let prop = f.add("406,1,13HLong instance".into());
    let instance = f.add(format!("408,{def},,,,,0,1,{prop}"));
    let mut text = f.text();
    directory(&mut text, prop + 1, 32, "15");
    directory(&mut text, instance, 64, " 0 0 0 0");
    directory(&mut text, instance + 1, 16, "2");
    directory(&mut text, a[0] + 1, 16, "9");
    text = text.replace("1.0,2,2HMM", "   , ,2HIN");
    text.push_str(" \n\n");
    let m = read_iges(text.as_bytes()).unwrap();
    assert_eq!(m.report.losses.len(), 1);
    assert_eq!(m.report.losses[0].issue, IgesIssue::Color);
    assert_eq!(m.bodies[0].name, "Long instance");
    assert_eq!(m.bodies[0].solid.bounds().high, v3(25.4, 25.4, 25.4));
    assert!(
        m.bodies[0]
            .face_colors
            .iter()
            .all(|source| source.color == Some("#ff0000".parse().unwrap()))
    );
    directory(&mut text, instance, 64, "01000000");
    let hidden = read_iges(text.as_bytes()).unwrap();
    assert!(hidden.bodies.is_empty());
    assert!(
        hidden
            .report
            .losses
            .iter()
            .any(|l| l.issue == IgesIssue::Blanked && l.entity.number() == instance)
    );
}

#[test]
fn entity_syntax_identifies_the_parameter_record() {
    let mut f = Fixture::default();
    f.add("144,1,bad,0,1".into());
    assert!(matches!(
        read_iges(f.text().as_bytes()),
        Err(IgesReadError::Syntax {
            line: 5,
            entity: Some(1)
        })
    ));
    assert!(matches!(
        read_iges(b"bad record"),
        Err(IgesReadError::Syntax {
            line: 1,
            entity: None
        })
    ));
}

// add occurrences without renumbering Open CASCADE geometry
fn append_entities(source: &str, rows: &[&str]) -> String {
    use std::fmt::Write;
    let counts = source.lines().last().unwrap();
    let number = |start| counts[start..start + 7].trim().parse::<usize>().unwrap();
    let (d, n) = (number(17), number(25));
    let (head, params) = source.split_at(source.len() - (n + 1) * 81);
    let mut file = head.to_owned();
    let mut data = params[..n * 81].to_owned();
    for (i, row) in rows.iter().enumerate() {
        let id = d + 1 + 2 * i;
        let p = n + 1 + i;
        let kind = &row[..3];
        writeln!(file, "{kind:>8}{p:8}{:48}00000000D{id:07}", "").unwrap();
        writeln!(file, "{kind:>8}{:16}{:8}{:40}D{:07}", "", 1, "", id + 1).unwrap();
        writeln!(data, "{:<64}{id:8}P{p:07}", format!("{row};")).unwrap();
    }
    file.push_str(&data);
    writeln!(
        file,
        "{}D{:7}P{:7}{:40}T0000001",
        &counts[..16],
        d + 2 * rows.len(),
        n + rows.len(),
        ""
    )
    .unwrap();
    file
}

fn placed_revolution(owner: &str) -> String {
    append_entities(
        REVOLUTION,
        &["124,1,,,100,,1,,,,,1,", "124,-1,,,200,,1,,,,,1,", owner],
    )
}

#[test]
fn assembly_and_instance_own_the_solid() {
    let text = placed_revolution("184,2,1,1,59,61,0");
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies.len(), 2);
    for (body, x) in m.bodies.iter().zip([100., 200.]) {
        assert_eq!(body.placement.origin, v3(x, 0., 0.));
        assert!((body.solid.bounds().center().x - x).abs() < 0.02);
        assert!((body.solid.volume() - 1330.).abs() < 3.);
    }
    let mut text = placed_revolution("430,1,0");
    directory(&mut text, 63, 48, "59");
    let m = read_iges(text.as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 1);
    assert_eq!(m.bodies[0].placement.origin, v3(100., 0., 0.));
    directory(&mut text, 63, 64, "01000000");
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert!(
        m.report
            .losses
            .iter()
            .any(|l| l.issue == IgesIssue::Blanked)
    );
}

#[test]
fn a_failed_body_has_one_cause() {
    let mut file = REVOLUTION.to_owned();
    directory(&mut file, 4, 32, "0");
    let m = read_iges(file.as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert_eq!(m.report.losses.len(), 1, "{:?}", m.report.losses);
    assert_eq!(m.report.losses[0].entity.number(), 3);
    assert_eq!(m.report.losses[0].root.number(), 1);
}

#[test]
fn sewing_limit_keeps_completed_occurrences() {
    let mut f = Fixture::default();
    let faces = f.cube(false, 6);
    let def = f.add(format!("308,0,4Hpart,6,{}", list(&faces)));
    f.add(format!("408,{def},0,0,0,1"));
    let s = f.add("108,0,0,1,0".into());
    let arc = f.add("100,0,0,0,1,0,-1,0".into());
    let row = f.add(format!("102,9,{}", list(&[arc; 9])));
    let curves = f.add(format!("102,8,{}", list(&[row; 8])));
    let trim = f.add(format!("142,0,{s},0,{curves},2"));
    let face = f.add(format!("144,{s},1,0,{trim}"));
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 1);
    assert_eq!(m.bodies[0].solid.volume(), 1.);
    assert_eq!(m.report.losses.len(), 1);
    assert_eq!(m.report.losses[0].issue, IgesIssue::WorkLimit);
    assert_eq!(m.report.losses[0].root.number(), face);
}

#[test]
fn ruled_profiles_use_the_given_range_and_form() {
    for form in ["0", "1"] {
        let mut f = Fixture::default();
        f.cube(false, 6);
        // only the second span belongs to the face
        let profile = f.add("126,2,1,1,0,1,0,0,0,1,2,2,1,1,1,0,0,2,0,0,0,0,1,0,1,2".into());
        let other = f.add("110,1,0,0,1,1,0".into());
        f.0[2].0 = format!("118,{profile},{other},0,1");
        let mut text = f.text();
        directory(&mut text, 6, 32, form);
        let m = read_iges(text.as_bytes()).unwrap();
        assert_eq!(m.bodies.len(), 1, "{form}: {:?}", m.report.losses);
        assert_eq!(m.bodies[0].solid.volume(), 1.);
    }
}

#[test]
fn transformed_plane_and_parameter_curves() {
    let mut f = Fixture::default();
    f.cube(false, 6);
    let matrix = f.add("124,-1,,,1,,1,,,,,1,-2".into());
    f.0[2] = ("108,0,0,2,4,0".into(), matrix);
    let uv = f.add("110,0,0,0,1,0,0".into());
    let composite = f.add(format!("102,1,{uv}"));
    f.0[8].0 = format!("142,0,5,{composite},15,3");
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert_eq!(m.bodies[0].solid.volume(), 1.);
    assert!(
        m.report
            .losses
            .iter()
            .all(|l| l.entity.number() == 1 || l.entity.number() == 3)
    );
}

#[test]
fn arc_length_matching_allows_different_bend_parameters() {
    let mut f = Fixture::default();
    f.cube(false, 6);
    let polyline = f.add("126,2,1,1,0,1,0,0,0,.7,1,1,1,1,1,0,0,0,0,.4,0,0,1,0,0,1".into());
    let other = f.add("110,1,0,0,1,1,0".into());
    f.0[2].0 = format!("118,{polyline},{other},0,1");
    let mut text = f.text();
    let m = read_iges(text.as_bytes()).unwrap();
    assert_eq!(m.bodies[0].solid.volume(), 1.);
    directory(&mut text, 6, 32, "1");
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert!(
        m.report
            .losses
            .iter()
            .any(|l| l.entity.number() == 5 && l.issue == IgesIssue::Surface)
    );
}

#[test]
fn work_exhaustion_identifies_the_instance() {
    let mut f = Fixture::default();
    let faces = f.cube(false, 6);
    let mut curve = f.add("110,0,0,0,1,0,0".into());
    for _ in 0..7 {
        curve = f.add(format!("102,9,{}", list(&[curve; 9])));
    }
    f.0[8].0 = format!("142,0,5,{curve},15,3");
    let def = f.add(format!("308,0,4Hpart,6,{}", list(&faces)));
    let instance = f.add(format!("408,{def},0,0,0,1"));
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert_eq!(m.report.losses.len(), 1);
    assert_eq!(m.report.losses[0].issue, IgesIssue::WorkLimit);
    assert_eq!(m.report.losses[0].root.number(), instance);
}

#[test]
fn touching_parts_have_separate_interiors() {
    let mut f = Fixture::default();
    let mut groups = Vec::new();
    for x in [0, 10] {
        let faces = f.placed_cube(10, x, 0, 0, 6);
        groups.push(f.add(format!("402,6,{}", list(&faces))));
    }
    let rotation = f.add("124,.8,-.6,0,0,.6,.8,0,0,0,0,1,0".into());
    let pair = f.add(format!("402,2,{}", list(&groups)));
    f.0[pair / 2].1 = rotation;
    for (text, expected) in [
        (f.text(), [1000., 1000.]),
        (
            include_str!("files/iges/boss.trim.igs").to_owned(),
            [2000., 392.699082],
        ),
        (
            include_str!("files/iges/pin.trim.igs").to_owned(),
            [1858.628331, 141.371669],
        ),
    ] {
        let m = read_iges(text.as_bytes()).unwrap();
        assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
        assert_eq!(m.bodies.len(), 2);
        for (b, volume) in m.bodies.iter().zip(expected) {
            assert!((b.solid.volume() / volume - 1.).abs() < 0.004);
            check_cut(&b.solid);
        }
    }
}

#[test]
fn bounded_face_can_list_the_hole_before_the_outer_loop() {
    let mut f = Fixture::default();
    let faces = f.cube(true, 6);
    let ring = [".25,.25", ".75,.25", ".75,.75", ".25,.75"];
    fn boundary(f: &mut Fixture, plane: usize, points: [String; 4]) -> usize {
        let edges =
            [0, 1, 2, 3].map(|i| f.add(format!("110,{},{}", points[i], points[(i + 1) % 4])));
        let wire = f.add(format!("102,4,{}", list(&edges)));
        f.add(format!("141,0,1,{plane},1,{wire},1,0"))
    }
    let bottom = boundary(&mut f, 5, ring.map(|p| format!("{p},0")));
    let top = boundary(&mut f, 25, [3, 2, 1, 0].map(|i| format!("{},1", ring[i])));
    f.0[faces[0] / 2].0 = format!("143,0,5,2,{bottom},17");
    f.0[faces[1] / 2].0 = format!("143,0,25,2,{top},37");
    for (i, plane) in ["0,4,0,1", "-4,0,0,-3", "0,-4,0,-3", "4,0,0,1"]
        .iter()
        .enumerate()
    {
        let basis = f.add(format!("108,{plane}"));
        let (a, b) = (ring[i], ring[(i + 1) % 4]);
        let points = [
            format!("{b},0"),
            format!("{a},0"),
            format!("{a},1"),
            format!("{b},1"),
        ];
        let loop_id = boundary(&mut f, basis, points);
        f.add(format!("143,0,{basis},1,{loop_id}"));
    }
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies.len(), 1);
    assert_eq!(m.bodies[0].solid.volume(), 0.75);
    assert!(!m.bodies[0].solid.contains(v3(0.5, 0.5, 0.5)));
}

#[test]
fn resolved_void_sides_are_reused_in_every_instance() {
    let source = include_str!("files/iges/hollowsphere.trim.igs");
    let copies = append_entities(
        source,
        &[
            "308,0,4Hpart,1,1",
            "408,131",
            "408,131,30",
            "408,131,60",
            "408,131,90",
            "408,131,120",
            "408,131,150",
            "408,131,180",
            "408,131,210",
        ],
    );
    let m = read_iges(copies.as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 8);
    for b in &m.bodies {
        assert!(b.boundary.faces.iter().all(|face| !face.is_open_side));
        assert_eq!(b.solid.shell_count(), 2);
        assert!((b.solid.volume() - 1614.9).abs() < 1.);
    }
    assert!(m.report.losses.is_empty());
}

#[test]
fn rotated_fillets_have_determined_sides_for_every_instance() {
    use std::time::{Duration, Instant};
    let source = include_str!("files/iges/fillet90.trim.igs");
    let copies = append_entities(
        source,
        &["308,0,4Hpart,1,1", "408,819", "408,819,30", "408,819,60"],
    );
    for (text, count) in [(source, 1), (copies.as_str(), 3)] {
        let start = Instant::now();
        let m = read_iges(text.as_bytes()).unwrap();
        let elapsed = start.elapsed();
        assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
        assert_eq!(m.bodies.len(), count);
        for (i, b) in m.bodies.iter().enumerate() {
            assert_eq!(b.placement.origin.x, i as f64 * 30.);
            assert!((b.solid.volume() - 935.587).abs() < 1.);
            assert!(b.boundary.faces.iter().all(|f| !f.is_open_side));
        }
        assert!(
            elapsed < Duration::from_secs(2),
            "{count} parts took {elapsed:?}"
        );
    }
}

#[test]
fn selection_membership_does_not_make_another_occurrence() {
    let mut text = append_entities(REVOLUTION, &["402,2,0,1", "402,1,1"]);
    for (id, name) in [(59, "LAYER"), (61, "SELECT")] {
        directory(&mut text, id + 1, 32, "7");
        directory(&mut text, id + 1, 56, name);
    }
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies.len(), 1);
    assert_eq!(
        m.bodies[0]
            .groups
            .iter()
            .map(|g| g.number())
            .collect::<Vec<_>>(),
        [59, 61]
    );
    assert!((m.bodies[0].solid.volume() - 1330.).abs() < 3.);
    assert_eq!(m.report.group_names[&m.bodies[0].groups[1]], "SELECT");
    for subset_first in [true, false] {
        let mut f = Fixture::default();
        let faces = f.cube(false, 6);
        let mut rows = [
            format!("402,6,{}", list(&faces)),
            format!("402,1,{}", faces[4]),
        ];
        if subset_first {
            rows.reverse()
        }
        let groups = rows.map(|row| f.add(row));
        let mut text = f.text();
        for id in groups {
            directory(&mut text, id + 1, 32, "7");
        }
        let m = read_iges(text.as_bytes()).unwrap();
        assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
        assert_eq!(m.bodies.len(), 1);
        assert_eq!(m.bodies[0].solid.volume(), 1.);
        assert_eq!(m.bodies[0].groups.len(), 2);
        assert!(
            groups
                .iter()
                .all(|id| m.bodies[0].groups.iter().any(|g| g.number() == *id))
        );
    }
}

#[test]
fn separate_placements_can_use_the_same_group_members() {
    let mut text = append_entities(
        REVOLUTION,
        &[
            "402,1,1",
            "402,1,1",
            "308,0,4Hleft,1,59",
            "308,0,5Hright,1,61",
            "408,63",
            "408,65,30",
        ],
    );
    for id in [59, 61] {
        directory(&mut text, id + 1, 32, "7");
    }
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies.len(), 2);
    for (b, (group, x)) in m.bodies.iter().zip([(59, 0.), (61, 30.)]) {
        assert_eq!(b.groups.len(), 1);
        assert_eq!(b.groups[0].number(), group);
        assert_eq!(b.placement.origin, v3(x, 0., 0.));
    }
}

#[test]
fn bare_surfaces_cannot_leave_a_filled_box() {
    let mut f = Fixture::default();
    f.placed_cube(10, 0, 0, 0, 6);
    let p = [
        "3,3,3", "7,3,3", "3,7,3", "7,7,3", "3,3,7", "7,3,7", "3,7,7", "7,7,7",
    ];
    for face in [
        [0, 1, 2, 3],
        [4, 5, 6, 7],
        [0, 1, 4, 5],
        [2, 3, 6, 7],
        [0, 2, 4, 6],
        [1, 3, 5, 7],
    ] {
        let controls = face.map(|i| p[i]).join(",");
        f.add(format!(
            "128,1,1,1,1,0,0,1,0,0,0,0,1,1,0,0,1,1,1,1,1,1,{controls},0,1,0,1"
        ));
    }
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert!(m.bodies.is_empty());
    assert_eq!(
        m.report
            .losses
            .iter()
            .filter(|l| l.kind.number() == 128 && l.issue == IgesIssue::Shell)
            .count(),
        6
    );
    assert!(
        m.report
            .losses
            .iter()
            .any(|l| l.kind.number() == 144 && l.issue == IgesIssue::Shell)
    );
}

#[test]
fn abbreviated_instances_keep_their_own_names() {
    let mut text = append_entities(
        REVOLUTION,
        &[
            "308,0,4Hpart,1,1",
            "408,59",
            "408,59",
            "124,1,,,100,,1,,,,,1",
        ],
    );
    directory(&mut text, 2, 56, "BODY");
    directory(&mut text, 62, 56, "LEFT");
    directory(&mut text, 64, 56, "RIGHT");
    directory(&mut text, 63, 48, "65");
    text = text.replacen("408,59;         ", "408,59; comment ", 1);
    assert!(text.contains("; comment"));
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies.len(), 2);
    for (b, (name, x)) in m.bodies.iter().zip([("LEFT", 0.), ("RIGHT", 100.)]) {
        assert_eq!(b.name, name);
        assert_eq!(b.placement.origin, v3(x, 0., 0.));
    }
}

#[test]
fn named_insert_is_not_a_cavity() {
    let mut f = Fixture::default();
    let housing = f.placed_cube(30, 0, 0, 0, 6);
    let insert = f.placed_cube(5, 10, 10, 10, 6);
    let groups = [housing, insert].map(|faces| f.add(format!("402,6,{}", list(&faces))));
    f.add(format!("402,2,{}", list(&groups)));
    let mut text = f.text();
    for (id, name) in groups.into_iter().zip(["HOUSING", "INSERT"]) {
        directory(&mut text, id, 64, "00020000");
        directory(&mut text, id + 1, 32, "1");
        directory(&mut text, id + 1, 56, name);
    }
    let m = read_iges(text.as_bytes()).unwrap();
    assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
    assert_eq!(m.bodies.len(), 2);
    for (body, (name, volume)) in m.bodies.iter().zip([("HOUSING", 27000.), ("INSERT", 125.)]) {
        assert_eq!(body.name, name);
        assert_eq!(body.solid.volume(), volume);
        assert_eq!(body.solid.shell_count(), 1);
    }
}

#[test]
fn curved_contact_survives_different_facet_positions() {
    for (source, volume) in [
        (include_str!("files/iges/fit17.trim.igs"), 2027.),
        (include_str!("files/iges/seat.trim.igs"), 2161.041287),
    ] {
        let m = read_iges(source.as_bytes()).unwrap();
        assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
        assert_eq!(m.bodies.len(), 3);
        let actual = m.bodies.iter().map(|b| b.solid.volume()).sum::<f64>();
        assert!((actual - volume).abs() < 1.);
        assert!(m.bodies.iter().any(|b| b.solid.bounds().low.x == 100.));
    }
    // a shifted pin crosses the analytic wall even if its facets nearly fit
    let mut shifted = append_entities(
        include_str!("files/iges/fit17.trim.igs"),
        &["124,1,,,0.1,,1,,,,,1"],
    );
    directory(&mut shifted, 149, 48, "305");
    let m = read_iges(shifted.as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 1);
    assert_eq!(m.bodies[0].solid.bounds().low.x, 100.);
    assert_eq!(m.report.losses.len(), 10);
    assert!(
        m.report
            .losses
            .iter()
            .all(|loss| loss.issue == IgesIssue::Shell)
    );
}

#[test]
fn full_edge_extents_and_closed_cavity_sides() {
    for (source, volume, shells) in [
        (include_str!("files/iges/slant20.brep.igs"), 678.584, 1),
        (include_str!("files/iges/slant-20.trim.igs"), 678.584, 1),
        (include_str!("files/iges/rings.trim.igs"), 10049.438, 1),
        (include_str!("files/iges/cavities.trim.igs"), 9900.708, 4),
    ] {
        let m = read_iges(source.as_bytes()).unwrap();
        assert!(m.report.losses.is_empty(), "{:?}", m.report.losses);
        assert_eq!(m.bodies.len(), 1);
        let b = &m.bodies[0];
        assert_eq!(b.solid.shell_count(), shells);
        assert!((b.solid.volume() / volume - 1.).abs() < 0.003);
        assert!(b.boundary.faces.iter().all(|face| !face.is_open_side));
        check_cut(&b.solid);
    }
}

#[test]
fn failed_large_conversions_spend_their_share_and_leave_small_parts() {
    use feruscad_kernel::Budget;
    let ball = include_str!("files/iges/ball.trim.igs");
    let m = read_iges(ball.as_bytes()).unwrap();
    assert!(m.report.losses.is_empty());
    assert_eq!(m.bodies.len(), 1);
    assert!((m.bodies[0].solid.volume() / 523598775.6 - 1.).abs() < 0.001);
    let budget = Budget {
        triangles: Some(5),
        ..Default::default()
    };
    let mut f = Fixture::default();
    f.cube(false, 6);
    assert!(budget.run(|| read_iges(f.text().as_bytes())).is_err());

    let source = include_str!("files/iges/ball.brep.igs").replace("186,3,1,0;", "186,3,0,0;");
    let mut rows = vec!["430,1,0"; 20];
    // leave a small, correctly oriented instance after the failed attempts
    rows.extend(["186,3,1,0", "124,.01,,,,,.01,,,,,.01"]);
    let mut copies = append_entities(&source, &rows);
    directory(&mut copies, 73, 48, "75");
    let m = read_iges(copies.as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 1, "{:?}", m.report.losses);
    assert!((m.bodies[0].solid.volume() - 523.6).abs() < 2.);
    assert_eq!(m.report.losses.len(), 20);
    assert!(
        m.report
            .losses
            .iter()
            .any(|loss| loss.issue == IgesIssue::Shell)
    );
    assert!(
        m.report
            .losses
            .iter()
            .any(|loss| loss.issue == IgesIssue::WorkLimit)
    );
}

#[test]
fn a_single_circle_does_not_choose_a_spherical_cap() {
    for (side, opposite) in [(1, 2), (2, 1)] {
        let mut f = Fixture::default();
        let center = f.add("116,0,0,0,0".into());
        let sphere = f.add(format!("196,{center},5"));
        let plane = f.add("108,0,0,1,3".into());
        let ring = f.add("100,3,0,0,4,0,4,0".into());
        for (surface, direction) in [(sphere, side), (plane, opposite)] {
            let outline = f.add(format!("141,0,1,{surface},1,{ring},{direction},0"));
            f.add(format!("143,0,{surface},1,{outline}"));
        }
        let m = read_iges(f.text().as_bytes()).unwrap();
        assert!(m.bodies.is_empty());
        assert_eq!(m.report.losses.len(), 2);
        assert!(
            m.report
                .losses
                .iter()
                .all(|l| l.issue == IgesIssue::Ambiguous)
        );
    }
}

#[test]
fn bad_entities_and_hidden_construction_do_not_remove_another_part() {
    let mut f = Fixture::default();
    let good = f.cube(false, 6);
    f.add(format!("402,6,{}", list(&good)));
    let bad_matrix = f.add("124,1,,,,,2,,,,,1".into());
    let hidden = f.placed_cube(1, 500, 0, 0, 1)[0];
    let mut bad = Vec::new();
    for curve in ["100,0,0,0,0,0,0,0", "110,1000001,0,0,0,1,0"] {
        let surface = f.add("108,0,0,1,0".into());
        let edge = f.add(curve.into());
        let trim = f.add(format!("142,0,{surface},0,{edge},2"));
        let face = f.add(format!("144,{surface},1,0,{trim}"));
        f.add(format!("402,1,{face}"));
        bad.push(face);
    }
    let def = f.add("308,0,4Hpart,0".into());
    let negative = f.add(format!("408,{def},0,0,0,-1"));
    let mut text = f.text();
    directory(&mut text, hidden, 64, "01000000");
    let m = read_iges(text.as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 1);
    assert_eq!(m.bodies[0].solid.volume(), 1.);
    for (root, issue) in [
        (bad_matrix, IgesIssue::Transform),
        (negative, IgesIssue::Transform),
        (hidden, IgesIssue::Blanked),
        (bad[0], IgesIssue::Curve),
        (bad[1], IgesIssue::Transform),
    ] {
        assert!(
            m.report
                .losses
                .iter()
                .any(|l| l.root.number() == root && l.issue == issue),
            "{root} {:?}",
            m.report.losses
        );
    }
}

#[test]
fn loose_edges_are_limited_per_connected_part() {
    let mut f = Fixture::default();
    for i in 0..900 {
        f.placed_cube(1, 0, 2 * i, 0, 6);
    }
    let m = read_iges(f.text().as_bytes()).unwrap();
    assert_eq!(m.bodies.len(), 900, "{:?}", m.report.losses.first());
    assert!(m.report.losses.is_empty());
    assert!(m.bodies.iter().all(|b| b.solid.volume() == 1.));
}
