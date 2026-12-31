//! Lengths and plane angles in a STEP representation context

#[path = "files/step_sample.rs"]
pub mod step_sample;

use feruscad_files::{ImportError, ImportErrorKind::BadUnit, StepFault, StepModel, read_step};
use feruscad_kernel::{FaceNumber, Id, ORIGIN, Surface, Tolerance};

/// A ball of radius one. The assembly, if present, places representation #30.
fn ball(units: &str, extra: &str) -> Result<StepModel, ImportError> {
    let text = format!(
        "ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_NAME('','',(''),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));
#3=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#4=(CONVERSION_BASED_UNIT('DEGREE',#7)NAMED_UNIT(#8)PLANE_ANGLE_UNIT());
#5=(CONVERSION_BASED_UNIT('CENTIMETRE',#9)LENGTH_UNIT()NAMED_UNIT(#10));
#6=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());
#7=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.017453292519943295),#3);
#8=DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.);
#9=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(10.),#1);
#10=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);
#11=(CONVERSION_BASED_UNIT('DEG',#7)NAMED_UNIT(#8)PLANE_ANGLE_UNIT());
#12=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT(({units}))
     REPRESENTATION_CONTEXT('',''));
#20=CARTESIAN_POINT('',(0.,0.,0.));
#21=AXIS2_PLACEMENT_3D('',#20,$,$);
#22=SPHERICAL_SURFACE('',#21,1.);
#23=CARTESIAN_POINT('',(0.,0.,1.));
#24=VERTEX_POINT('',#23);
#25=VERTEX_LOOP('',#24);
#26=FACE_OUTER_BOUND('',#25,.T.);
#27=ADVANCED_FACE('',(#26),#22,.T.);
#28=CLOSED_SHELL('',(#27));
#29=MANIFOLD_SOLID_BREP('ball',#28);
#30=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#29),#12);
{extra}
ENDSEC;
END-ISO-10303-21;"
    );
    read_step(text.as_bytes(), Tolerance::STANDARD)
}

fn conflict(first: &str, reversed: &str) {
    let error = ball(first, "").unwrap_err();
    assert_eq!(error.kind, BadUnit);
    assert_eq!(ball(reversed, "").unwrap_err(), error);
}

#[test]
fn millimeters_and_centimeters_conflict_in_either_order() {
    conflict("#1,#2,#3", "#2,#1,#3");
}

#[test]
fn radians_and_degrees_conflict_in_either_order() {
    conflict("#1,#3,#4", "#1,#4,#3");
}

#[test]
fn equivalent_units_keep_the_same_radius_in_millimeters() {
    for units in ["#2", "#5,#4", "#2,#5,#4,#11,#6", "#5,#2,#11,#4,#6"] {
        let model = ball(units, "").unwrap();
        assert_eq!(model.unit, Some(10.0));
        let solid = model.bodies[0].solid().unwrap();
        let radius = solid.points().iter().map(|p| p.len()).fold(0.0, f64::max);
        assert!((radius - 10.0).abs() < 1e-9, "{units}: {radius}");
    }
}

#[test]
fn feet_in_inches_and_meters_give_the_same_scale_in_either_order() {
    let feet = "#40=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.));
#41=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#1);
#42=(CONVERSION_BASED_UNIT('INCH',#41)LENGTH_UNIT()NAMED_UNIT(#10));
#43=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(12.),#42);
#44=(CONVERSION_BASED_UNIT('FOOT',#43)LENGTH_UNIT()NAMED_UNIT(#10));
#45=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.3048),#40);
#46=(CONVERSION_BASED_UNIT('FOOT',#45)LENGTH_UNIT()NAMED_UNIT(#10));
#47=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.3048006096012192),#40);
#48=(CONVERSION_BASED_UNIT('US SURVEY FOOT',#47)LENGTH_UNIT()NAMED_UNIT(#10));";
    for units in ["#44,#46", "#46,#44"] {
        assert_eq!(ball(units, feet).unwrap().unit, Some(12.0 * 25.4));
    }
    for units in ["#46,#48", "#48,#46"] {
        assert_eq!(ball(units, feet).unwrap_err().kind, BadUnit);
    }
}

