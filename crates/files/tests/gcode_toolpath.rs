//! Measurements on slicer-style motion, including incomplete evidence

use std::fmt::Write;
use std::time::{Duration, Instant};

use feruscad_files::gcode::{
    BoreSpec, ClearanceSpec, FeatureKind, FindingKind, ParseError, Probe, SupportAccessCheck,
    Toolpath, ToolpathExpectations, ToolpathOptions, Uncheckable, WallZoneSpec, ZRange, check,
    parse,
};

fn read(code: &str) -> Toolpath {
    parse(code, ToolpathOptions::new(0.42).unwrap()).unwrap()
}

fn range() -> ZRange {
    ZRange::new(0.2, 1.2).unwrap()
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
}

fn bore() -> ToolpathExpectations {
    ToolpathExpectations {
        bores: vec![BoreSpec::new("axle", [0., 0.], 4., 3.5, range()).unwrap()],
        ..Default::default()
    }
}

#[test]
fn bridge_closes_only_the_third_layer() {
    let mut code = String::from("M83\n; line_width = 0.4\n");
    for z in [0.2, 0.4, 0.6, 0.8, 1., 1.2] {
        writeln!(
            code,
            ";LAYER_CHANGE\n;Z:{z}\n;TYPE:Outer wall\nG0 X2.2 Y0\nG3 I-2.2 J0 E1"
        )
        .unwrap();
    }
    let clean = read(&code);
    assert_eq!(clean.coverage().total_layers, 6);
    assert!(check(&clean, &bore()).passed());
    let bridged = read(&code.replace(";Z:0.6", ";Z:0.6\n;TYPE:Bridge\nG0 X-3 Y0\nG1 X3 E0.2"));
    let report = check(&bridged, &bore());
    assert!(report.uncheckable().is_empty());
    assert_eq!(report.findings().len(), 1);
    let hit = &report.findings()[0];
    assert_eq!(hit.feature_name, "axle");
    assert_eq!(hit.kind, FindingKind::ClosedBore);
    assert_eq!(hit.layer_index, 3);
    near(hit.z_mm, 0.6);
    near(hit.measured_mm, 0.);
    near(hit.required_mm, 3.5);
    assert_eq!(hit.location_xy, [0., 0.]);
}

#[test]
fn bore_loses_both_bead_radii() {
    let path =
        read(";TYPE:External perimeter\nG0 Z0.2 X-5 Y2\nG1 X5 E1\n; outer_wall_line_width = 0.6");
    let report = check(&path, &bore());
    let kinds: Vec<_> = report.findings().iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            FindingKind::UnprintedHeight,
            FindingKind::ShrunkBore,
            FindingKind::MissingBoreWall
        ]
    );
    near(report.findings()[1].measured_mm, 3.4);
    assert_eq!(path.coverage().fallback_widths, 0);
}

#[test]
fn tooth_pass_count_excludes_infill_and_shared_vertices() {
    let mut code = String::from("M83\n");
    for (i, z) in [0.2, 0.4, 0.6, 0.8, 1., 1.2].into_iter().enumerate() {
        writeln!(
            code,
            "G0 Z{z}\n;TYPE:Internal solid infill\nG0 X1 Y-1\nG1 Y1 E1"
        )
        .unwrap();
        if i < 4 {
            code.push_str(";TYPE:Outer wall\nG0 X0.8 Y-1\nG1 Y0 E1\nG1 Y1 E1\n");
        }
        if i < 3 {
            code.push_str(";TYPE:Perimeter\nG0 X1.2 Y-1\nG1 Y1 E1\n");
        }
    }
    let probes = ToolpathExpectations {
        walls: vec![
            WallZoneSpec::new("tooth", Probe::Segment([0., 0.], [2., 0.]), range(), 2).unwrap(),
            WallZoneSpec::new("tip", Probe::Point([0.65, 0.]), range(), 1).unwrap(),
        ],
        ..Default::default()
    };
    let report = check(&read(&code), &probes);
    assert!(report.uncheckable().is_empty());
    let hits = report.findings();
    assert_eq!(hits.len(), 5);
    assert_eq!(
        hits[0].kind,
        FindingKind::TooFewWallLines {
            measured: 1,
            required: 2
        }
    );
    assert_eq!(hits[0].layer_index, 4);
    near(hits[0].z_mm, 0.8);
    near(hits[0].required_mm - hits[0].measured_mm, 0.42);
    for (i, h) in hits[1..].iter().enumerate() {
        assert_eq!(h.layer_index, 5 + i / 2);
        near(h.z_mm, 1. + (i / 2) as f64 * 0.2);
        assert_eq!(h.feature_name, ["tooth", "tip"][i % 2]);
        assert_eq!(
            h.kind,
            FindingKind::MissingWall {
                required: 2 - i % 2
            }
        );
    }
}

fn gap(top: f64) -> ToolpathExpectations {
    let range = ZRange::new(0.2, top).unwrap();
    ToolpathExpectations {
        clearances: vec![ClearanceSpec::new("slide", "part_a", "part_b", 0.2, range).unwrap()],
        ..Default::default()
    }
}

#[test]
fn labeled_gaps_are_signed_and_missing_labels_are_undecidable() {
    let code = "M83\nG0 Z0.2\n; printing object part_a\nG1 X10 E1\n; stop printing object part_a\nG0 X0 Y0.35\n; printing object part_b\nG1 X10 E1\n; stop printing object part_b";
    let path = read(code);
    assert!(path.coverage().object_labels);
    let report = check(&path, &gap(0.2));
    assert_eq!(report.findings().len(), 1);
    let hit = &report.findings()[0];
    assert_eq!(hit.kind, FindingKind::Fused);
    near(hit.measured_mm, -0.07);
    near(hit.location_xy[1], 0.175);
    near(hit.required_mm, 0.2);
    assert!(check(&read(&code.replace("0.35", "0.70")), &gap(0.2)).passed());
    let tight = check(&read(&code.replace("0.35", "0.50")), &gap(0.2));
    assert_eq!(tight.findings()[0].kind, FindingKind::NarrowGap);
    near(tight.findings()[0].measured_mm, 0.08);
    for unlabeled in [
        code.replace("printing object", "object"),
        code.replace("part_b", "other"),
    ] {
        let report = check(&read(&unlabeled), &gap(0.2));
        assert!(!report.passed());
        assert_eq!(
            report.uncheckable(),
            [Uncheckable::ObjectLabels {
                feature_name: "slide".into(),
                layer_index: 1
            }]
        );
    }
}

#[test]
fn deepest_contact_is_an_interior_crossing_on_a_later_bead() {
    let path = read(
        "M83\nG0 Z0.2\n; printing object part_a\nG1 X4 E1\nG0 Y1\nG1 X0 E1\n; printing object part_b\n;WIDTH:0.6\nG0 X2 Y0.3\nG1 Y2 E1",
    );
    let report = check(&path, &gap(0.2));
    assert_eq!(report.findings()[0].location_xy, [2., 1.]);
    near(report.findings()[0].measured_mm, -0.51);
}

