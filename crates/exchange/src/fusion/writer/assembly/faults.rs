//! Changes one record of a good archive at a time, which the check has to notice

use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::{
    CardinalAxis, FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Parameters,
    ParametricModel, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule,
    PlannedSketch, PlannedTransform, StepOrigin,
};
use feruscad_kernel::{trig, v2, v3};

use super::super::joint::{Along, Frame};
use super::super::structure::assembly::layout::{Design, New, Value, set};
use super::super::structure::assembly::records::{FRAME, JOINT_ORIGIN, SIDE};
use super::super::structure::assembly::stored::{JOINT, Stored, timeline_record};
use super::super::structure::bytes::Writer;
use super::super::structure::names;
use super::super::structure::package::Package;
use super::super::structure::parameter::{self, Parameter};
use super::super::structure::segment::Segment;
use super::super::structure::tables::{Table, Timeline};
use super::{FusionAssembly, write_fusion_assembly};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

/// A disc on the ground and another one that floats above it
fn discs() -> Result<FusionAssembly> {
    stacked(vec![up()])
}

/// The same discs, but the upper one leans around x of the design
fn leaning_discs() -> Result<FusionAssembly> {
    let lean = PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosX,
        angle: Formula::of(&key("lean")),
    };
    stacked(vec![lean, up()])
}

fn up() -> PlannedTransform {
    PlannedTransform::Translate([Formula::mm(0.0), Formula::mm(0.0), Formula::of(&key("gap"))])
}

fn disc(name: &str, height: f64, place: Option<PlannedTransform>) -> Result<PlannedPart> {
    disc_on(name, Formula::mm(height), place, PlannedPlane::xy())
}

fn disc_on(
    name: &str,
    height: Formula,
    place: Option<PlannedTransform>,
    on: PlannedPlane,
) -> Result<PlannedPart> {
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(0.0, 0.0),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: Formula::mm(0.0),
            y: Formula::mm(0.0),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: Formula::of(&key("wide")) / 2.0,
        },
        vec![],
    );
    let first = FirstFeature {
        name: key("disc"),
        work: FirstWork::Pad {
            on,
            sketch: sketch?,
            height,
            origin: StepOrigin::Authored,
        },
    };
    let mut own = PlannedPart::single(key(name), first, vec![]);
    own.place = place;
    Ok(own)
}

fn stacked(motions: Vec<PlannedTransform>) -> Result<FusionAssembly> {
    let sizes = vec![
        (key("wide"), Formula::mm(30.0)),
        (key("gap"), Formula::mm(17.0)),
        (key("lean"), Formula::degrees(20.0)),
    ];
    let own = ModelParts {
        parameters: Parameters::new(sizes)?,
        parts: vec![
            disc("low", 4.0, None)?,
            disc("high", 6.0, Some(PlannedTransform::Compose(motions)))?,
        ],
        ..Default::default()
    };
    let model = ParametricModel::new(key("discs"), own)?;
    Ok(write_fusion_assembly(
        &model.rebuild()?,
        HistoryMode::Strict,
    )?)
}

/// Says why the check refuses the archive after a change of its design
fn refusal(of: &FusionAssembly, change: impl FnOnce(&mut Segment) -> Result<()>) -> Result<String> {
    let mut package = Package::read(&of.export.bytes)?;
    let (path, mut design) = Segment::of(&package, "Design")?;
    change(&mut design)?;
    design.put(&mut package, &path)?;
    let refused = of.check(&package.write()?);
    let error = refused.err().ok_or_eyre("the damaged archive passes")?;
    Ok(error.to_string())
}

fn assert_noticed(
    of: &FusionAssembly,
    why: &str,
    change: impl FnOnce(&mut Segment) -> Result<()>,
) -> Result<()> {
    let found = refusal(of, change)?;
    ensure!(found.contains(why), "{found} and not {why}");
    Ok(())
}

/// Puts another number over the last one of its kind in a record
fn swap(design: &mut Segment, id: u64, old: f64, new: f64) -> Result<()> {
    let body = &mut design.get_mut(id)?.body;
    let mut places = body.windows(8).enumerate().rev();
    let at = places.find(|(_, own)| *own == old.to_le_bytes());
    let at = at.ok_or_eyre("the record has no such number")?.0;
    body[at..at + 8].copy_from_slice(&new.to_le_bytes());
    Ok(())
}

