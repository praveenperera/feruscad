//! Corrupt feature inputs while keeping sizes, equations and saved solids intact

use super::super::{
    build::states,
    formula::{Formula, Kind, Sign},
    readback,
    recipe::{Along, Curve, Part, Recipe, Rule, Sketch},
    structure::{
        bytes::Reader,
        design::CONTAINER,
        item, names,
        package::Package,
        parameter::{self, Parameter},
        segment::Segment,
    },
    write::encode,
};
use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::design::{
    dimension::Dimension,
    evaluation::StateBase,
    feature::FeatureOperation,
    ops::body::{TransformBodies, TransformMode},
    ops::swept::ExtrudeDirection,
    refs::{Evaluated, Member, Position, RecordRef},
    selection::{Picks, RuleTerm, SelectionRule},
};
use cadmpeg_ir::ids::BodyId;
use cadmpeg_ir::{CadIr, Codec};
use eyre::{OptionExt, Result};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::{Affine, Placement, Tolerance, v3};
use std::io::Cursor;

#[derive(PartialEq)]
enum Drawing {
    Original,
    SwappedSides,
    SwappedAxes,
}

fn recipe(drawing: Drawing) -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let mut size = |name, mm| recipe.add_size(name, Formula::amount(mm, Kind::Length)?);
    let width = size("width", 60.)?;
    let tall = size("tall", 60.)?;
    let height = size("thickness", 10.)?;
    let radius = size("fillet", 3.)?;
    let diameter = size("diameter", 10.)?;
    let deep = size("depth", 4.)?;
    let bore_x = size("bore_x", 20.)?;
    let bore_y = size("bore_y", 20.)?;
    let cut_x = size("cut_x", 12.)?;
    let cut_y = size("cut_y", 18.)?;
    let cut_r = size("cut_radius", 2.)?;

    let mut base = Sketch::default();
    let [a, b, c, d] = [[0., 0.], [60., 0.], [60., 60.], [0., 60.]].map(|[x, y]| base.point(x, y));
    let [ab, bc, cd, da] = base.polygon([a, b, c, d]);
    let (wide, high) = if drawing == Drawing::SwappedSides {
        (d, b)
    } else {
        (b, d)
    };
    base.rules([
        Rule::Coincident(Part::Origin, Part::Point(a)),
        Rule::Horizontal(ab),
        Rule::Vertical(bc),
        Rule::Horizontal(cd),
        Rule::Vertical(da),
        Rule::Distance(Part::Point(a), Part::Point(wide), Along::Shortest, width),
        Rule::Distance(Part::Point(a), Part::Point(high), Along::Shortest, tall),
    ]);
    let base = recipe.sketch(base)?;
    let body = recipe.extrude(base, None, height)?;
    let positioned = |x, y, dx, dy| {
        let (horizontal, vertical) = if dx == bore_x && drawing == Drawing::SwappedAxes {
            (Along::Y, Along::X)
        } else {
            (Along::X, Along::Y)
        };
        let mut sketch = Sketch::default();
        let p = sketch.point(x, y);
        sketch.rules([
            Rule::Distance(Part::Origin, Part::Point(p), horizontal, dx),
            Rule::Distance(Part::Origin, Part::Point(p), vertical, dy),
        ]);
        (sketch, p)
    };
    let (bore, center) = positioned(20., 20., bore_x, bore_y);
    let bore = recipe.sketch(bore)?;
    let (mut cut, point) = positioned(12., 18., cut_x, cut_y);
    let arc = cut.curve(Curve::Circle {
        center: point,
        radius: recipe.length(cut_r)?,
    });
    cut.rules([Rule::Radius(arc, cut_r)]);
    let cut = recipe.sketch(cut)?;
    recipe.fillet(body, vec![c], radius)?;
    recipe.hole(body, bore, center, diameter)?;
    let floor = Formula::Size(height).both(Sign::Minus, Formula::Size(deep));
    let floor = recipe.stated(floor, Kind::Length)?;
    recipe.pocket(body, cut, Some(floor), deep, None)?;
    Ok(recipe)
}

fn plate() -> Result<(Recipe, Segment)> {
    let recipe = recipe(Drawing::Original)?;
    let shapes = states(&recipe, Tolerance::STANDARD)?;
    let written = encode(&recipe, &shapes)?;
    let package = Package::read(&written.bytes)?;
    let (_, segment) = Segment::of(&package, "Design")?;
    super::timeline(&recipe, &segment)?;
    Ok((recipe, segment))
}