fn box_print(open_side: bool, open_top: bool) -> Toolpath {
    let mut code = String::from("M83\n; line_width = 0.45\n");
    for (k, z) in [0.2, 0.4, 0.6, 0.8, 1., 1.2].into_iter().enumerate() {
        writeln!(code,";CHANGE_LAYER\n; Z_HEIGHT: {z}\n; FEATURE: Outer wall\nG0 X0 Y0\nG1 X4 E1\nG1 Y4 E1\nG1 X0 E1").unwrap();
        if !open_side || k != 3 {
            code.push_str("G1 Y0 E1\n");
        }
        if k == 0 || k == 5 {
            if k == 5 && open_top {
                continue;
            }
            code.push_str(";TYPE:Solid infill\n");
            for i in 0..=10 {
                writeln!(code, "G0 X0 Y{:.1}\nG1 X4 E1", i as f64 * 0.4).unwrap();
            }
        } else {
            let kind = if k == 4 {
                "Support material interface"
            } else {
                "Support"
            };
            writeln!(code, ";TYPE:{kind}\nG0 X1 Y2\nG1 X3 E1").unwrap();
        }
    }
    read(&code)
}

#[test]
fn support_escape_can_turn_and_change_layers() {
    let specs = ToolpathExpectations {
        support: Some(SupportAccessCheck),
        ..Default::default()
    };
    let sealed = box_print(false, false);
    let report = check(&sealed, &specs);
    assert!(report.uncheckable().is_empty());
    assert_eq!(report.findings().len(), 4);
    for (i, hit) in report.findings().iter().enumerate() {
        assert_eq!(hit.kind, FindingKind::TrappedSupport);
        assert_eq!(hit.layer_index, 2 + i);
        near(hit.z_mm, (2 + i) as f64 * 0.2);
        near(hit.measured_mm, 0.);
        near(hit.required_mm, 0.2);
        assert!((1.0..=3.3).contains(&hit.location_xy[0]));
    }
    assert!(check(&box_print(true, false), &specs).passed());
    assert!(check(&box_print(false, true), &specs).passed());
}

#[test]
fn arc_directions_major_radius_and_chord_error() {
    let path = read(
        "G90\nM83\nG92 E0\n;TYPE:outer WALL\nG0 X2 Y0 Z0.2\nG3 X0 Y2 I-2 J0 E.1 F3000\nG92 E0\nG2 X2 Y0 R2 E0.04\nG3 X0 Y-2 R-2 E.01\nG2 X0 Y2 I0 J2 E-0.1\nG1 X5\nG0 X1 E2",
    );
    let beads = &path.layers()[0].segments;
    assert_eq!(beads.first().unwrap().start, [2., 0.]);
    assert_eq!(beads.last().unwrap().end, [0., -2.]);
    assert!(beads.iter().any(|s| s.end[0] < -1.9));
    assert!(beads.iter().any(|s| s.end == [0., 2.]));
    for s in beads {
        assert_eq!(s.feature, FeatureKind::OuterWall);
        let x = (s.start[0] + s.end[0]) / 2.;
        let y = (s.start[1] + s.end[1]) / 2.;
        assert!(((x * x + y * y).sqrt() - 2.).abs() <= 0.02);
    }
    assert_eq!(path.coverage().total_segments, beads.len());
    assert_eq!(path.coverage().fallback_widths, beads.len());
}

#[test]
fn resets_keep_physical_position_and_travel_hops_do_not_add_layers() {
    let path = read(
        "G90\nM82\nG0 X10 Z.2\nG1 X11 E2\nG1 X12 E2\nG0 Z.6\nG0 Z.2\nG92 X0 E0\nG1X1E1\nG91\nG1 X1 E1\nM83\nG1 Y1 Z.2 E.1\nG1 X1 E.1\nG1 E2",
    );
    assert_eq!(path.coverage().total_layers, 2);
    assert_eq!(path.coverage().total_segments, 4);
    assert_eq!(path.layers()[0].segments[1].start, [12., 0.]);
    assert_eq!(path.layers()[0].segments[1].end, [13., 0.]);
    assert_eq!(path.layers()[1].segments[1].end, [15., 1.]);
    near(path.layers()[1].z_mm, 0.4);
    assert!(!path.coverage().feature_comments);
    assert_eq!(path.coverage().unknown_features, 4);
}

#[test]
fn metadata_absence_and_missing_layers_cannot_pass() {
    let path = read("G1 X10 Z.2 E1");
    let specs = ToolpathExpectations {
        support: Some(SupportAccessCheck),
        walls: vec![WallZoneSpec::new("fin", Probe::Point([1., 0.]), range(), 1).unwrap()],
        bores: vec![BoreSpec::new("pin", [1., 1.], 2., 1., ZRange::new(1., 1.).unwrap()).unwrap()],
        ..Default::default()
    };
    let report = check(&path, &specs);
    assert_eq!(report.uncheckable().len(), 3);
    assert!(
        report
            .uncheckable()
            .contains(&Uncheckable::NoLayers("pin".into()))
    );
    assert_eq!(
        check(&path, &Default::default()).uncheckable(),
        [Uncheckable::NoExpectations]
    );
}

#[test]
fn invalid_geometry_and_malformed_input_fail_at_the_boundary() {
    assert!(ToolpathOptions::new(f64::NAN).is_err());
    assert!(ZRange::new(2., 1.).is_err());
    assert!(BoreSpec::new("pin", [0., 0.], 2., 3., range()).is_err());
    assert!(ClearanceSpec::new("gap", "a", "a", 0.2, range()).is_err());
    let opts = ToolpathOptions::new(0.4).unwrap();
    for line in [
        "G1 XNaN E1",
        "G2 X3 R1 E1",
        "G3 X1 I1 R2 E1",
        "G1 X1 X2 E1",
        "G20",
    ] {
        assert!(matches!(
            parse(&format!("M83\n{line}"), opts),
            Err(ParseError::Line { line: 2, .. })
        ));
    }
    assert_eq!(
        parse("G0 X10\nG1 E1", opts).unwrap_err(),
        ParseError::NoExtrusions
    );
}

#[test]
fn indexed_gap_finds_one_shortfall_in_a_dense_layer() {
    let mut code = String::from("M83\nG0 Z0.2\n");
    for (part, offset) in [("part_a", 0.), ("part_b", 0.7)] {
        writeln!(code, "; printing object {part}").unwrap();
        for i in 0..3000 {
            let x = 2 * (i % 60);
            let y = (2 * (i / 60)) as f64
                + if i == 2791 && offset > 0. {
                    0.35
                } else {
                    offset
                };
            writeln!(code, "G0 X{x} Y{y}\nG1 X{} E.1", x + 1).unwrap();
        }
    }
    let start = Instant::now();
    let path = read(&code);
    let parsed = start.elapsed();
    let report = check(&path, &gap(0.2));
    eprintln!("6000 beads: parse {parsed:?}, total {:?}", start.elapsed());
    assert_eq!(path.coverage().total_segments, 6000);
    assert_eq!(report.findings().len(), 1);
    near(report.findings()[0].measured_mm, -0.07);
    near(report.findings()[0].location_xy[1], 92.175);
}

#[test]
fn adjacent_wall_chords_count_once_at_a_point() {
    let path = read("M83\n;TYPE:Inner wall\nG0 X0 Y0 Z.2\nG1 X1 E1\nG1 X1.1 E1\nG1 Y1 E1");
    let specs = ToolpathExpectations {
        walls: vec![
            WallZoneSpec::new(
                "corner",
                Probe::Point([1.05, 0.05]),
                ZRange::new(0.2, 0.2).unwrap(),
                2,
            )
            .unwrap(),
        ],
        ..Default::default()
    };
    let report = check(&path, &specs);
    assert_eq!(
        report.findings()[0].kind,
        FindingKind::TooFewWallLines {
            measured: 1,
            required: 2
        }
    );
}