/// The record of the size with an equation that belongs to a step or to nothing
fn size(design: &Segment, is_owned: bool, equation: &str) -> Result<(u64, Parameter)> {
    let mut all = parameter::all(design)?.into_iter();
    let found = all.find(|(_, own)| own.owner.is_some() == is_owned && own.equation == equation);
    found.ok_or_eyre("no such size")
}

#[test]
fn a_finished_assembly_cannot_have_a_word_that_fusion_reads_as_a_unit() -> Result<()> {
    let of = discs()?;
    let changed = |design: &mut Segment, change: fn(&mut Parameter)| -> Result<()> {
        let (id, mut own) = size(design, false, "17 mm")?;
        change(&mut own);
        design.get_mut(id)?.body = own.encode()?;
        names::fill(design)?;
        Ok(())
    };
    assert_noticed(&of, "Fusion takes min for a unit", |design| {
        changed(design, |own| own.equation = "17 mm * min(1; 2)".into())
    })?;
    assert_noticed(&of, "meaning of its own for the name foot", |design| {
        changed(design, |own| own.name = "foot".into())
    })
}

#[test]
fn a_shared_disc_keeps_its_radius_equation() -> Result<()> {
    let raised = |name, place| {
        let on = PlannedPlane::xy_offset(Formula::of(&key("wide")) / 10.0);
        disc_on(
            name,
            Formula::of(&key("gauge")).positive_length(),
            place,
            on,
        )
    };
    let parts = ModelParts {
        parameters: Parameters::new(vec![
            (key("wide"), Formula::mm(30.0)),
            (key("low_disc_radius"), Formula::mm(30.0)),
            (key("gauge"), Formula::mm(4.0)),
            (key("spare"), Formula::mm(4.0)),
            (key("gap"), Formula::mm(17.0)),
        ])?,
        parts: vec![raised("low", None)?, raised("high", Some(up()))?],
        ..Default::default()
    };
    let model = ParametricModel::new(key("pair"), parts)?;
    let of = write_fusion_assembly(&model.rebuild()?, HistoryMode::Strict)?;
    of.check(&of.export.bytes)?;
    let [disc] = of.components.as_slice() else {
        eyre::bail!("the discs do not share a component");
    };
    let recipe = disc.recipe.as_ref().ok_or_eyre("no disc recipe")?;
    let radius = recipe.find("disc_radius").ok_or_eyre("no radius")?;
    assert_eq!(recipe.equation(radius), "wide / 2");
    let name = disc.name_of(recipe.named(radius).name());
    assert_eq!(name, "low_disc_radius_2");

    for equation in ["15 mm", "low_disc_radius / 2"] {
        let why = format!("{name} is computed as {equation} instead of wide / 2");
        assert_noticed(&of, &why, |design| {
            let (id, mut own) = size(design, true, "wide / 2")?;
            assert_eq!(own.name, name);
            own.equation = equation.into();
            design.get_mut(id)?.body = own.encode()?;

            let stored = Stored::read(design)?;
            let sizes = super::Sizes::read(&stored.sizes, &Default::default())?;
            sizes.check(&stored.sizes)?;
            disc.check_sizes(recipe, &sizes)
        })?;
    }

    let package = Package::read(&of.export.bytes)?;
    let design = Segment::of(&package, "Design")?.1;
    let records = Design::of(&design)?;
    let (alias, local) = with_role(&design, "AlongDistance")?;
    let owner = local.owner.ok_or_eyre("no height owner")?;
    assert_eq!(records.read(owner)?.link("size")?, alias);
    assert_eq!(local.equation, "gauge");
    assert_ne!(local.name, "gauge");

    let (offset, start) = with_role(&design, "ProfileOffset")?;
    let extrusion = records.only("cut")?;
    let from = start.owner.ok_or_eyre("no offset owner")?;
    assert!(records.read(extrusion)?.names().any(|id| id == from));
    assert_eq!(records.read(from)?.link("size")?, offset);
    assert_eq!(start.equation, "wide / 10");
    assert_noticed(
        &of,
        &format!("record {extrusion} uses different dimensions"),
        |design| {
            let step = Design::of(design)?.read(extrusion)?;
            let link = step
                .found()
                .iter()
                .find(|field| matches!(field.value, Value::Reference(Some(id)) if id == from))
                .ok_or_eyre("no link to the offset owner")?;
            let mut replacement = Writer::default();
            replacement.reference(owner);
            let (body, paired) = step.changed(vec![(link.at.clone(), replacement.0)])?;
            let record = design.get_mut(extrusion)?;
            record.body = body;
            record.paired = paired;
            Ok(())
        },
    )?;

    for (id, size, equation) in [
        (alias, &local, "4 mm"),
        (alias, &local, "spare"),
        (offset, &start, "3 mm"),
    ] {
        let why = format!(
            "{} is computed as {equation} instead of {}",
            size.name, size.equation
        );
        assert_noticed(&of, &why, |design| {
            let mut changed = size.clone();
            changed.equation = equation.into();
            design.get_mut(id)?.body = changed.encode()?;

            let stored = Stored::read(design)?;
            let sizes = super::Sizes::read(&stored.sizes, &Default::default())?;
            sizes.check(&stored.sizes)?;
            disc.check_sizes(recipe, &sizes)?;
            sizes.check_component(disc, recipe)
        })?;
    }
    assert_noticed(
        &of,
        &format!("owner {owner} no longer uses {}", local.name),
        |design| set(design, owner, &[("size", New::Reference(Some(offset)))]),
    )?;
    assert_noticed(
        &of,
        &format!("{} has a different dimension binding", local.name),
        |design| {
            let mut detached = local.clone();
            detached.owner = None;
            design.get_mut(alias)?.body = detached.encode()?;
            Ok(())
        },
    )?;

    for (wide, wanted) in [(30.0, 15.0), (38.0, 19.0)] {
        let pair = of.edited("wide", wide)?;
        assert_eq!(pair.len(), 2);
        for own in pair {
            let points = own.solid.points().iter();
            let bottom = points.clone().map(|p| p.z).fold(f64::INFINITY, f64::min);
            let lift = if own.name == key("low") { 0.0 } else { 17.0 };
            ensure!(
                (bottom - lift - wide / 10.0).abs() < 1e-9,
                "{} starts at {bottom}",
                own.name
            );
            let radius = points.map(|p| v2(p.x, p.y).len()).fold(0.0, f64::max);
            ensure!(
                (radius - wanted).abs() < 1e-9,
                "{} has radius {radius}",
                own.name
            );
        }
    }
    Ok(())
}