fn redirect(segment: &mut Segment, id: u64, from: usize, to: usize) -> Result<()> {
    let record = segment.get_mut(id)?;
    let replacement = Reader::at(&record.body, from)
        .reference()?
        .ok_or_eyre("no replacement")?;
    record.body[to + 1..to + 9].copy_from_slice(&replacement.to_le_bytes());
    Ok(())
}

fn rejected(recipe: &Recipe, segment: &Segment, expected: &str) {
    super::sizes(recipe, segment).unwrap();
    let error = super::timeline(recipe, segment).unwrap_err();
    assert!(format!("{error:#}").contains(expected), "{error:#}");
}

/// Changes one size of a finished file, and says why the file is refused
fn refusal_after(change: impl FnOnce(&mut Parameter)) -> Result<String> {
    let recipe = recipe(Drawing::Original)?;
    let shapes = states(&recipe, Tolerance::STANDARD)?;
    let written = encode(&recipe, &shapes)?;
    let saved = shapes.states().last().ok_or_eyre("no state")?;
    super::archive(&written.bytes, saved, Some(&recipe))?;

    let mut package = Package::read(&written.bytes)?;
    let (path, mut segment) = Segment::of(&package, "Design")?;
    let mut all = parameter::all(&segment)?.into_iter();
    let found = all.find(|(_, own)| own.name == "thickness");
    let (id, mut size) = found.ok_or_eyre("no thickness")?;
    change(&mut size);
    segment.get_mut(id)?.body = size.encode()?;
    names::fill(&mut segment)?;
    segment.put(&mut package, &path)?;
    let refused = super::archive(&package.write()?, saved, Some(&recipe));
    Ok(format!("{:#}", refused.unwrap_err()))
}

#[test]
fn a_finished_file_cannot_have_a_word_that_fusion_reads_as_a_unit() -> Result<()> {
    let why = refusal_after(|own| own.equation = "10 mm * min(1; 2)".into())?;
    assert!(why.contains("Fusion takes min for a unit"), "{why}");
    let why = refusal_after(|own| own.name = "foot".into())?;
    assert!(
        why.contains("meaning of its own for the name foot"),
        "{why}"
    );
    Ok(())
}

#[test]
fn drill_tip_cannot_drive_the_diameter() -> Result<()> {
    let (recipe, mut segment) = plate()?;
    let hole = segment.only(item::HOLE.guid())?.id;
    redirect(&mut segment, hole, 210, 182)?;
    rejected(&recipe, &segment, "expected HoleDiameter, got TipAngle");
    Ok(())
}

#[test]
fn tangency_weight_cannot_drive_the_radius() -> Result<()> {
    let (recipe, mut segment) = plate()?;
    let set = segment.only(item::FILLET_SET.guid())?.id;
    redirect(&mut segment, set, 71, 52)?;
    rejected(&recipe, &segment, "expected Radius, got TangencyWeight");
    Ok(())
}

#[test]
fn blind_cut_cannot_swap_start_and_depth() -> Result<()> {
    let (recipe, mut segment) = plate()?;
    let cut = segment.all_of(item::CUT.guid())[1].id;
    let body = &mut segment.get_mut(cut)?.body;
    let (left, right) = body.split_at_mut(71);
    left[59..70].swap_with_slice(&mut right[..11]);
    rejected(
        &recipe,
        &segment,
        "expected ProfileOffset, got AlongDistance",
    );
    Ok(())
}

#[test]
fn equal_values_do_not_make_width_and_tall_interchangeable() -> Result<()> {
    let (recipe, mut segment) = plate()?;
    let sketch = segment.all_of(super::SKETCH)[0].id;
    let frame = segment.all_of("8C780195-72C0-4a56-A911-E43AB14357F2")[1].id;
    let owner = Reader::at(&segment.get(sketch)?.body, 15)
        .reference()?
        .unwrap();
    redirect(&mut segment, sketch, 15, 26)?;
    let frame = segment.get_mut(frame)?;
    let index = frame.paired.unwrap() - 38;
    frame.body[index + 1..index + 9].copy_from_slice(&owner.to_le_bytes());
    rejected(&recipe, &segment, "must use tall, got width");
    Ok(())
}