#[test]
fn object_coverage_is_checked_for_every_layer_and_every_part_bead() {
    let code = "M83\n;TYPE:Perimeter\nG0 Z.2\n; printing object part_a\nG1 X10 E1\n; printing object part_b\nG0 Y1\nG1 X0 E1\n; stop printing object part_b\nG0 Y.1\nG1 X10 E1\nG0 Z.4\n; printing object part_a\nG1 X1 E1";
    let report = check(&read(code), &gap(0.4));
    assert_eq!(
        report.uncheckable(),
        [1, 2].map(|layer_index| Uncheckable::ObjectLabels {
            feature_name: "slide".into(),
            layer_index
        })
    );
}

#[test]
fn hidden_support_and_excessive_grid_extent_cannot_pass() {
    let specs = ToolpathExpectations {
        support: Some(SupportAccessCheck),
        ..Default::default()
    };
    let path = read(
        "M83\n;TYPE:Support interface\nG1 X10 E1\n;TYPE:Support\nG0 Y2\nG1 X0 E1\n;TYPE:Outer wall\nG0 Y0\nG1 X10 E1",
    );
    assert_eq!(
        check(&path, &specs).uncheckable(),
        [Uncheckable::SupportResolution]
    );
    let path = read(";TYPE:Support\nG1 X10000 Y10000 E1");
    assert_eq!(check(&path, &specs).uncheckable(), [Uncheckable::GridLimit]);
}

#[test]
fn prusa_profile_and_bambu_motion_widths_have_distinct_scopes() {
    let path = read(
        "; external perimeters extrusion width = 0.45mm\n; line_width = 0.4\nM83\n;TYPE:External perimeter\nG1 X1 E1\n; TYPE:Sparse infill\nG1 X2 E1\n; FEATURE: Support interface\n; LINE_WIDTH: 0.38\nG1 X3 E1\n; external_perimeter_extrusion_width = 0",
    );
    let beads = &path.layers()[0].segments;
    assert_eq!(beads.len(), 3);
    for (s, (kind, w)) in beads.iter().zip([
        (FeatureKind::OuterWall, 0.45),
        (FeatureKind::SparseInfill, 0.4),
        (FeatureKind::SupportInterface, 0.38),
    ]) {
        assert_eq!(s.feature, kind);
        near(s.width_mm, w);
    }
    assert_eq!(path.coverage().fallback_widths, 0);
}

const SUPPORT: ToolpathExpectations = ToolpathExpectations {
    bores: Vec::new(),
    walls: Vec::new(),
    clearances: Vec::new(),
    support: Some(SupportAccessCheck),
};

fn wall(name: &str, a: [f64; 2], b: [f64; 2], top: f64, lines: usize) -> WallZoneSpec {
    let range = ZRange::new(0.2, top).unwrap();
    WallZoneSpec::new(name, Probe::Segment(a, b), range, lines).unwrap()
}

fn kinds(path: &Toolpath, specs: &ToolpathExpectations) -> Vec<FindingKind> {
    let mut kinds: Vec<_> = check(path, specs)
        .findings()
        .iter()
        .map(|f| f.kind)
        .collect();
    kinds.dedup();
    kinds
}

/// OrcaSlicer 2.5.4: a box of 10 x 10 x 4 mm around an empty space, with its own support heights
#[test]
fn orca_support_between_the_layers_of_a_sealed_box_stays_trapped() {
    let path = read(include_str!("gcode/sealed.gcode"));
    let only_support = path
        .layers()
        .iter()
        .filter(|l| {
            l.segments.iter().all(|s| {
                matches!(
                    s.feature,
                    FeatureKind::Support | FeatureKind::SupportInterface
                )
            })
        })
        .count();
    assert_eq!(only_support, 6);
    let report = check(&path, &SUPPORT);
    assert!(!report.findings().is_empty());
    for hit in report.findings() {
        assert_eq!(hit.kind, FindingKind::TrappedSupport);
        assert!((0.6..3.4).contains(&hit.z_mm), "{hit:?}");
        assert!(hit.location_xy.iter().all(|v| (101.0..109.0).contains(v)));
    }
    assert_eq!(report.uncheckable(), []);
    let walls = ToolpathExpectations {
        walls: vec![wall("side", [99., 105.], [101.2, 105.], 4., 2)],
        ..Default::default()
    };
    assert!(check(&path, &walls).passed());
}

/// OrcaSlicer 2.5.4: a bored block, a table on support and a fin, behind two purge lines at Z 0.3
#[test]
fn orca_purge_lines_and_support_heights_reject_no_good_part() {
    let path = read(include_str!("gcode/purge.gcode"));
    assert_eq!(path.coverage().custom_segments, 2);
    near(path.layers()[0].z_mm, 0.2);
    let top = ZRange::new(0.2, 1.2).unwrap();
    let block = "tiny_part.stl id:0 copy 0";
    let fin = "tiny_fin.stl id:2 copy 0";
    let specs = ToolpathExpectations {
        bores: vec![BoreSpec::new("bore", [104., 104.], 4., 3.4, top).unwrap()],
        walls: vec![
            wall("block", [99., 104.], [101., 104.], 1.2, 2),
            wall("leg", [99., 114.], [103., 114.], 1.8, 2),
            wall("fin", [110., 103.], [113., 103.], 1.2, 2),
        ],
        clearances: vec![ClearanceSpec::new("apart", block, fin, 2., top).unwrap()],
        support: Some(SupportAccessCheck),
    };
    let report = check(&path, &specs);
    assert!(report.passed(), "{report:?}");
}

/// OrcaSlicer 2.5.4: a bored block and a fin with scarf seams on every loop
#[test]
fn orca_scarf_seams_are_neither_layers_nor_more_walls() {
    let path = read(include_str!("gcode/scarf.gcode"));
    assert_eq!(path.coverage().total_layers, 6);
    let fin = |lines| ToolpathExpectations {
        walls: vec![wall("fin", [110., 103.], [113., 103.], 1.2, lines)],
        bores: vec![BoreSpec::new("bore", [104., 104.], 4., 3.4, range()).unwrap()],
        ..Default::default()
    };
    let report = check(&path, &fin(2));
    assert!(report.passed(), "{report:?}");
    // the seam goes twice over the same place, which does not make a third line
    assert_eq!(
        kinds(&path, &fin(3)),
        [FindingKind::TooFewWallLines {
            measured: 2,
            required: 3
        }]
    );
}