/// The raw reader can describe six sizes, but replay requires a recomputable frame.
#[test]
fn extra_alignment_sizes_are_refused_on_readback() -> Result<()> {
    use super::super::structure::assembly::records::read_joint;

    let of = discs()?;
    let package = Package::read(&of.export.bytes)?;
    let mut design = Segment::of(&package, "Design")?.1;
    let id = design.all_of(JOINT)[0].id;
    let record = design.get_mut(id)?;
    let mut body = record.body.clone();
    let sizes = read_joint(&body)?.sizes;
    // Replace the two null references after the angle with two size references.
    let mut old = Writer::default();
    old.reference(sizes.angle).null().null();
    let mut new = Writer::default();
    let [x, y, _] = sizes.shift;
    new.reference(sizes.angle).reference(x).reference(y);
    let mut windows = body.windows(old.0.len());
    let at = windows.position(|bytes| bytes == old.0.as_slice());
    let at = at.ok_or_eyre("no joint angle")?;
    body.splice(at..at + old.0.len(), new.0);
    assert_eq!(read_joint(&body)?.sizes.tilts, Some([x, y]));
    record.replace(body)?;
    let why = Stored::read(&design).unwrap_err();
    ensure!(why.to_string().contains("alignAngleX"), "{why}");
    Ok(())
}