fn reject_wrong_measurement(fault: Drawing, name: &str) -> Result<()> {
    let expected = recipe(Drawing::Original)?;
    let shapes = states(&expected, Tolerance::STANDARD)?;
    let saved = |drawing| {
        let written = encode(&recipe(drawing)?, &shapes)?;
        super::archive(
            &written.bytes,
            shapes.states().last().unwrap(),
            Some(&expected),
        )
    };
    saved(Drawing::Original)?;
    let error = saved(fault).unwrap_err();
    assert!(
        format!("{error:#}").contains(&format!("wrong sketch members or direction for {name}")),
        "{error:#}"
    );
    Ok(())
}

#[test]
fn equal_sides_cannot_exchange_measured_points() -> Result<()> {
    reject_wrong_measurement(Drawing::SwappedSides, "width")
}

#[test]
fn equal_coordinates_cannot_exchange_measured_axes() -> Result<()> {
    reject_wrong_measurement(Drawing::SwappedAxes, "bore_x")
}

fn levelled(wrong: bool) -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let mut size = |name, mm| recipe.add_size(name, Formula::amount(mm, Kind::Length)?);
    let width = size("width", 60.)?;
    let tall = size("tall", 60.)?;
    let height = size("thickness", 10.)?;
    let diameter = size("diameter", 6.)?;
    let left_y = size("left_y", 20.)?;
    let right_y = size("right_y", 20.)?;
    let left_x = size("left_x", 15.)?;
    let right_x = size("right_x", 45.)?;
    let bore_x = size("bore_x", 30.)?;
    let mut base = Sketch::default();
    let [a, b, c, d] = [[0., 0.], [60., 0.], [60., 60.], [0., 60.]].map(|[x, y]| base.point(x, y));
    let [ab, bc, cd, da] = base.polygon([a, b, c, d]);
    base.rules([
        Rule::Coincident(Part::Origin, Part::Point(a)),
        Rule::Horizontal(ab),
        Rule::Vertical(bc),
        Rule::Horizontal(cd),
        Rule::Vertical(da),
        Rule::Distance(Part::Point(a), Part::Point(b), Along::Shortest, width),
        Rule::Distance(Part::Point(a), Part::Point(d), Along::Shortest, tall),
    ]);
    let base = recipe.sketch(base)?;
    let body = recipe.extrude(base, None, height)?;
    let mut s = Sketch::default();
    let (l, r, p) = (s.point(15., 20.), s.point(45., 20.), s.point(30., 20.));
    s.rules([
        Rule::Distance(Part::Origin, Part::Point(l), Along::X, left_x),
        Rule::Distance(Part::Origin, Part::Point(l), Along::Y, left_y),
        Rule::Distance(Part::Origin, Part::Point(r), Along::X, right_x),
        Rule::Distance(Part::Origin, Part::Point(r), Along::Y, right_y),
        Rule::Distance(Part::Origin, Part::Point(p), Along::X, bore_x),
        Rule::Level(Part::Point(if wrong { r } else { l }), Part::Point(p)),
    ]);
    let s = recipe.sketch(s)?;
    recipe.hole(body, s, p, diameter)?;
    Ok(recipe)
}

#[test]
fn equal_height_points_cannot_swap_level_constraint() -> Result<()> {
    let expected = levelled(false)?;
    let shapes = states(&expected, Tolerance::STANDARD)?;
    let good = encode(&expected, &shapes)?;
    super::archive(
        &good.bytes,
        shapes.states().last().unwrap(),
        Some(&expected),
    )?;
    let bad = encode(&levelled(true)?, &shapes)?;
    let error =
        super::archive(&bad.bytes, shapes.states().last().unwrap(), Some(&expected)).unwrap_err();
    assert!(
        format!("{error:#}").contains("wrong geometric sketch constraints"),
        "{error:#}"
    );
    Ok(())
}

/// A block and a bar that cross, of which one takes something away from the other
fn crossed(is_reversed: bool, op: Boolean) -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let mut size = |name, mm| recipe.add_size(name, Formula::amount(mm, Kind::Length)?);
    let long = size("long", 40.)?;
    let short = size("short", 16.)?;
    let height = size("height", 10.)?;
    let mut bodies = Vec::new();
    for [(wide, x), (deep, y)] in [[(long, 40.), (short, 16.)], [(short, 16.), (long, 40.)]] {
        let mut sketch = Sketch::default();
        let [a, b, c, d] = [[0., 0.], [x, 0.], [x, y], [0., y]].map(|[x, y]| sketch.point(x, y));
        let [ab, bc, cd, da] = sketch.polygon([a, b, c, d]);
        sketch.rules([
            Rule::Coincident(Part::Origin, Part::Point(a)),
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
            Rule::Distance(Part::Point(a), Part::Point(b), Along::Shortest, wide),
            Rule::Distance(Part::Point(a), Part::Point(d), Along::Shortest, deep),
        ]);
        let sketch = recipe.sketch(sketch)?;
        bodies.push(recipe.extrude(sketch, None, height)?);
    }
    if is_reversed {
        bodies.reverse();
    }
    recipe.combine(bodies[0], bodies[1], op)?;
    Ok(recipe)
}

