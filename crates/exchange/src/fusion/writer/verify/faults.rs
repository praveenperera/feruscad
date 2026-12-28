//! Corrupt only the record links. Sizes, equations and the saved solid stay intact

use super::super::{
    build::states,
    formula::{Formula, Kind},
    recipe::{Along, Curve, From, Part, Recipe, Rule, Sketch},
    structure::{bytes::Reader, item, package::Package, segment::Segment},
    write::encode,
};
use eyre::{OptionExt, Result};
use feruscad_kernel::Tolerance;

fn plate() -> Result<(Recipe, Segment)> {
    let mut recipe = Recipe::default();
    let mut size = |name, mm| recipe.add_size(name, Formula::amount(mm, Kind::Length)?);
    let width = size("width", 60.)?;
    let tall = size("tall", 60.)?;
    let height = size("thickness", 10.)?;
    let radius = size("fillet", 3.)?;
    let diameter = size("diameter", 10.)?;
    let deep = size("depth", 4.)?;
    let bore_x = size("bore_x", 30.)?;
    let bore_y = size("bore_y", 24.)?;
    let cut_x = size("cut_x", 12.)?;
    let cut_y = size("cut_y", 18.)?;
    let cut_r = size("cut_radius", 2.)?;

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
    let body = recipe.extrude(base, height)?;
    let positioned = |x, y, dx, dy| {
        let mut sketch = Sketch::default();
        let p = sketch.point(x, y);
        sketch.rules([
            Rule::Distance(Part::Origin, Part::Point(p), Along::X, dx),
            Rule::Distance(Part::Origin, Part::Point(p), Along::Y, dy),
        ]);
        (sketch, p)
    };
    let (bore, center) = positioned(30., 24., bore_x, bore_y);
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
    recipe.pocket(body, cut, From::Top, deep)?;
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
