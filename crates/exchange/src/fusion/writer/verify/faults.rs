//! Corrupt only the dimension bindings. Sizes, equations and the saved solid stay intact

use super::super::{
    build::states,
    formula::{Formula, Kind, Sign},
    readback,
    recipe::{Along, Curve, Part, Recipe, Rule, Sketch},
    structure::{bytes::Reader, item, package::Package, segment::Segment},
    write::encode,
};
use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::Codec;
use cadmpeg_ir::design::{
    dimension::Dimension, feature::FeatureOperation, ops::swept::ExtrudeDirection,
};
use eyre::{OptionExt, Result};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::Tolerance;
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
    let options = super::fusion::archive::options();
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
    let options = super::fusion::archive::options();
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

/// What differs between two designs whose sizes and solids are all the same
#[derive(Clone, Copy, PartialEq)]
enum Choice {
    /// The hole stands on the first sketch, and the pocket uses the first ring
    First,
    /// The hole stands on the other sketch, which has a point at the same place
    OtherBore,
    /// The pocket uses the other sketch, which has a circle at the same place
    OtherRing,
    /// The hole and the pocket change the other of two equal bodies
    OtherBody,
}

/// A plate with a hole and a pocket. A second plate and a second sketch of each kind are the same as
/// the first ones, but have sizes of their own
fn doubled(choice: Choice) -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let mut bodies = Vec::new();
    for name in ["left", "right"] {
        let mut size = |what: &str, mm| {
            let size = Formula::amount(mm, Kind::Length)?;
            recipe.add_size(&format!("{name}_{what}"), size)
        };
        let (wide, high) = (size("wide", 40.)?, size("high", 6.)?);
        let mut base = Sketch::default();
        let ends = [[0., 0.], [40., 0.], [40., 40.], [0., 40.]].map(|[x, y]| base.point(x, y));
        let [a, b, _, d] = ends;
        let [ab, bc, cd, da] = base.polygon(ends);
        base.rules([
            Rule::Coincident(Part::Origin, Part::Point(a)),
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
            Rule::Distance(Part::Point(a), Part::Point(b), Along::Shortest, wide),
            Rule::Distance(Part::Point(a), Part::Point(d), Along::Shortest, wide),
        ]);
        let base = recipe.sketch(base)?;
        bodies.push(recipe.extrude(base, None, high)?);
    }
    let (mut bores, mut rings) = (Vec::new(), Vec::new());
    for name in ["first", "other"] {
        let mut size = |what: &str, mm| {
            let size = Formula::amount(mm, Kind::Length)?;
            recipe.add_size(&format!("{name}_{what}"), size)
        };
        let sizes = [
            ("bore_x", 10.),
            ("bore_y", 12.),
            ("ring_x", 25.),
            ("ring_y", 28.),
        ];
        let sizes: Vec<_> = sizes
            .into_iter()
            .map(|(what, mm)| size(what, mm))
            .collect::<Result<_>>()?;
        let radius = size("ring_r", 5.)?;
        let mut placed = |at: [f64; 2], [x, y]: [usize; 2], is_ring: bool| {
            let mut sketch = Sketch::default();
            let p = sketch.point(at[0], at[1]);
            sketch.rules([
                Rule::Distance(Part::Origin, Part::Point(p), Along::X, sizes[x]),
                Rule::Distance(Part::Origin, Part::Point(p), Along::Y, sizes[y]),
            ]);
            if is_ring {
                let ring = sketch.curve(Curve::Circle {
                    center: p,
                    radius: recipe.length(radius)?,
                });
                sketch.rules([Rule::Radius(ring, radius)]);
            }
            Ok::<_, eyre::Report>((recipe.sketch(sketch)?, p))
        };
        bores.push(placed([10., 12.], [0, 1], false)?);
        rings.push(placed([25., 28.], [2, 3], true)?.0);
    }
    let diameter = recipe.add_size("diameter", Formula::amount(4., Kind::Length)?)?;
    let depth = recipe.add_size("depth", Formula::amount(6., Kind::Length)?)?;
    let body = bodies[usize::from(choice == Choice::OtherBody)];
    let (bore, center) = bores[usize::from(choice == Choice::OtherBore)];
    recipe.hole(body, bore, center, diameter)?;
    let ring = rings[usize::from(choice == Choice::OtherRing)];
    recipe.pocket(body, ring, None, depth, None)?;
    Ok(recipe)
}

/// Writes one choice, and reads it as another one: by the records alone, and by the decoder alone
fn read_as(written: Choice, wanted: Choice) -> Result<[Result<()>; 2]> {
    let own = doubled(written)?;
    let file = encode(&own, &states(&own, Tolerance::STANDARD)?)?;
    let options = super::fusion::archive::options();
    let read = F3dCodec.decode(&mut Cursor::new(&file.bytes), &options)?;
    let package = Package::read(&file.bytes)?;
    let (_, segment) = Segment::of(&package, "Design")?;
    let wanted = doubled(wanted)?;
    super::sizes(&wanted, &segment)?;
    let targets = super::timeline(&own, &segment)?;
    Ok([
        super::timeline(&wanted, &segment).map(drop),
        readback::features(&wanted, read.ir(), targets),
    ])
}