#[test]
fn target_and_tool_cannot_exchange_their_roles() -> Result<()> {
    for op in [Boolean::Cut, Boolean::Join, Boolean::Common] {
        let expected = crossed(false, op)?;
        let read = |is_reversed| {
            let recipe = crossed(is_reversed, op)?;
            let shapes = states(&recipe, Tolerance::STANDARD)?;
            let left = recipe.bodies().find(|&body| !recipe.is_used_up(body));
            let left = left.ok_or_eyre("no body is left")?.index();
            let saved = &shapes.states().last().ok_or_eyre("no state")?[left..=left];
            let written = encode(&recipe, &shapes)?;
            super::archive(&written.bytes, saved, Some(&expected))
        };
        read(false)?;
        let error = format!("{:#}", read(true).unwrap_err());
        assert!(error.contains("wrong target of a combination"), "{error}");
    }
    Ok(())
}

#[test]
fn a_decoder_that_sees_the_roles_reversed_is_heard() -> Result<()> {
    let reversed = crossed(true, Boolean::Cut)?;
    let written = encode(&reversed, &states(&reversed, Tolerance::STANDARD)?)?;
    let options = super::fusion::archive::Limits::default().options();
    let read = F3dCodec.decode(&mut Cursor::new(&written.bytes), &options)?;
    let package = Package::read(&written.bytes)?;
    let (_, segment) = Segment::of(&package, "Design")?;
    let targets = super::timeline(&reversed, &segment)?;
    let features = |recipe| readback::features(recipe, read.ir(), targets.clone());
    features(&reversed)?;
    let error = features(&crossed(false, Boolean::Cut)?).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("decoded target of a combination changed"),
        "{error:#}"
    );
    Ok(())
}

#[test]
fn a_combination_cannot_name_its_groups_the_other_way() -> Result<()> {
    let recipe = crossed(false, Boolean::Cut)?;
    let shapes = states(&recipe, Tolerance::STANDARD)?;
    let written = encode(&recipe, &shapes)?;
    let package = Package::read(&written.bytes)?;
    let (_, mut segment) = Segment::of(&package, "Design")?;
    super::timeline(&recipe, &segment)?;
    let scope = segment.only(item::COMBINE.guid())?.id;
    let body = &mut segment.get_mut(scope)?.body;
    let [tool, target] = [47, 85];
    for (a, b) in (tool..tool + 11).zip(target..target + 11) {
        body.swap(a, b);
    }
    rejected(&recipe, &segment, "wrong target of a combination");
    Ok(())
}

#[test]
fn a_reversed_extrusion_is_refused() -> Result<()> {
    // the extrusion of the body and the cut
    for index in [0, 1] {
        for (at, byte, expected) in [
            (21, 2, "reversed or has another extent"),
            (25, 1, "reversed or has another extent"),
            (29, 1, "reversed or has another extent"),
            (58, 0xBF, "does not follow the normal"),
        ] {
            let (recipe, mut segment) = plate()?;
            let scope = segment.all_of(item::CUT.guid())[index].id;
            segment.get_mut(scope)?.body[at] = byte;
            rejected(&recipe, &segment, expected);
        }
    }
    Ok(())
}

#[test]
fn a_decoder_that_sees_a_reversed_extrusion_is_heard() -> Result<()> {
    let recipe = recipe(Drawing::Original)?;
    let written = encode(&recipe, &states(&recipe, Tolerance::STANDARD)?)?;
    let options = super::fusion::archive::Limits::default().options();
    let read = F3dCodec.decode(&mut Cursor::new(&written.bytes), &options)?;
    let package = Package::read(&written.bytes)?;
    let (_, segment) = Segment::of(&package, "Design")?;
    let targets = super::timeline(&recipe, &segment)?;
    readback::features(&recipe, read.ir(), targets.clone())?;
    let mut count = 0;
    for index in 0..read.ir().design.features.len() {
        let mut ir = read.ir().clone();
        let operation = &mut ir.design.features[index].definition.operation;
        let FeatureOperation::Extrude(extrude) = operation else {
            continue;
        };
        extrude.direction = Some(ExtrudeDirection::ProfileNormal {
            reversed: Some(Dimension::Literal(true)),
        });
        let error = readback::features(&recipe, &ir, targets.clone()).unwrap_err();
        assert!(
            error.to_string().contains("decoded operation changed"),
            "{error:#}"
        );
        count += 1;
    }
    assert_eq!(count, 2);
    Ok(())
}