#[test]
fn support_between_two_layers_does_not_open_a_box() {
    let code = |heights: bool| {
        let mut code = String::from("M83\n; line_width = 0.45\n");
        for z in [0.2, 0.4, 0.6, 0.7, 0.8, 1.] {
            writeln!(code, ";LAYER_CHANGE\n;Z:{z}").unwrap();
            if heights {
                let height = if z == 0.7 { 0.1 } else { 0.2 };
                writeln!(code, ";HEIGHT:{height}").unwrap();
            }
            if z != 0.7 {
                code.push_str(
                    ";TYPE:Outer wall\nG0 X0 Y0\nG1 X4 E1\nG1 Y4 E1\nG1 X0 E1\nG1 Y0 E1\n",
                );
            }
            if z == 0.2 || z == 1. {
                code.push_str(";TYPE:Solid infill\n");
                for i in 0..=10 {
                    writeln!(code, "G0 X0 Y{:.1}\nG1 X4 E1", i as f64 * 0.4).unwrap();
                }
            } else {
                code.push_str(";TYPE:Support\nG0 X1 Y2\nG1 X3 E1\n");
            }
        }
        code
    };
    for heights in [false, true] {
        let path = read(&code(heights));
        assert_eq!(path.coverage().inferred_heights > 0, !heights);
        let report = check(&path, &SUPPORT);
        let layers: Vec<_> = report.findings().iter().map(|f| f.layer_index).collect();
        assert_eq!(layers, [2, 3, 4, 5]);
        assert_eq!(report.uncheckable(), []);
    }
    // a wall that is missing without any thickness in the file is not taken for open air
    let broken = code(false).replacen(
        ";Z:0.6\n;TYPE:Outer wall\nG0 X0 Y0\nG1 X4 E1\nG1 Y4 E1\nG1 X0 E1\nG1 Y0 E1\n",
        ";Z:0.6\n",
        1,
    );
    assert_eq!(
        check(&read(&broken), &SUPPORT).uncheckable(),
        [Uncheckable::LayerHeight { layer_index: 5 }]
    );
}

#[test]
fn a_tiny_bead_neither_hides_trapped_support_nor_blocks_the_check() {
    // too short and thin to reach the center of a cell
    let tiny = ";TYPE:Gap infill\n;WIDTH:0.05\nG0 X20.09 Y20.09\nG1 X20.1 E.01\n;WIDTH:0.45\n";
    let with = |code: &str| {
        code.replacen(
            ";LAYER_CHANGE\n;Z:0.6\n",
            &format!(";LAYER_CHANGE\n;Z:0.6\n{tiny}"),
            1,
        )
    };
    let mut code = String::from("M83\n");
    for z in [0.2, 0.4, 0.6, 0.8] {
        writeln!(
            code,
            ";LAYER_CHANGE\n;Z:{z}\n;HEIGHT:0.2\n;TYPE:Outer wall\n;WIDTH:0.45\nG0 X0 Y0\nG1 X4 E1\nG1 Y4 E1\nG1 X0 E1\nG1 Y0 E1"
        )
        .unwrap();
        if z == 0.2 || z == 0.8 {
            code.push_str(";TYPE:Solid infill\n");
            for i in 0..=10 {
                writeln!(code, "G0 X0 Y{:.1}\nG1 X4 E1", i as f64 * 0.4).unwrap();
            }
        } else {
            code.push_str(";TYPE:Support\nG0 X1 Y2\nG1 X3 E1\n");
        }
    }
    let sealed = check(&read(&with(&code)), &SUPPORT);
    assert_eq!(sealed.findings().len(), 2);
    assert_eq!(sealed.uncheckable(), []);
    // support that no cell shows is still told, next to what is proven
    let hidden = with(&code).replace(tiny, &format!("{tiny};TYPE:Support\nG0 X0 Y0\nG1 Y1 E1\n"));
    let report = check(&read(&hidden), &SUPPORT);
    assert_eq!(report.findings().len(), 2);
    assert_eq!(report.uncheckable(), [Uncheckable::SupportResolution]);
}

/// A ring with a bore of 4 mm, a fin and two labeled lines on every layer up to a height
fn tower(heights: impl Iterator<Item = f64>) -> String {
    let mut code = String::from("M83\n; line_width = 0.4\n");
    for z in heights {
        writeln!(
            code,
            ";LAYER_CHANGE\n;Z:{z:.1}\n;HEIGHT:0.2\n;TYPE:Outer wall\n; printing object part_a\nG0 X2.2 Y0\nG3 I-2.2 J0 E1\nG0 X10\nG1 Y5 E1\n; printing object part_b\nG0 X12 Y0\nG1 Y5 E1"
        )
        .unwrap();
    }
    code
}

fn every_feature(top: f64) -> [ToolpathExpectations; 3] {
    let range = ZRange::new(0.2, top).unwrap();
    [
        ToolpathExpectations {
            bores: vec![BoreSpec::new("bore", [0., 0.], 4., 3.5, range).unwrap()],
            ..Default::default()
        },
        ToolpathExpectations {
            walls: vec![wall("fin", [9., 2.], [11., 2.], top, 1)],
            ..Default::default()
        },
        gap(top),
    ]
}

#[test]
fn a_feature_has_to_reach_over_its_whole_height() {
    let full = read(&tower((1..=100).map(|k| k as f64 * 0.2)));
    let cut = read(&tower((1..=10).map(|k| k as f64 * 0.2)));
    let broken = read(&tower(
        (1..=100).filter(|k| *k != 50).map(|k| k as f64 * 0.2),
    ));
    for specs in every_feature(20.) {
        assert!(check(&full, &specs).passed());
        for (path, layer, z, missing) in [(&cut, 10, 2., 18.), (&broken, 49, 9.8, 0.2)] {
            let report = check(path, &specs);
            assert_eq!(report.findings().len(), 1, "{report:?}");
            let hit = &report.findings()[0];
            assert_eq!(hit.kind, FindingKind::UnprintedHeight);
            assert_eq!(hit.layer_index, layer);
            near(hit.z_mm, z);
            near(hit.measured_mm, 0.);
            near(hit.required_mm, missing);
        }
    }
    // the last layer can end below the nominal top, by less than its thickness
    for specs in every_feature(20.15) {
        assert!(check(&full, &specs).passed());
    }
}

#[test]
fn an_empty_place_is_no_bore() {
    let bore_at = |x: f64| ToolpathExpectations {
        bores: vec![BoreSpec::new("bore", [x, 0.], 4., 3.5, range()).unwrap()],
        ..Default::default()
    };
    let path = read(&tower((1..=6).map(|k| k as f64 * 0.2)));
    assert!(check(&path, &bore_at(0.)).passed());
    let report = check(&path, &bore_at(1000.));
    assert_eq!(report.findings().len(), 6);
    let hit = &report.findings()[2];
    assert_eq!(hit.kind, FindingKind::MissingBoreWall);
    assert_eq!(hit.layer_index, 3);
    near(hit.measured_mm, 0.);
    near(hit.required_mm, 3.5 * std::f64::consts::PI);
    // half of the ring on one layer is no wall around it, nor is infill
    let ring = "G0 X2.2 Y0\nG3 I-2.2 J0 E1";
    for other in [
        "G0 X2.2 Y0\nG3 X-2.2 I-2.2 J0 E1".to_owned(),
        format!(";TYPE:Sparse infill\n{ring}\n;TYPE:Outer wall"),
    ] {
        let code = tower((1..=6).map(|k| k as f64 * 0.2)).replacen(ring, &other, 1);
        let report = check(&read(&code), &bore_at(0.));
        assert_eq!(report.findings().len(), 1);
        assert_eq!(report.findings()[0].kind, FindingKind::MissingBoreWall);
        assert_eq!(report.findings()[0].layer_index, 1);
    }
}