#[test]
fn rounded_degrees_keep_the_cone_angle_in_either_order() {
    let full = "0.017453292519943295";
    let rounded = "0.0174532926";
    for sizes in [[full, rounded], [rounded, full]] {
        let mut sample = step_sample::Sample::default();
        // The first frame in any_bar is the axis at the lower rim.
        let side = "CONICAL_SURFACE('',#8,5.,45.)";
        let cone = sample.any_bar("cone", [5.0, 10.0], [0.0, 5.0], Some(side));
        let mm = sample.add(step_sample::MILLI);
        let rad = sample.add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");
        let [a, b] = sizes.map(|size| {
            let measure = sample.add(format!(
                "PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE({size}),{rad})"
            ));
            sample.add(format!(
                "(CONVERSION_BASED_UNIT('DEGREE',{measure})NAMED_UNIT(*)PLANE_ANGLE_UNIT())"
            ))
        });
        let context = sample.add(format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT(({mm},{a},{b}))\
             REPRESENTATION_CONTEXT('',''))"
        ));
        sample.part("Cone", &[cone], context);
        let model = sample.read();
        let solid = model.bodies[0].solid().unwrap();
        let mut faces = (0..solid.face_count()).map(FaceNumber::new);
        let angle = faces.find_map(|f| match solid.surface(f)? {
            Surface::Cone { degrees, .. } => Some(degrees),
            _ => None,
        });
        assert!((angle.unwrap() - 45.0).abs() < 1e-9);
    }
}

#[test]
fn adjacent_agreement_cannot_hide_conflicting_extremes() {
    let lengths = "#40=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.000000007),#1);
#41=(CONVERSION_BASED_UNIT('MIDDLE',#40)LENGTH_UNIT()NAMED_UNIT(#10));
#42=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.000000014),#1);
#43=(CONVERSION_BASED_UNIT('HIGH',#42)LENGTH_UNIT()NAMED_UNIT(#10));
#44=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.000000003),#1);
#45=(CONVERSION_BASED_UNIT('LOW',#44)LENGTH_UNIT()NAMED_UNIT(#10));";
    assert_eq!(ball("#1,#41", lengths).unwrap().unit, Some(1.0));
    assert_eq!(ball("#41,#43", lengths).unwrap().unit, Some(1.000000007));
    for units in ["#1,#45,#41", "#41,#1,#45", "#45,#41,#1"] {
        assert_eq!(ball(units, lengths).unwrap().unit, Some(1.0));
    }
    for units in [
        "#1,#41,#43",
        "#1,#43,#41",
        "#41,#1,#43",
        "#41,#43,#1",
        "#43,#1,#41",
        "#43,#41,#1",
    ] {
        assert_eq!(ball(units, lengths).unwrap_err().kind, BadUnit, "{units}");
    }
}

#[test]
fn rounding_cannot_hide_an_out_of_range_scale() {
    let lengths = "#40=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(999999999.),#1);
#41=(CONVERSION_BASED_UNIT('INSIDE',#40)LENGTH_UNIT()NAMED_UNIT(#10));
#42=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(1000000000.),#1);
#43=(CONVERSION_BASED_UNIT('LIMIT',#42)LENGTH_UNIT()NAMED_UNIT(#10));";
    for units in ["#41,#43", "#43,#41"] {
        assert_eq!(ball(units, lengths).unwrap_err().kind, BadUnit);
    }
}

#[test]
fn a_missing_length_is_a_fault_on_the_body() {
    let model = ball("#3,#6", "").unwrap();
    let body = &model.bodies[0];
    assert_eq!(body.unit, None);
    assert!(matches!(&body.shape, Err(StepFault::Damaged(e)) if e.kind == BadUnit));
}

#[test]
fn an_assembly_can_place_a_centimeter_part_in_millimeters() {
    let assembly = "#31=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#3))
     REPRESENTATION_CONTEXT('',''));
#32=CARTESIAN_POINT('',(12.,0.,0.));
#33=AXIS2_PLACEMENT_3D('',#32,$,$);
#34=SHAPE_REPRESENTATION('',(#33),#31);
#35=ITEM_DEFINED_TRANSFORMATION('','',#21,#33);
#36=(REPRESENTATION_RELATIONSHIP('','',#30,#34)
     REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#35)SHAPE_REPRESENTATION_RELATIONSHIP());";
    let model = ball("#2,#4", assembly).unwrap();
    let body = &model.bodies[0];
    assert_eq!(body.unit, Some(10.0));
    assert_eq!(body.copies[0].place.point(ORIGIN).x, 12.0);
}