/// The places in the scope of a hole that name its inputs
const HOLE_POINT: usize = 159;
const HOLE_CARRIER: usize = 170;
const HOLE_THROUGH: usize = 225;
const HOLE_BODY: usize = 260;

fn named(segment: &Segment, id: u64, at: usize) -> Result<u64> {
    let found = Reader::at(&segment.get(id)?.body, at).reference()?;
    found.ok_or_eyre("no reference")
}

fn overwrite(segment: &mut Segment, id: u64, at: usize, bytes: &[u8]) -> Result<()> {
    let end = at.checked_add(bytes.len()).ok_or_eyre("offset overflow")?;
    let body = &mut segment.get_mut(id)?.body;
    body.get_mut(at..end)
        .ok_or_eyre("field outside the record")?
        .copy_from_slice(bytes);
    Ok(())
}

/// The same motion on each of two bodies already changed by earlier steps.
fn moved() -> Result<(Recipe, Vec<u8>)> {
    let mut recipe = drilled()?;
    let by = Placement::new(Affine::turn_z(30.).then(Affine::shift(v3(12., -7., 3.))))?;
    let bodies: Vec<_> = recipe.bodies().collect();
    for body in bodies {
        recipe.motion(body, by)?;
    }
    let shapes = states(&recipe, Tolerance::STANDARD)?;
    let written = encode(&recipe, &shapes)?;
    let saved = shapes.states().last().ok_or_eyre("no state")?;
    super::archive(&written.bytes, saved, Some(&recipe))?;
    Ok((recipe, written.bytes))
}

#[test]
fn a_move_cannot_select_another_body_or_borrow_its_transform() -> Result<()> {
    const TRANSFORM: usize = 14;
    const COUNT: usize = TRANSFORM + 11;
    const GROUP: usize = COUNT + 4;

    let (recipe, bytes) = moved()?;
    let package = Package::read(&bytes)?;
    let (_, segment) = Segment::of(&package, "Design")?;
    let moves = segment.all_of(item::MOVE.guid());
    let [left, right] = moves.as_slice() else {
        eyre::bail!("expected two Moves");
    };
    for (own, other) in [(left.id, right.id), (right.id, left.id)] {
        let mut wrong = segment.clone();
        let group = named(&segment, other, GROUP)?;
        overwrite(&mut wrong, own, GROUP + 1, &group.to_le_bytes())?;
        super::dependencies(&recipe, &wrong)?;
        rejected(&recipe, &wrong, "a step changes another body");

        let mut wrong = segment.clone();
        let transform = named(&segment, other, TRANSFORM)?;
        overwrite(&mut wrong, own, TRANSFORM + 1, &transform.to_le_bytes())?;
        rejected(&recipe, &wrong, "the transform belongs to another Move");
    }
    let mut wrong = segment.clone();
    overwrite(&mut wrong, left.id, COUNT, &2u32.to_le_bytes())?;
    rejected(&recipe, &wrong, "a step changes one body");

    let mut wrong = segment.clone();
    overwrite(&mut wrong, left.id, 10, &1u32.to_le_bytes())?;
    rejected(&recipe, &wrong, "unexpected Move options");

    let group = named(&segment, left.id, GROUP)?;
    let mut wrong = segment.clone();
    overwrite(&mut wrong, group, 10, &2u32.to_le_bytes())?;
    rejected(&recipe, &wrong, "a Move needs one body in its group");

    let transform = named(&segment, left.id, TRANSFORM)?;
    let mut wrong = segment.clone();
    overwrite(&mut wrong, transform, 32, &0u32.to_le_bytes())?;
    rejected(&recipe, &wrong, "expected a free motion");

    let mut wrong = segment.clone();
    overwrite(&mut wrong, transform, 37 + 12 * 8, &1f64.to_le_bytes())?;
    rejected(&recipe, &wrong, "non-affine motion matrix");
    Ok(())
}