#[test]
fn each_fault_is_noticed() -> Result<()> {
    let of = discs()?;
    let high = of.occurrences[1].record;
    ensure!(
        refusal(&of, |_| Ok(())).is_err(),
        "an untouched archive fails"
    );

    assert_noticed(&of, "elsewhere after its last step", |design| {
        swap(design, high, 1.7, 1.9)
    })?;
    let low = of.occurrences[0].record;
    assert_noticed(&of, "low is not on the ground", |design| {
        // the flag stands after the reference of the component and its two numbers
        let flag = &mut design.get_mut(low)?.body[8 + 5 + 11 + 9];
        ensure!(*flag == 1, "the lower disc is not on the ground");
        *flag = 0;
        Ok(())
    })?;
    assert_noticed(
        &of,
        "a joint has a frame elsewhere than its side",
        |design| {
            let joint = design.all_of(JOINT).first().ok_or_eyre("no joint")?.id;
            let body = &design.get(joint)?.body;
            // the flag after the reference of a side says that its frame is the origin
            let at = 22 + 11 + 6;
            ensure!(body[at] == 1, "the frame of the disc is not its origin");
            let frame = [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0_f64],
            ];
            let frame = frame.into_iter().flatten().flat_map(f64::to_le_bytes);
            let mut body = body.clone();
            body.splice(at..=at, std::iter::once(0).chain(frame));
            design.get_mut(joint)?.replace(body)
        },
    )?;

    assert_noticed(&of, "its equation 17 mm gives", |design| {
        let (id, _) = size(design, false, "17 mm")?;
        swap(design, id, 1.7, 1.9)
    })?;
    assert_noticed(&of, "gap is computed as", |design| {
        let (id, mut own) = size(design, false, "17 mm")?;
        own.equation = "34 mm / 2".into();
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(&of, "high is held at", |design| {
        let (id, mut own) = size(design, true, "gap")?;
        own.equation = "17 mm".into();
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(&of, "the sizes have the families", |design| {
        let (id, mut own) = size(design, true, "gap")?;
        own.family += 1;
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(&of, "2 records of kind sketches-root", |design| {
        let records = Design::of(design)?;
        let own = design.get(records.only("sketches-root")?)?;
        let (kind, body) = (design.type_of(own).clone(), own.body.clone());
        let other = design.reserve();
        design.add(other, &kind, body, None)
    })?;
    assert_noticed(&of, "the design lists the sketches", |design| {
        let own = Design::of(design)?.only("sketches-root")?;
        set(design, own, &[("list", New::List(&[]))])
    })?;
    assert_noticed(&of, "the timeline is", |design| {
        let id = timeline_record(design)?;
        let mut steps = Timeline::read(design.get(id)?)?;
        steps.items().reverse();
        design.get_mut(id)?.body = steps.encode()?;
        Ok(())
    })?;
    Ok(())
}

/// Fusion computes the frame of a side from its sizes and the axes that it names, so each of them
/// counts and not only the place that the file repeats
#[test]
fn each_fault_of_a_frame_is_noticed() -> Result<()> {
    let of = leaning_discs()?;
    ensure!(
        refusal(&of, |_| Ok(())).is_err(),
        "an untouched archive fails"
    );

    for (role, equation, value) in [("OffsetY", "1 mm", 0.1), ("AngleZ", "90 deg", 1.5)] {
        assert_noticed(&of, "gives", |design| {
            let (id, mut own) = with_role(design, role)?;
            own.equation = equation.into();
            own.value = value * 2.0;
            design.get_mut(id)?.body = own.encode()?;
            Ok(())
        })?;
    }
    assert_noticed(&of, "high is held", |design| {
        let (id, mut own) = with_role(design, "OffsetY")?;
        own.equation = "1 mm".into();
        own.value = 0.1;
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(&of, "and not OffsetX", |design| {
        let (id, mut own) = with_role(design, "OffsetX")?;
        own.role = "OffsetY".into();
        design.get_mut(id)?.body = own.encode()?;
        Ok(())
    })?;
    assert_noticed(
        &of,
        "a side lists other records than its frame uses",
        |design| {
            let (id, inputs) = frame_with_axes(design)?;
            // z and x follow the point, each as a reference of 11 bytes
            let body = &mut design.get_mut(id)?.body;
            body[inputs + 11..inputs + 33].rotate_left(11);
            Ok(())
        },
    )?;
    assert_noticed(&of, "high is held", |design| {
        let (id, _) = frame_with_axes(design)?;
        let flag = &mut design.get_mut(id)?.body[44 + 1 + 11 + 7];
        ensure!(*flag == 0, "the frame is turned over");
        *flag = 1;
        Ok(())
    })?;
    assert_noticed(&of, "a component shows a frame elsewhere", |design| {
        let shown = design.all_of(JOINT_ORIGIN).first().map(|own| own.id);
        let body = &mut design.get_mut(shown.ok_or_eyre("no frame is shown")?)?.body;
        // the end of the first row of its place, which follows its identity
        let at = 9 + 1 + 4 + (4 + 13) + (4 + 23) + 8 + 1 + 1 + 3 * 8;
        ensure!(body[at..at + 8] == 0.0_f64.to_le_bytes());
        body[at..at + 8].copy_from_slice(&0.1_f64.to_le_bytes());
        Ok(())
    })?;
    assert_noticed(&of, "do not come right before it", |design| {
        let id = timeline_record(design)?;
        let mut steps = Timeline::read(design.get(id)?)?;
        let last = steps.items().len();
        steps.items()[last - 3..].rotate_right(1);
        design.get_mut(id)?.body = steps.encode()?;
        Ok(())
    })?;
    Ok(())
}

/// The first frame that comes from a point and two axes, and where its inputs start
fn frame_with_axes(design: &Segment) -> Result<(u64, usize)> {
    let inputs = |body: &[u8]| {
        body.windows(4 + 3 * 11).position(|own| {
            own.starts_with(&3_u32.to_le_bytes())
                && own[4..].iter().step_by(11).all(|flag| *flag == 1)
        })
    };
    let frames = design.all_of(FRAME).into_iter();
    let mut found = frames.filter_map(|own| Some((own.id, inputs(&own.body)? + 4)));
    found.next().ok_or_eyre("no frame has axes")
}

/// The first size of a frame that is for something
fn with_role(design: &Segment, role: &str) -> Result<(u64, Parameter)> {
    let mut all = parameter::all(design)?.into_iter();
    let found = all.find(|(_, own)| own.role == role);
    found.ok_or_eyre("no such size")
}

/// Fusion 2707.1.38 logs an alert at each save of a design that has one of them per component
#[test]
fn a_design_has_one_root_of_sketches_and_a_step_for_each_frame() -> Result<()> {
    for (of, frames) in [(discs()?, 0), (leaning_discs()?, 2)] {
        let package = Package::read(&of.export.bytes)?;
        let design = Segment::of(&package, "Design")?.1;
        let records = Design::of(&design)?;
        let root = records.only("sketches-root")?;
        let sketches = records.read(root)?.links("list")?;
        // both components have a sketch, and the design has none
        ensure!(sketches.len() == 2, "{sketches:?}");
        for own in sketches {
            ensure!(records.name(own)? == "sketch-container");
        }

        let steps = Stored::read(&design)?.steps;
        let mut timeline = Timeline::read(design.get(timeline_record(&design)?)?)?;
        ensure!(timeline.items().len() == steps.len() + frames);
        ensure!(design.all_of(JOINT_ORIGIN).len() == frames);
        ensure!(design.all_of(SIDE).len() == 2);
    }
    Ok(())
}

/// A frame of the leaning disc names the axis that it turns around, and its joint the sizes
#[test]
fn a_leaning_part_turns_around_the_axis_of_its_frames() -> Result<()> {
    let of = leaning_discs()?;
    let package = Package::read(&of.export.bytes)?;
    let stored = Stored::read(&Segment::of(&package, "Design")?.1)?;
    let joint = stored.occurrences[&of.occurrences[1].record].joint.as_ref();
    let joint = &joint.ok_or_eyre("the disc has no joint")?.joint;
    for frame in &joint.frames {
        let Frame::Origin(own) = frame else {
            eyre::bail!("a frame names no axis");
        };
        ensure!(own.up == Along::X && !own.is_flipped, "{own:?}");
    }
    let equation = |name: &str| {
        let own = stored.sizes.iter().find(|own| own.name == name);
        own.map(|own| own.equation.clone())
    };
    ensure!(equation(&joint.angle).as_deref() == Some("lean"));
    let shift = joint.shift.each_ref().map(|own| equation(own));
    let shift = shift.each_ref().map(|own| own.as_deref());
    ensure!(
        shift == [Some("0 mm"), Some("gap"), Some("0 mm")],
        "{shift:?}"
    );

    for lean in [20.0, -75.0, 160.0] {
        let found = of.edited("lean", lean)?;
        let [x, _, up, at] = found[1].place.map().columns();
        let (sin, cos) = (trig::sin(lean.to_radians()), trig::cos(lean.to_radians()));
        let off = [
            x - v3(1.0, 0.0, 0.0),
            up - v3(0.0, -sin, cos),
            at - v3(0.0, 0.0, 17.0),
        ];
        ensure!(off.iter().all(|own| own.len() < 1e-9), "{off:?} for {lean}");
    }
    Ok(())
}

/// Read the four joint sizes and each origin's inputs independently of the
/// occurrence and relation poses. A cached pose alone survived open in Fusion.
#[test]
fn joint_inputs_account_for_every_turn_and_offset() -> Result<()> {
    use std::io::Cursor;

    use cadmpeg_codec_f3d::F3dCodec;
    use cadmpeg_ir::Codec;
    use cadmpeg_ir::design::feature::FeatureOperation;
    use cadmpeg_ir::design::parameter::ParameterValue;

    use super::super::structure::assembly::records::{self, side};
    use super::super::structure::item;

    let turn = |axis, angle| PlannedTransform::RotateAxis { axis, angle };
    let lean = |axis| turn(axis, Formula::of(&key("lean")));
    let over = turn(CardinalAxis::PosX, Formula::degrees(180.0));
    for (motions, axes, angle, gap_axis) in [
        (
            vec![lean(CardinalAxis::PosX), up()],
            Some([1, 2]),
            "0 deg",
            1,
        ),
        (
            vec![lean(CardinalAxis::PosY), up()],
            Some([2, 1]),
            "-90 deg",
            0,
        ),
        (vec![over, lean(CardinalAxis::PosZ), up()], None, "0 deg", 2),
    ] {
        let of = stacked(motions)?;
        let package = Package::read(&of.export.bytes)?;
        let design = Segment::of(&package, "Design")?.1;
        let stored = Stored::read(&design)?;
        let decoded = F3dCodec.decode(
            &mut Cursor::new(&of.export.bytes),
            &crate::fusion::archive::own_options(),
        )?;
        let ir = &decoded.ir().design;
        let joints = ir
            .features
            .iter()
            .filter(|own| matches!(own.definition.operation, FeatureOperation::Joint(_)));
        assert_eq!(joints.count(), 1);
        assert_eq!(ir.parameters.len(), stored.sizes.len());
        for size in &stored.sizes {
            let own = ir.parameters.iter().find(|own| {
                own.name
                    .as_ref()
                    .is_some_and(|name| name.as_str() == size.name)
            });
            let Some(ParameterValue::Number(value)) = own.and_then(|own| own.value.as_ref()) else {
                eyre::bail!("no decoded value for {}", size.name);
            };
            let expected = if size.unit == "mm" {
                10.0 * size.value
            } else {
                size.value
            };
            ensure!(
                (value.get() - expected).abs() < 1e-9,
                "{}: {value:?} vs {expected}",
                size.name
            );
            ensure!(!matches!(size.role.as_str(), "alignAngleX" | "alignAngleY"));
        }

        let check = |owner, role: &str, equation: &str| -> Result<()> {
            let size = stored
                .sizes
                .iter()
                .find(|own| own.owner == Some(owner))
                .ok_or_eyre("missing size")?;
            assert_eq!(
                (size.role.as_str(), size.equation.as_str()),
                (role, equation)
            );
            Ok(())
        };
        let step = records::read_joint(&design.all_of(JOINT)[0].body)?;
        let relation = records::motion::read(records::RELATION, &design.get(step.relation)?.body)?;
        assert_eq!(relation.freedom, super::super::joint::Freedom::Rigid);
        assert_eq!(relation.numbers[1], None);
        assert_eq!(relation.occurrences, [of.occurrences[1].record]);
        assert_eq!(step.sizes.tilts, None);
        check(step.sizes.angle, "alignAngle", "lean")?;
        for (i, role) in ["alignOffsetX", "alignOffsetY", "alignOffsetZ"]
            .into_iter()
            .enumerate()
        {
            check(
                step.sizes.shift[i],
                role,
                if i == gap_axis { "gap" } else { "0 mm" },
            )?;
        }
        for (index, scope) in step.sides.into_iter().enumerate() {
            let origin = side::read_side(&design.get(scope)?.body)?;
            let frame = side::read_frame(&design.get(origin.frame)?.body)?;
            let point = item::read_point(&design.get(frame.inputs[0])?.body)?;
            assert_eq!(point.geometry, [0.; 3]);
            assert_eq!(frame.is_flipped, axes.is_none() && index == 0);
            let mut found = Vec::new();
            for id in &frame.inputs[1..] {
                let axis = item::read_axis_direction(&design.get(*id)?.body)?;
                let datum = item::read_place(&design, axis.input.place)?;
                assert_eq!(
                    axis.input.geometry,
                    side::read_axis(&design.get(datum)?.body)?
                );
                found.push(axis.axis);
            }
            assert_eq!(found, axes.as_slice().as_flattened());
            if axes.is_none() && index == 1 {
                assert!(frame.sizes.is_empty());
                continue;
            }
            assert_eq!(frame.sizes.len(), 4);
            for (i, role) in ["OffsetX", "OffsetY", "OffsetZ"].into_iter().enumerate() {
                check(frame.sizes[i], role, "0 mm")?;
            }
            check(frame.sizes[3], "AngleZ", angle)?;
        }
    }
    Ok(())
}

/// Without a free tag above those of the bodies, Fusion opens a component without its body
#[test]
fn a_taken_body_tag_is_noticed_in_any_component() -> Result<()> {
    let of = discs()?;
    let package = Package::read(&of.export.bytes)?;
    let paths = package.find("Breps.BlobParts", ".smbh");
    ensure!(paths.len() == 2, "{paths:?}");
    for path in paths {
        let mut bytes = package.get(path)?.to_vec();
        let mark = b"history_stream";
        let at = bytes.windows(mark.len()).position(|own| own == mark);
        // three whole numbers of nine bytes and the kind of the fourth one stand before its value
        let at = at.ok_or_eyre("no history")? + mark.len() + 3 * 9 + 1;
        bytes[at..at + 8].copy_from_slice(&0_i64.to_le_bytes());
        let mut damaged = package.clone();
        damaged.set(path, bytes)?;
        let refused = of.check(&damaged.write()?).err();
        let refused = refused
            .ok_or_eyre("the damaged archive passes")?
            .to_string();
        ensure!(
            refused.contains("gives 0 as the next free one"),
            "{refused}"
        );
    }
    Ok(())
}

#[test]
fn a_place_is_computed_from_its_joint() -> Result<()> {
    let of = discs()?;
    let package = Package::read(&of.export.bytes)?;
    let stored = Stored::read(&Segment::of(&package, "Design")?.1)?;
    let joints: Vec<_> = stored
        .occurrences
        .values()
        .map(|own| own.joint.is_some())
        .collect();
    ensure!(joints == [false, true], "{joints:?}");
    for gap in [17.0, 3.0, -8.0] {
        let found = of.edited("gap", gap)?;
        let [_, _, _, at] = found[1].place.map().columns();
        ensure!((at.z - gap).abs() < 1e-9, "{at:?} for {gap}");
    }
    Ok(())
}

fn moved_discs() -> Result<FusionAssembly> {
    moved_stack(&[4., 6.], Formula::of(&key("gap")))
}

fn moved_stack(heights: &[f64], spacing: Formula) -> Result<FusionAssembly> {
    let disc = |name: &str, height, place| {
        disc_on(
            name,
            Formula::mm(height),
            place,
            PlannedPlane::canonical(feruscad_kernel::PlaneName::Yz),
        )
    };
    let parts = ModelParts {
        parameters: Parameters::new(vec![
            (key("wide"), Formula::mm(30.)),
            (key("gap"), Formula::mm(50.)),
        ])?,
        parts: heights
            .iter()
            .enumerate()
            .map(|(i, &h)| {
                let z = spacing.clone() * f64::from(u32::try_from(i)?);
                let place = PlannedTransform::Translate([Formula::mm(0.), Formula::mm(0.), z]);
                disc(&format!("disc_{i}"), h, (i != 0).then_some(place))
            })
            .collect::<Result<_>>()?,
        ..Default::default()
    };
    let model = ParametricModel::new(key("pair"), parts)?;
    let of = write_fusion_assembly(&model.rebuild()?, HistoryMode::Strict)?;
    of.check(&of.export.bytes)?;
    Ok(of)
}

#[test]
fn the_joined_decoder_checks_selections_and_move_states() -> Result<()> {
    use super::super::readback::joined_moves;
    use cadmpeg_ir::{
        Codec,
        design::{
            evaluation::StateBase,
            feature::FeatureOperation,
            refs::{Evaluated, Member, Position},
        },
    };
    let of = moved_discs()?;
    let bytes = &of.export.bytes;
    let moves = super::check::records(&of, &Package::read(bytes)?)?;
    let read = cadmpeg_codec_f3d::F3dCodec.decode(
        &mut std::io::Cursor::new(bytes),
        &crate::fusion::archive::own_options(),
    )?;
    let mut ir = read.into_parts().0;
    joined_moves(&ir, &moves)?;
    let mut wrong = ir.clone();
    let mut motions = wrong.design.features.iter_mut().filter_map(|feature| {
        match &mut feature.definition.operation {
            FeatureOperation::TransformBodies(motion) => Some((feature.id.clone(), motion)),
            _ => None,
        }
    });
    let (a, first) = motions.next().ok_or_eyre("missing first Move")?;
    let (b, other) = motions.next().ok_or_eyre("missing other Move")?;
    first.bodies.picks = other.bodies.picks.clone();
    let why = joined_moves(&wrong, &moves).unwrap_err();
    assert_eq!(why.to_string(), "decoded Move body reference changed");
    let after = [a, b].map(|id| Evaluated::State(Position::After(Member::Feature(id))));
    let states = &mut ir.design.evaluations;
    let index = states
        .iter()
        .position(|e| after.contains(&e.of))
        .ok_or_eyre("missing Move state")?;
    let removed = states.remove(index);
    let base = StateBase::Evaluation(removed.id);
    let prior = states
        .iter_mut()
        .filter_map(|state| state.content.as_mut())
        .find(|content| content.base == base)
        .ok_or_eyre("missing predecessor of Move state")?;
    prior.base = removed
        .content
        .ok_or_eyre("missing Move state content")?
        .base;
    let why = joined_moves(&ir, &moves).unwrap_err();
    assert_eq!(why.to_string(), "missing state after an intermediate Move");
    Ok(())
}

#[test]
fn a_component_move_cannot_borrow_an_equal_transform() -> Result<()> {
    let of = moved_discs()?;
    assert_noticed(&of, "Move browser node", |design| {
        let records = Design::of(design)?;
        let bodies = records.all_named("body")?;
        let [left, right] = bodies.as_slice() else {
            eyre::bail!("expected two body inputs")
        };
        let own = records.read(*left)?.links("nodes")?;
        let other = records.read(*right)?.links("nodes")?;
        assert_ne!(own, other);
        set(design, *left, &[("nodes", New::List(&other))])
    })?;
    assert_noticed(&of, "wrong motion", |design| {
        let records = Design::of(design)?;
        let id = records.all_named("move")?[0];
        let transform = records.read(id)?.link("transform")?;
        let x = 37 + 3 * 8;
        design.get_mut(transform)?.body[x..x + 8].copy_from_slice(&2.5_f64.to_le_bytes());
        Ok(())
    })?;
    assert_noticed(&of, "the transform belongs to another Move", |design| {
        let records = Design::of(design)?;
        let moves = records.all_named("move")?;
        let [left, right] = moves.as_slice() else {
            eyre::bail!("expected two Moves, got {moves:?}")
        };
        let a = records.read(*left)?.link("transform")?;
        let b = records.read(*right)?.link("transform")?;
        assert_ne!(a, b);
        assert_eq!(&design.get(a)?.body[37..165], &design.get(b)?.body[37..165]);
        set(design, *left, &[("transform", New::Reference(Some(b)))])
    })?;
    assert_noticed(&of, "the Move inputs disagree", |design| {
        let records = Design::of(design)?;
        let id = records.all_named("move")?[0];
        let group = records.read(id)?.links("groups")?[0];
        let other = records.all_named("move")?[1];
        set(design, group, &[("owner", New::Reference(Some(other)))])
    })
}

#[test]
fn moves_in_similar_components_keep_their_own_states() -> Result<()> {
    use super::super::structure::kernel::{Stream, Token, name, values};

    let of = moved_stack(&[4., 5., 6., 7., 8.], Formula::mm(50.))?;
    assert_eq!(of.components.len(), 5);
    let package = Package::read(&of.export.bytes)?;
    let moves = super::check::records(&of, &package)?;
    assert_eq!(moves.len(), 5);
    let mut states = std::collections::BTreeSet::new();
    for path in package.find("Breps.BlobParts", ".smbh") {
        let history = Stream::read(package.get(path)?)?;
        let deltas = history.entities.iter().filter(|e| name(e) == "delta_state");
        let before = states.len();
        for delta in deltas {
            let Token::Int(id) = values(delta)[0] else {
                panic!("missing state number")
            };
            assert!(states.insert(id), "duplicate history state {id}");
        }
        assert_eq!(states.len() - before, 3);
    }
    assert_eq!(states.len(), 15);
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        std::fs::write(
            std::path::PathBuf::from(dir).join("stack.f3d"),
            &of.export.bytes,
        )?;
    }
    Ok(())
}