#[test]
fn objects_that_meet_on_neighboring_layers_are_fused() {
    // the second layer of b goes over the first of a. Side by side they are 0.6 mm apart
    let code = |second: &str| {
        format!(
            "M83\n; line_width = 0.4\n;TYPE:Outer wall\n\
             ;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n; printing object part_a\nG0 X0 Y0\nG1 X10 E1\n\
             ; printing object part_b\nG0 X0 Y5\nG1 X10 E1\n\
             ;LAYER_CHANGE\n;Z:0.4\n;HEIGHT:0.2\n; printing object part_a\nG0 X0 Y-5\nG1 X10 E1\n\
             ; printing object part_b\nG0 X0 Y{second}\nG1 X10 E1\n"
        )
    };
    let report = check(&read(&code("0")), &gap(0.4));
    assert_eq!(report.uncheckable(), []);
    assert_eq!(report.findings().len(), 1);
    let hit = &report.findings()[0];
    assert_eq!(hit.kind, FindingKind::Fused);
    assert_eq!(hit.layer_index, 2);
    near(hit.measured_mm, 0.);
    let narrow = check(&read(&code("0.5")), &gap(0.4));
    assert_eq!(narrow.findings()[0].kind, FindingKind::NarrowGap);
    near(narrow.findings()[0].measured_mm, 0.1);
    assert!(check(&read(&code("0.6")), &gap(0.4)).passed());
}

#[test]
fn support_and_brim_are_no_part_of_an_object() {
    let code = "M83\n; line_width = 0.4\n;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n;TYPE:Outer wall\n\
        ; printing object part_a\nG0 X0 Y0\nG1 X10 E1\n;TYPE:Support\nG0 X0 Y4.9\nG1 X10 E1\n\
        ;TYPE:Brim\nG0 X0 Y4.8\nG1 X10 E1\n\
        ;TYPE:Outer wall\n; printing object part_b\nG0 X0 Y5\nG1 X10 E1\n";
    assert!(check(&read(code), &gap(0.2)).passed());
    let only_support = code.replacen("Outer wall", "Support", 1);
    assert_eq!(
        check(&read(&only_support), &gap(0.2)).uncheckable(),
        [Uncheckable::ObjectLabels {
            feature_name: "slide".into(),
            layer_index: 1
        }]
    );
}

#[test]
fn layers_of_another_object_hide_no_wall() {
    // a has layers of 0.2 mm and b of 0.3 mm, so most heights have only one of them
    let mut tops: Vec<_> = (1..=6)
        .map(|k| (k * 200, "part_a", 0.2, 0))
        .chain((1..=4).map(|k| (k * 300, "part_b", 0.3, 5)))
        .collect();
    tops.sort_unstable_by_key(|t| t.0);
    let mut code = String::from("M83\n; line_width = 0.4\n;TYPE:Outer wall\n");
    for (z, object, height, y) in tops {
        writeln!(
            code,
            ";LAYER_CHANGE\n;Z:{}\n;HEIGHT:{height}\n; printing object {object}\nG0 X0 Y{y}\nG1 X10 E1",
            f64::from(z) / 1000.
        )
        .unwrap();
    }
    let path = read(&code);
    let specs = ToolpathExpectations {
        walls: vec![
            wall("a", [5., -1.], [5., 1.], 1.2, 1),
            wall("b", [5., 4.], [5., 6.], 1.2, 1),
        ],
        ..gap(1.2)
    };
    let report = check(&path, &specs);
    assert!(report.passed(), "{report:?}");
}

#[test]
fn printer_offset_and_end_code_do_not_move_layers() {
    let path = read(
        "; z_offset = 0.15\nM83\n;TYPE:Custom\nG1 Z0.4 F600\nG1 X50 E9\n\
         ;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n;TYPE:Outer wall\nG1 X0 Z0.35\nG1 X10 E1\n\
         ;LAYER_CHANGE\n;Z:0.4\n;HEIGHT:0.2\nG1 Z0.55\nG1 X0 E1\n\
         ;TYPE:Custom\nG1 Z30\nG1 X200 E5\nG1 X0 E5",
    );
    let heights: Vec<_> = path.layers().iter().map(|l| l.z_mm).collect();
    assert_eq!(heights, [0.2, 0.4]);
    assert_eq!(path.coverage().total_segments, 2);
    assert_eq!(path.coverage().custom_segments, 3);
}

#[test]
fn small_hostile_files_stay_small() {
    let opts = ToolpathOptions::new(0.4).unwrap();
    // chords of 0.02 mm on arcs of 1000 km
    let arcs = "M83\n".to_owned()
        + &"G2 X0 Y0 I1e8 J0 E1\n"
            .replace("1e8", "100000000")
            .repeat(40);
    assert!(matches!(
        parse(&arcs, opts),
        Err(ParseError::Line {
            reason: "too many deposited segments",
            ..
        })
    ));
    let label = "x".repeat(1000);
    let path = read(&format!(
        "M83\n; printing object {label}\nG0 X50000 Y0\nG3 I-50000 J0 E1"
    ));
    assert!(path.coverage().total_segments > 2_000);
    assert_eq!(path.objects(), [label.as_str()]);
    let object = path.layers()[0].segments[0].object.unwrap();
    assert_eq!(path.object_name(object), label);
    // two objects of the same crossing lines, where every pair is close
    let mut code = String::from("M83\n;TYPE:Outer wall\n;WIDTH:100\n");
    for part in ["part_a", "part_b"] {
        writeln!(code, "; printing object {part}").unwrap();
        code.push_str(&"G1 X1 Z.2 E1\nG1 X0 E1\n".repeat(10_000));
    }
    let start = Instant::now();
    let report = check(&read(&code), &gap(0.2));
    assert!(
        report
            .uncheckable()
            .contains(&Uncheckable::WorkLimit("slide".into()))
    );
    // very wide beads on the largest grid
    let mut code = String::from("M83\n;TYPE:Support\n;WIDTH:100\nG0 Z.2\n");
    code.push_str(&"G1 X600 Y600 E1\nG1 X0 Y0 E1\n".repeat(4_000));
    assert_eq!(
        check(&read(&code), &SUPPORT).uncheckable(),
        [Uncheckable::WorkLimit("support".into())]
    );
    assert!(start.elapsed() < Duration::from_secs(60));
}

#[test]
fn firmware_macros_and_notes_are_not_motion() {
    let path = read(
        "MMU_START_SETUP INITIAL_TOOL=0\nGET_POSITION\nMESH_LOAD\nNOZZLE_WIPE\nBED_MESH_PROFILE LOAD=default\n\
         G28 ; z: up\nM83\nG92.1\nG92 E0\nG1 X1 F ; width: wide\n;WIDTH:0\n; z: up\n;HEIGHT:low\nN12 G1 X9 E3 (hi; there) Z.2*71\n\
         G1 (first) X10 (then) E1\nM117 (done",
    );
    assert_eq!(path.coverage().total_segments, 2);
    assert_eq!(path.coverage().ignored_commands, 7);
    let beads = &path.layers()[0].segments;
    assert_eq!((beads[0].start, beads[0].end), ([1., 0.], [9., 0.]));
    assert_eq!(beads[1].end, [10., 0.]);
    near(path.layers()[0].z_mm, 0.2);
    near(beads[0].width_mm, 0.42);
    let opts = ToolpathOptions::new(0.4).unwrap();
    for line in [
        "G1 X E1",
        "G1 X1..2 E1",
        "G1.5 X1 E1",
        "G5 X1 E1",
        "G 1 X1 E1",
        "G1 X1 E",
    ] {
        assert!(
            matches!(parse(line, opts), Err(ParseError::Line { line: 1, .. })),
            "{line}"
        );
    }
    // these registers are of the program, and the bead stays where the nozzle is
    let path = read("M83\nG1 X5 Z.2\nG92 X0\nG92.1\nG1 X6 E1");
    assert_eq!(path.layers()[0].segments[0].start, [5., 0.]);
    assert_eq!(path.layers()[0].segments[0].end, [6., 0.]);
}