fn decoded_moves() -> Result<(Recipe, CadIr, super::Dimensions)> {
    let (recipe, bytes) = moved()?;
    let package = Package::read(&bytes)?;
    let (_, segment) = Segment::of(&package, "Design")?;
    let targets = super::timeline(&recipe, &segment)?;
    let options = super::fusion::archive::Limits::default().options();
    let read = F3dCodec.decode(&mut Cursor::new(&bytes), &options)?;
    readback::features(&recipe, read.ir(), targets.clone())?;
    Ok((recipe, read.into_parts().0, targets))
}

fn move_pair(ir: &mut CadIr) -> Result<(&mut TransformBodies, &mut TransformBodies)> {
    let features = ir.design.features.iter_mut();
    let mut moves = features.filter_map(|feature| match &mut feature.definition.operation {
        FeatureOperation::TransformBodies(motion) => Some(motion),
        _ => None,
    });
    let first = moves.next().ok_or_eyre("missing first Move")?;
    let second = moves.next().ok_or_eyre("missing second Move")?;
    Ok((first, second))
}

#[test]
fn a_decoded_move_cannot_select_another_body() -> Result<()> {
    let (recipe, mut ir, targets) = decoded_moves()?;
    let (first, second) = move_pair(&mut ir)?;
    first.bodies.picks = second.bodies.picks.clone();
    let error = readback::features(&recipe, &ir, targets).unwrap_err();
    assert!(
        error.to_string().contains("decoded body of a Move changed"),
        "{error:#}"
    );
    Ok(())
}

fn reject_move_operation(change: impl FnOnce(&mut TransformBodies)) -> Result<()> {
    let (recipe, mut ir, targets) = decoded_moves()?;
    let (first, _) = move_pair(&mut ir)?;
    change(first);
    let error = readback::features(&recipe, &ir, targets).unwrap_err();
    assert_eq!(error.to_string(), "decoded operation changed: Other");
    Ok(())
}

#[test]
fn a_decoded_move_cannot_be_a_copy() -> Result<()> {
    reject_move_operation(|motion| {
        motion.mode = Some(TransformMode::Copy {
            count: None,
            divisions: None,
        });
    })
}

#[test]
fn a_decoded_move_needs_an_explicit_mode() -> Result<()> {
    reject_move_operation(|motion| motion.mode = None)
}

#[test]
fn a_decoded_move_cannot_use_a_single_seed_rule() -> Result<()> {
    reject_move_operation(|motion| {
        let Picks::Named(members) = &motion.bodies.picks else {
            panic!("expected a named body");
        };
        motion.bodies.picks = Picks::Rule {
            terms: vec![RuleTerm {
                rule: SelectionRule::Explicit,
                seeds: members.clone(),
                propagation: None,
            }],
            excluded: Vec::new(),
            resolved: Some(members.clone()),
        };
    })
}

fn move_states(ir: &CadIr) -> Result<(usize, usize)> {
    let features = ir.design.features.iter();
    let after_moves: Vec<_> = features
        .filter_map(|feature| match &feature.definition.operation {
            FeatureOperation::TransformBodies(_) => Some(feature.id.clone()),
            _ => None,
        })
        .map(|id| Evaluated::State(Position::After(Member::Feature(id))))
        .collect();
    let evaluations = &ir.design.evaluations;
    let (after, state) = evaluations
        .iter()
        .enumerate()
        .find(|(_, own)| after_moves.contains(&own.of) && own.content.is_some())
        .ok_or_eyre("missing stored state after a Move")?;
    let base = StateBase::Evaluation(state.id.clone());
    let before = evaluations
        .iter()
        .position(|own| own.content.as_ref().is_some_and(|state| state.base == base))
        .ok_or_eyre("missing stored state before the Move")?;
    Ok((before, after))
}

