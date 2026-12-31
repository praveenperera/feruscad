//! Lengths and plane angles in a STEP representation context

use feruscad_files::{ImportError, ImportErrorKind::BadUnit, StepFault, StepModel, read_step};
use feruscad_kernel::{ORIGIN, Tolerance};

/// A ball of radius one. The assembly, if present, places representation #30.
fn ball(units: &str, assembly: &str) -> Result<StepModel, ImportError> {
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
{assembly}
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