/// Two rings of a bore of 4 mm, and one more bead whose top is at a height
fn bore_with(bead: &str) -> String {
    let mut code = String::from("M83\n; line_width = 0.4\n");
    for z in [0.2, 0.4] {
        writeln!(
            code,
            ";LAYER_CHANGE\n;Z:{z}\n;HEIGHT:0.2\n;TYPE:Outer wall\nG0 X2.2 Y0 Z{z}\nG3 I-2.2 J0 E1"
        )
        .unwrap();
    }
    code + bead
}

fn bore_in(low: f64, high: f64) -> ToolpathExpectations {
    let range = ZRange::new(low, high).unwrap();
    ToolpathExpectations {
        bores: vec![BoreSpec::new("bore", [0., 0.], 4., 3.5, range).unwrap()],
        ..Default::default()
    }
}

#[test]
fn support_that_hangs_down_into_the_range_closes_a_bore() {
    let hanging = ";LAYER_CHANGE\n;Z:0.5\n;HEIGHT:0.2\n;TYPE:Support\nG0 X-3 Y0 Z0.5\nG1 X3 E1\n";
    assert!(check(&read(&bore_with("")), &bore_in(0.2, 0.4)).passed());
    let path = read(&bore_with(hanging));
    let report = check(&path, &bore_in(0.2, 0.4));
    assert_eq!(report.uncheckable(), []);
    assert_eq!(report.findings().len(), 1, "{report:?}");
    let hit = &report.findings()[0];
    assert_eq!(hit.kind, FindingKind::ClosedBore);
    assert_eq!(hit.layer_index, 3);
    near(hit.z_mm, 0.5);
    // plastic that only starts where the range ends is above it
    let above = hanging.replace("0.5", "0.6");
    assert!(check(&read(&bore_with(&above)), &bore_in(0.2, 0.4)).passed());
}

#[test]
fn a_height_between_two_layers_is_of_the_lower_one() {
    // the ring on the second layer is a line across the bore
    let code = bore_with("").replace("Z0.4\nG3 I-2.2 J0 E1", "Z0.4\nG1 X-2.2 E1");
    let path = read(&code);
    let report = check(&path, &bore_in(0.2, 0.2));
    assert!(report.passed(), "{report:?}");
    for inside in [0.205, 0.3, 0.4] {
        let report = check(&path, &bore_in(inside, inside));
        assert_eq!(report.findings()[0].kind, FindingKind::ClosedBore);
        assert_eq!(report.findings()[0].layer_index, 2);
    }
}

#[test]
fn a_thin_bead_outside_the_range_closes_no_bore() {
    let thin = ";HEIGHT:0.05\n;TYPE:Support\nG0 X-3 Y0\nG1 X3 E1\n";
    let path = read(&bore_with(thin));
    assert_eq!(path.layers().len(), 2);
    let report = check(&path, &bore_in(0.25, 0.30));
    assert!(report.passed(), "{report:?}");
    // the same bead is in the way of a range that goes over it
    assert_eq!(kinds(&path, &bore_in(0.25, 0.4)), [FindingKind::ClosedBore]);
}

#[test]
fn a_thin_track_outside_the_range_fuses_no_objects() {
    let code = "M83\n; line_width = 0.4\n;TYPE:Outer wall\n\
        ;LAYER_CHANGE\n;Z:0.4\n;HEIGHT:0.4\n; printing object part_a\nG0 X0 Y0 Z0.4\nG1 X10 E1\n\
        ; printing object part_b\nG0 X0 Y5\nG1 X10 E1\n\
        ;HEIGHT:0.05\nG0 X0 Y0.1\nG1 X10 E1\n";
    let slide = |low: f64, high: f64| {
        let range = ZRange::new(low, high).unwrap();
        ToolpathExpectations {
            clearances: vec![ClearanceSpec::new("slide", "part_a", "part_b", 0.2, range).unwrap()],
            ..Default::default()
        }
    };
    let path = read(code);
    let report = check(&path, &slide(0.1, 0.3));
    assert!(report.passed(), "{report:?}");
    assert_eq!(kinds(&path, &slide(0.1, 0.4)), [FindingKind::Fused]);
}

#[test]
fn a_print_of_many_breaks_is_checked_in_bounded_time() {
    // a bead of 0.2 mm for every 0.4 mm
    let mut code = String::from("M83\n; line_width = 0.4\n;TYPE:Outer wall\n");
    for k in 1..=128_000 {
        let z = f64::from(k) * 0.4;
        writeln!(
            code,
            ";LAYER_CHANGE\n;Z:{z:.1}\n;HEIGHT:0.2\nG0 X-5 Y5 Z{z:.1}\nG1 X5 E1"
        )
        .unwrap();
    }
    let path = read(&code);
    let start = Instant::now();
    let report = check(&path, &bore_in(0.4, 51_200.));
    let took = start.elapsed();
    eprintln!(
        "128000 layers: {took:?}, {} findings",
        report.findings().len()
    );
    let breaks: Vec<_> = report
        .findings()
        .iter()
        .filter(|f| f.kind == FindingKind::UnprintedHeight)
        .collect();
    assert_eq!(breaks.len(), 127_999);
    for (k, hit) in breaks.iter().enumerate() {
        assert_eq!(hit.layer_index, k + 1);
        near(hit.z_mm, (k + 1) as f64 * 0.4);
    }
    assert!(took < Duration::from_secs(5), "{took:?}");
}

/// A bore of 4 mm, and a move across it whose E is plastic only when it is relative
fn mode_switch(flavor: &str, modes: &str) -> String {
    format!(
        "; gcode_flavor = {flavor}\nG90\nM82\n;TYPE:Outer wall\nG0 X2.2 Y0 Z0.2\nG3 I-2.2 J0 E1\n\
         {modes}\nG0 X-4.4\nG1 X4.4 E0.1\n"
    )
}

#[test]
fn relative_motion_of_marlin_makes_extrusion_relative() {
    let path = parse(
        &mode_switch("marlin2", "G91"),
        ToolpathOptions::new(0.4).unwrap(),
    )
    .unwrap();
    let report = check(&path, &bore_in(0.2, 0.2));
    assert_eq!(report.uncheckable(), []);
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.findings()[0].kind, FindingKind::ClosedBore);
}