#[test]
fn a_decoded_move_cannot_make_a_new_body() -> Result<()> {
    let (recipe, mut ir, targets) = decoded_moves()?;
    let (before, after) = move_states(&ir)?;
    let mut extra = ir.geometry.bodies[0].clone();
    let extra_id = BodyId::mint("test:geometry:body#copy")?;
    extra.id = extra_id.clone();
    let evaluations = &mut ir.design.evaluations;
    evaluations[after]
        .content
        .as_mut()
        .unwrap()
        .delta
        .records
        .bodies
        .push(extra);
    evaluations[before]
        .content
        .as_mut()
        .unwrap()
        .delta
        .removed
        .push(RecordRef::Body(extra_id.clone()));

    let limits = super::fusion::archive::own_options().policy.limits;
    let mut states = ir.state_bodies();
    assert!(states.at(after, &limits)?.contains(extra_id.as_str()));
    assert!(!states.at(before, &limits)?.contains(extra_id.as_str()));
    let error = readback::features(&recipe, &ir, targets).unwrap_err();
    assert_eq!(error.to_string(), "decoded Move made a new body");
    Ok(())
}

#[test]
fn an_intermediate_move_needs_a_stored_state() -> Result<()> {
    let (recipe, mut ir, targets) = decoded_moves()?;
    let (before, after) = move_states(&ir)?;
    let states = &mut ir.design.evaluations;
    let base = states[after].content.take().unwrap().base;
    states[before].content.as_mut().unwrap().base = base;
    states.remove(after);
    let error = readback::features(&recipe, &ir, targets).unwrap_err();
    assert_eq!(
        error.to_string(),
        "missing state after an intermediate Move"
    );
    Ok(())
}

#[test]
fn an_intermediate_move_cannot_drop_a_body() -> Result<()> {
    let (recipe, mut ir, targets) = decoded_moves()?;
    let (before, after) = move_states(&ir)?;
    let body = ir.geometry.bodies[0].clone();
    let missing = body.id.clone();
    let evaluations = &mut ir.design.evaluations;
    evaluations[after]
        .content
        .as_mut()
        .unwrap()
        .delta
        .removed
        .push(RecordRef::Body(missing.clone()));
    evaluations[before]
        .content
        .as_mut()
        .unwrap()
        .delta
        .records
        .bodies
        .push(body);

    let limits = super::fusion::archive::own_options().policy.limits;
    let mut states = ir.state_bodies();
    assert!(states.at(before, &limits)?.contains(missing.as_str()));
    assert!(!states.at(after, &limits)?.contains(missing.as_str()));
    assert!(ir.geometry.bodies.iter().any(|b| b.id == missing));
    let error = readback::features(&recipe, &ir, targets).unwrap_err();
    assert_eq!(error.to_string(), "decoded Move lost a body");
    Ok(())
}

#[test]
fn a_hole_cannot_move_away_from_its_point() -> Result<()> {
    let (recipe, segment) = plate()?;
    let hole = segment.only(item::HOLE.guid())?.id;
    let point = named(&segment, hole, HOLE_POINT)?;

    let mut moved = segment.clone();
    overwrite(&mut moved, point, 31, &2.5_f64.to_le_bytes())?;
    rejected(&recipe, &moved, "the hole is at [2.5, 2.0, 0.0]");

    let place = named(&segment, point, 31 + 24 + 4 + 24 + 4)?;
    let mut renamed = segment.clone();
    let name = named(&segment, place, 10)?;
    let tag = Reader::at(&segment.get(name)?.body, 18).u64()?;
    overwrite(&mut renamed, name, 18, &(tag + 1).to_le_bytes())?;
    rejected(&recipe, &renamed, "the hole stays on another point");
    Ok(())
}

#[test]
fn a_hole_cannot_follow_the_plane_of_another_sketch() -> Result<()> {
    let (recipe, mut segment) = plate()?;
    let hole = segment.only(item::HOLE.guid())?.id;
    let carrier = named(&segment, hole, HOLE_CARRIER)?;
    let place = named(&segment, carrier, 10 + 4 + 48 + 16 + 5 + 24 + 4)?;
    let name = named(&segment, place, 10)?;
    let own = Reader::at(&segment.get(name)?.body, 10).u64()?;
    let containers = segment.all_of(CONTAINER).into_iter();
    let other = containers.map(|record| record.id).find(|&id| id != own);
    let other = other.ok_or_eyre("only one sketch")?;
    overwrite(&mut segment, name, 10, &other.to_le_bytes())?;
    rejected(
        &recipe,
        &segment,
        "the hole follows the plane of another sketch",
    );
    Ok(())
}