#[test]
fn a_hole_and_a_pocket_use_their_own_equal_inputs() -> Result<()> {
    for (choice, records, decoded) in [
        (
            Choice::OtherBore,
            "wrong point of a hole",
            "decoded position of a hole changed",
        ),
        (
            Choice::OtherRing,
            "a profile lies in another sketch",
            "decoded profile changed",
        ),
        (
            Choice::OtherBody,
            "the item changes another body",
            "decoded target of a hole changed",
        ),
    ] {
        for (written, wanted) in [(choice, Choice::First), (Choice::First, choice)] {
            for (found, message) in read_as(written, wanted)?
                .into_iter()
                .zip([records, decoded])
            {
                let error = format!("{:#}", found.unwrap_err());
                assert!(error.contains(message), "{error}");
            }
        }
        for found in read_as(choice, choice)? {
            found?;
        }
    }
    Ok(())
}

/// The record that a hole names at some place, as it is found by a reader of its parts
fn hole_of(segment: &Segment) -> Result<item::HoleParts> {
    item::hole_parts(segment.only(item::HOLE.guid())?)
}

fn set_place(segment: &mut Segment, id: u64, at: usize) -> Result<()> {
    segment.get_mut(id)?.body[at..at + 8].copy_from_slice(&2.5_f64.to_le_bytes());
    Ok(())
}

#[test]
fn a_hole_cannot_state_another_place() -> Result<()> {
    let (recipe, segment) = plate()?;
    let hole = hole_of(&segment)?;
    let track = segment.only(item::POINT_TRACK.guid())?.id;
    for (record, at) in [(hole.point, 31), (hole.point, 39), (track, 10), (track, 18)] {
        let mut segment = segment.clone();
        set_place(&mut segment, record, at)?;
        rejected(&recipe, &segment, "wrong place of a hole");
    }
    Ok(())
}

#[test]
fn a_hole_cannot_name_another_point() -> Result<()> {
    let (recipe, segment) = plate()?;
    let names = segment.all_of(item::SKETCH_POINT.guid());
    let names: Vec<_> = names.into_iter().map(|record| record.id).collect();
    // one for what holds it, one for what was picked, and one for where that was
    assert_eq!(names.len(), 3);
    for name in names {
        for at in [10, 18] {
            let mut segment = segment.clone();
            segment.get_mut(name)?.body[at] ^= 1;
            rejected(&recipe, &segment, "wrong point of a hole");
        }
    }
    Ok(())
}

#[test]
fn a_hole_cannot_follow_the_plane_of_another_sketch() -> Result<()> {
    let (recipe, segment) = plate()?;
    // the plane of the sketch of the pocket, which is at the same place
    let other = segment.all_of(super::SKETCH)[2];
    let other = super::super::structure::design::sketch(&segment, other)?.container;
    let carrier = hole_of(&segment)?.carrier;
    let next = |id, at| -> Result<u64> {
        let named = Reader::at(&segment.get(id)?.body, at).reference()?;
        named.ok_or_eyre("it names nothing")
    };
    let whole = next(next(carrier, item::CARRIER_INPUT)?, 10)?;
    let mut moved = segment.clone();
    moved.get_mut(whole)?.body[10..18].copy_from_slice(&other.to_le_bytes());
    rejected(&recipe, &moved, "wrong carrier of a hole");

    let mut down = segment.clone();
    let along = &mut down.get_mut(carrier)?.body[54..62];
    assert_eq!(*along, 1_f64.to_le_bytes());
    along.copy_from_slice(&(-1_f64).to_le_bytes());
    rejected(&recipe, &down, "wrong direction of a hole");
    Ok(())
}

#[test]
fn a_hole_cannot_have_another_tip_or_extent() -> Result<()> {
    let (recipe, segment) = plate()?;
    let hole = hole_of(&segment)?;
    let mut swapped = segment.clone();
    let scope = swapped.only(item::HOLE.guid())?.id;
    redirect(&mut swapped, scope, 182, 210)?;
    rejected(&recipe, &swapped, "expected TipAngle, got HoleDiameter");

    let scope = segment.get(scope)?;
    let link = |at| Reader::at(&scope.body, at).reference();
    assert_eq!(
        [link(182)?, link(210)?],
        [Some(hole.diameter), Some(hole.tip)]
    );
    // the first of the switches says that it has no thread
    let at = 9 + 1 + 4 + 4 + 39 + 4 + 23 + 8 + 4;
    let mut tapped = segment.clone();
    tapped.get_mut(scope.id)?.body[at] = 0;
    rejected(&recipe, &tapped, "is no plain hole up through everything");
    Ok(())
}

#[test]
fn a_pocket_cannot_use_another_loop() -> Result<()> {
    let (recipe, segment) = plate()?;
    let curves = segment.all_of(item::CURVES.guid());
    let own = curves.iter().max_by_key(|own| own.id);
    let own = own.ok_or_eyre("no loop")?;
    let (own, end) = (own.id, own.paired.ok_or_eyre("no second header")?);
    for (at, message) in [
        // the number of a curve, and the word that says that the region has no holes
        (10 + 11 + 4 + 4 + 4 + 4, "a profile has another loop"),
        (10 + 11 + 4, "says no curves around region"),
        (end - 5, "holes or another end"),
    ] {
        let mut segment = segment.clone();
        segment.get_mut(own)?.body[at] ^= 2;
        rejected(&recipe, &segment, message);
    }
    Ok(())
}