#[test]
fn each_firmware_reads_extrusion_after_a_mode_switch_by_its_own_rule() {
    let read = |flavor: &str, modes: &str| {
        parse(
            &mode_switch(flavor, modes),
            ToolpathOptions::new(0.4).unwrap(),
        )
        .unwrap()
    };
    let closed = Some(FindingKind::ClosedBore);
    let absolute = "G92 E1\nG91\nM82";
    let back = "M83\nG91\nG90\nG92 E1";
    for (flavor, modes, expected) in [
        ("klipper", "G91", closed),
        ("reprapfirmware", "G91", None),
        ("marlin2", absolute, None),
        ("klipper", absolute, closed),
        ("reprapfirmware", absolute, None),
        // G90 takes the M83 of Marlin 2 away, but not that of the others
        ("marlin2", back, None),
        ("klipper", back, closed),
        ("reprapfirmware", back, closed),
        // every firmware reads these the same way
        ("marlin", "G91\nM83", closed),
        ("", "G91\nM83", closed),
    ] {
        let path = read(flavor, modes);
        assert_eq!(path.coverage().uncertain_extrusion, None);
        let report = check(&path, &bore_in(0.2, 0.2));
        assert_eq!(report.uncheckable(), [], "{flavor} {modes}");
        let found: Vec<_> = report.findings().iter().map(|f| f.kind).collect();
        assert_eq!(found, Vec::from_iter(expected), "{flavor} {modes}");
    }
}

#[test]
fn extrusion_that_only_the_firmware_can_tell_is_no_pass() {
    let opts = ToolpathOptions::new(0.4).unwrap();
    let twice = "klipper\n; gcode_flavor = marlin2";
    for flavor in ["marlin", "repetier", twice] {
        let code = mode_switch(flavor, "G91");
        let line = 1 + code.lines().position(|l| l == "G1 X4.4 E0.1").unwrap();
        let path = parse(&code, opts).unwrap();
        assert_eq!(path.coverage().uncertain_extrusion, Some(line));
        let report = check(&path, &bore_in(0.2, 0.2));
        assert!(!report.passed());
        assert_eq!(report.uncheckable(), [Uncheckable::ExtrusionMode { line }]);
        // custom G-code behind the last bead is no part of the print, and before it is
        let end = code.replace("G91\n", "G91\n;TYPE:Custom\n");
        let path = parse(&end, opts).unwrap();
        assert!(check(&path, &bore_in(0.2, 0.2)).passed());
        let inside = format!("{end}G90\nM83\n;TYPE:Outer wall\nG0 X5 Y5\nG1 X6 E1\n");
        let path = parse(&inside, opts).unwrap();
        assert_eq!(
            check(&path, &bore_in(0.2, 0.2)).uncheckable(),
            [Uncheckable::ExtrusionMode { line: line + 1 }]
        );
    }
    assert!(matches!(
        parse("M82\nG92 E1\nG91\nG1 X4 E0.1", opts),
        Err(ParseError::Line { line: 4, .. })
    ));
}

#[test]
fn a_layer_that_is_partly_in_the_range_needs_the_wall_of_a_bore() {
    let code = "M83\n;WIDTH:0.4\n;TYPE:Outer wall\n;HEIGHT:0.2\nG0 Z0.2 X2.2 Y0\nG3 I-2.2 J0 E1\n\
        ;TYPE:Solid infill\nG0 Z0.4 X9 Y9\nG1 X10 E1\n";
    let path = parse(code, ToolpathOptions::new(0.4).unwrap()).unwrap();
    let report = check(&path, &bore_in(0.1, 0.3));
    assert_eq!(report.uncheckable(), []);
    assert_eq!(report.findings().len(), 1, "{report:?}");
    let hit = &report.findings()[0];
    assert_eq!(hit.kind, FindingKind::MissingBoreWall);
    assert_eq!(hit.layer_index, 2);
    near(hit.z_mm, 0.4);
    near(hit.measured_mm, 0.);
    assert!(check(&path, &bore_in(0.1, 0.2)).passed());
}

/// Layers from bottoms to tops with only a line of one object, away from all features
fn bare_layers(spans: &[(f64, f64)]) -> Toolpath {
    let mut code = String::from("M83\n; line_width = 0.4\n; printing object part_a\n");
    for (bottom, top) in spans {
        writeln!(
            code,
            ";LAYER_CHANGE\n;Z:{top}\n;HEIGHT:{:.3}\n;TYPE:Solid infill\nG0 X20 Y20 Z{top}\nG1 X30 E1",
            top - bottom
        )
        .unwrap();
    }
    read(&code)
}

/// The layers that a range takes. Each one lacks the wall of a bore, a fin and an object
fn layers_in(path: &Toolpath, low: f64, high: f64) -> Vec<usize> {
    let range = ZRange::new(low, high).unwrap();
    let found = |specs: &ToolpathExpectations, own: FindingKind| -> Vec<usize> {
        let report = check(path, specs);
        assert_eq!(report.uncheckable(), []);
        let hits = report.findings().iter().filter(|f| f.kind == own);
        hits.map(|f| f.layer_index).collect()
    };
    let bore = found(&bore_in(low, high), FindingKind::MissingBoreWall);
    let probe = Probe::Segment([9., 2.], [11., 2.]);
    let fin = ToolpathExpectations {
        walls: vec![WallZoneSpec::new("fin", probe, range, 1).unwrap()],
        ..Default::default()
    };
    let missing = FindingKind::MissingWall { required: 1 };
    assert_eq!(found(&fin, missing), bore, "{low} to {high}");
    let slide = ToolpathExpectations {
        clearances: vec![ClearanceSpec::new("slide", "part_a", "part_b", 0.2, range).unwrap()],
        ..Default::default()
    };
    let unlabeled = bore.iter().map(|&layer_index| Uncheckable::ObjectLabels {
        feature_name: "slide".into(),
        layer_index,
    });
    assert_eq!(
        check(path, &slide).uncheckable(),
        Vec::from_iter(unlabeled),
        "{low} to {high}"
    );
    bore
}

#[test]
fn every_check_takes_all_layers_that_share_some_height_with_the_range() {
    let path = bare_layers(&[(0., 0.2), (0.2, 0.4), (0.4, 0.6)]);
    for (low, high, layers) in [
        // partly in the range at its upper end, its lower end and at both
        (0.1, 0.3, &[1, 2][..]),
        (0.1, 0.2, &[1]),
        (0.3, 0.5, &[2, 3]),
        (0.1, 0.5, &[1, 2, 3]),
        // all of the range is in one layer
        (0.25, 0.35, &[2]),
        (0.05, 0.05, &[1]),
        (0.3, 0.3, &[2]),
        // a height between two layers is of the lower one
        (0.2, 0.4, &[1, 2]),
        (0.21, 0.4, &[1, 2]),
        (0.22, 0.4, &[2]),
        (0.2, 0.2, &[1]),
        (0.4, 0.4, &[2]),
        (0.6, 0.6, &[3]),
        // rounding in the file takes no layer in, and a thin overlap is no rounding
        (0.1, 0.205, &[1]),
        (0.1, 0.21, &[1]),
        (0.1, 0.22, &[1, 2]),
        (0.1, 0.25, &[1, 2]),
        (0.25, 0.42, &[2, 3]),
        // unless the whole range is as thin
        (0.205, 0.21, &[1, 2]),
        (0.23, 0.24, &[2]),
    ] {
        assert_eq!(layers_in(&path, low, high), layers, "{low} to {high}");
    }
    // the same with faces that the file has rounded
    let path = bare_layers(&[(0., 0.2), (0.195, 0.4)]);
    assert_eq!(layers_in(&path, 0.1, 0.2), [1]);
    assert_eq!(layers_in(&path, 0.1, 0.22), [1, 2]);
}