#[test]
fn a_hole_cannot_turn_around_or_lose_its_tip() -> Result<()> {
    let (recipe, segment) = plate()?;
    let hole = segment.only(item::HOLE.guid())?.id;
    let mut turned = segment.clone();
    overwrite(&mut turned, hole, 123, &[0])?;
    rejected(&recipe, &turned, "does not follow the normal of its sketch");

    let mut blind = segment.clone();
    overwrite(&mut blind, hole, 96, &[0])?;
    rejected(&recipe, &blind, "not a plain one through everything");

    let mut blunt = segment.clone();
    redirect(&mut blunt, hole, 182, 210)?;
    rejected(&recipe, &blunt, "expected TipAngle, got HoleDiameter");
    Ok(())
}

/// Two blocks apart from each other, each with a hole
fn drilled() -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let mut size = |name, mm| recipe.add_size(name, Formula::amount(mm, Kind::Length)?);
    let [side, height, wide] = [size("side", 20.)?, size("height", 5.)?, size("wide", 4.)?];
    let gaps = [size("near", 10.)?, size("far", 50.)?];
    let mut bodies = Vec::new();
    for (name, x) in [("left", 10.0), ("right", 50.0)] {
        let mut sketch = Sketch::default();
        let low = x - 10.0;
        let corners = [[low, 0.], [low + 20., 0.], [low + 20., 20.], [low, 20.]];
        let [a, b, c, d] = corners.map(|[x, y]| sketch.point(x, y));
        let [ab, bc, cd, da] = sketch.polygon([a, b, c, d]);
        sketch.rules([
            Rule::Level(Part::Origin, Part::Point(a)),
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
            Rule::Distance(Part::Point(a), Part::Point(b), Along::Shortest, side),
            Rule::Distance(Part::Point(a), Part::Point(d), Along::Shortest, side),
        ]);
        let away = recipe.add_size(name, Formula::amount(low + 20., Kind::Length)?)?;
        sketch.rules([Rule::Distance(Part::Origin, Part::Point(b), Along::X, away)]);
        let sketch = recipe.sketch(sketch)?;
        bodies.push(recipe.extrude(sketch, None, height)?);
    }
    for (body, (x, gap)) in bodies.into_iter().zip([10., 50.].into_iter().zip(gaps)) {
        let mut sketch = Sketch::default();
        let center = sketch.point(x, 10.);
        let up = recipe.add_size(
            if x < 20. { "up_left" } else { "up_right" },
            Formula::amount(10., Kind::Length)?,
        )?;
        sketch.rules([
            Rule::Distance(Part::Origin, Part::Point(center), Along::X, gap),
            Rule::Distance(Part::Origin, Part::Point(center), Along::Y, up),
        ]);
        let sketch = recipe.sketch(sketch)?;
        recipe.hole(body, sketch, center, wide)?;
    }
    Ok(recipe)
}

#[test]
fn a_hole_cannot_go_through_another_body() -> Result<()> {
    let recipe = drilled()?;
    let written = encode(&recipe, &states(&recipe, Tolerance::STANDARD)?)?;
    let package = Package::read(&written.bytes)?;
    let (_, segment) = Segment::of(&package, "Design")?;
    super::timeline(&recipe, &segment)?;
    let holes = segment.all_of(item::HOLE.guid());
    let [left, right] = [holes[0].id, holes[1].id];
    for input in [HOLE_THROUGH, HOLE_BODY] {
        let mut other = segment.clone();
        let group = named(&segment, right, input)?;
        overwrite(&mut other, left, input + 1, &group.to_le_bytes())?;
        rejected(&recipe, &other, "a step changes another body");
    }
    Ok(())
}

#[test]
fn a_pocket_cannot_take_another_loop() -> Result<()> {
    let (recipe, segment) = plate()?;
    let cut = segment.all_of(item::CUT.guid())[1].id;
    let scope = segment.get(cut)?;
    let regions = segment.all_of(item::REGION.guid()).into_iter();
    let groups = segment.all_of(item::GROUP.guid()).into_iter();
    let group = groups
        .filter(|group| scope.names(group.id))
        .find_map(|group| {
            let mut regions = regions.clone();
            regions.find(|region| group.names(region.id))
        });
    let region = group.ok_or_eyre("the pocket has no region")?.id;
    let curves = named(&segment, region, 10)?;
    let id = 10 + 11 + 4 + 4 + 4 + 4;
    let own = Reader::at(&segment.get(curves)?.body, id).u64()?;
    let mut other = segment.clone();
    overwrite(&mut other, curves, id, &(own + 1).to_le_bytes())?;
    rejected(
        &recipe,
        &other,
        &format!("the region has the curves [{}] and not [{own}]", own + 1),
    );
    Ok(())
}