#[test]
fn breaks_are_found_between_the_same_layers_that_need_a_wall() {
    let breaks = |path: &Toolpath, low: f64, high: f64| -> Vec<(usize, f64, f64)> {
        let report = check(path, &bore_in(low, high));
        let hits = report.findings().iter();
        hits.filter(|f| f.kind == FindingKind::UnprintedHeight)
            .map(|f| (f.layer_index, f.z_mm, f.required_mm))
            .collect()
    };
    let whole = bare_layers(&[(0., 0.2), (0.2, 0.4), (0.4, 0.6)]);
    for (low, high) in [(0.1, 0.3), (0.2, 0.4), (0.2, 0.2), (0.25, 0.35), (0.1, 0.7)] {
        assert_eq!(breaks(&whole, low, high), [], "{low} to {high}");
    }
    let broken = bare_layers(&[(0., 0.2), (0.25, 0.45)]);
    for (low, high, layers) in [
        (0.1, 0.3, &[1, 2][..]),
        (0.2, 0.3, &[1, 2]),
        (0.2, 0.27, &[1, 2]),
        (0.1, 0.45, &[1, 2]),
    ] {
        assert_eq!(layers_in(&broken, low, high), layers, "{low} to {high}");
        let found = breaks(&broken, low, high);
        assert_eq!(found.len(), 1, "{low} to {high}: {found:?}");
        assert_eq!(found[0].0, 1);
        near(found[0].1, 0.2);
        near(found[0].2, 0.05);
    }
    // the upper layer only starts where these end
    for (low, high) in [(0.1, 0.25), (0.2, 0.25)] {
        assert_eq!(layers_in(&broken, low, high), [1]);
        assert_eq!(breaks(&broken, low, high), []);
    }
    // a range as thin as two roundings, with a break inside
    let thin = bare_layers(&[(0., 0.2), (0.211, 0.411)]);
    assert_eq!(layers_in(&thin, 0.2, 0.222), [1, 2]);
    assert_eq!(breaks(&thin, 0.2, 0.222).len(), 1);
    assert_eq!(layers_in(&thin, 0.2, 0.2215), [1, 2]);
}

/// Two squares 1 mm apart on two layers, with the comments of a slicer before and after each
fn two_squares(labels: impl Fn(usize, bool) -> String) -> Toolpath {
    let mut code = String::from("G90\nM83\nG92 E0\nG28\n");
    for layer in 0..2 {
        let z = 0.2 * f64::from(layer + 1);
        write!(
            code,
            ";LAYER_CHANGE\n;Z:{z:.1}\n;HEIGHT:0.2\nG1 Z{z:.1}\n;TYPE:Outer wall\n;WIDTH:0.4\n"
        )
        .unwrap();
        for side in 0..2 {
            // the squares change places in the order, as slicers do it to save travel
            let object = if layer == 0 { side } else { 1 - side };
            let x = 10.0 + 21.4 * object as f64;
            let (before, after) = (labels(object, true), labels(object, false));
            write!(
                code,
                "{before}G1 X{} Y30 E0.4\nG1 X{} Y30 E0.4\nG1 X{} Y10 E0.4\nG1 X{x} Y10 E0.4\n{after}",
                x,
                x + 20.0,
                x + 20.0,
            )
            .unwrap();
        }
    }
    read(&code)
}

fn square_labels(path: &Toolpath) -> Vec<Option<&str>> {
    let beads = path.layers().iter().flat_map(|l| &l.segments);
    beads
        .map(|b| b.object.map(|id| path.object_name(id)))
        .collect()
}

#[test]
fn a_late_stop_of_one_object_keeps_the_label_of_the_next() {
    const NAMES: [&str; 2] = ["left id:0 copy 0", "right id:1 copy 0"];
    // OrcaSlicer names an object at once, and writes the numbers on its first move
    let waiting = std::cell::Cell::new("");
    let path = two_squares(|object, is_start| {
        let (name, x, y) = (NAMES[object], 10.0 + 21.4 * object as f64, 10);
        if !is_start {
            waiting.set(
                [
                    "; stop printing object, unique label id: 8\nM625\n",
                    "; stop printing object, unique label id: 12\nM625\n",
                ][object],
            );
            return format!("; stop printing object {name}\n");
        }
        let (late, number) = (waiting.take(), [8, 12][object]);
        format!(
            "; printing object {name}\nG1 X{x} Y{y} F6000\n{late}; start printing object, unique label id: {number}\nM624 CAAAAAAAAAA=\n"
        )
    });
    let [left, right] = NAMES.map(Some);
    let expected = [[left; 4], [right; 4], [right; 4], [left; 4]].concat();
    assert_eq!(square_labels(&path), expected);
    assert_eq!(path.coverage().unlabeled_segments, 0);
    let gap = |least| ToolpathExpectations {
        clearances: vec![
            ClearanceSpec::new(
                "slide",
                NAMES[0],
                NAMES[1],
                least,
                ZRange::new(0.2, 0.4).unwrap(),
            )
            .unwrap(),
        ],
        ..Default::default()
    };
    // the middles of the walls are 1.4 mm apart, and each wall is 0.4 mm wide
    assert!(check(&path, &gap(0.9)).passed());
    let report = check(&path, &gap(1.1));
    assert_eq!(report.uncheckable(), []);
    assert_eq!(report.findings()[0].kind, FindingKind::NarrowGap);
    near(report.findings()[0].measured_mm, 1.0);
}

#[test]
fn a_stop_without_a_name_ends_the_object_where_no_stop_has_one() {
    // Bambu Studio for the printers of others: only the start has a name too
    let numbered = two_squares(|object, is_start| {
        let x = 10.0 + 21.4 * object as f64;
        if is_start {
            format!(
                "; start printing object, unique label id: {object}\n; printing object square_id_{object}_copy_0\nG1 X{x} Y10\n"
            )
        } else {
            format!(
                "; stop printing object, unique label id: {object}\n;TYPE:Inner wall\nG1 X{x} Y12 E0.1\n"
            )
        }
    });
    let [a, b] = ["square_id_0_copy_0", "square_id_1_copy_0"].map(Some);
    let expected = [a, a, a, a, None, b, b, b, b, None];
    assert_eq!(square_labels(&numbered)[..10], expected);

    for (stop, label) in [
        ("; stop printing object", None),
        ("; stop printing object part_a", None),
        ("; stop printing object part_b", Some("part_a")),
        ("; stop printing object part_a copy 1", Some("part_a")),
        ("; STOP PRINTING OBJECT part_a", None),
    ] {
        let code = format!(
            "M83\nG0 Z0.2\n; printing object part_a\nG1 X10 E1\n{stop}\nG1 X20 E1\n; stop printing object z"
        );
        let path = read(&code);
        assert_eq!(square_labels(&path), [Some("part_a"), label], "{stop}");
    }
    // numbers only, as on the printers of Bambu Lab, name nothing
    let path = read(
        "M83\nG0 Z0.2\n; start printing object, unique label id: 7\nG1 X10 E1\n; stop printing object, unique label id: 7",
    );
    assert!(!path.coverage().object_labels);
    assert_eq!(square_labels(&path), [None]);
}
