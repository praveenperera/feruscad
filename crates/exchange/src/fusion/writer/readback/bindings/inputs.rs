//! Follow what a step picks: the region or point of a sketch, the plane of that sketch and the body
//! that it changes

use super::super::super::structure::design::{Sketch as Drawn, drawn_sketch, grouped_body_in};
use super::super::super::structure::tables::{Identities, Table};
use super::super::super::structure::{bytes::Reader, item, segment::Record};
use super::super::super::tolerance::{CM, SPECK_CM};
use super::super::super::write::{TIP, curve_numbers, point_tag};
use super::super::super::{
    build::pocket_loop,
    recipe::{BodyId, PointId, SizeId, SketchId},
};
use super::{Scope, at, link};
use eyre::{OptionExt, Result, ensure};

/// The place of a plain hole in the values of its scope
const HOLE_FORM: usize = 91;

/// The input of a carrier or a start, by the names and the track that stand for it
struct Place<'a> {
    name: &'a Record,
    track: &'a Record,
}

fn zeros(reader: &mut Reader<'_>, count: usize) -> Result<()> {
    let unused = reader.take(count)?;
    ensure!(
        unused.iter().all(|&byte| byte == 0),
        "a feature states something that this check does not know"
    );
    Ok(())
}

fn floats<const N: usize>(reader: &mut Reader<'_>) -> Result<[f64; N]> {
    let mut all = [0.0; N];
    for value in &mut all {
        *value = reader.f64()?;
    }
    Ok(all)
}

fn is_near<const N: usize>(found: [f64; N], wanted: [f64; N]) -> bool {
    let mut both = found.iter().zip(&wanted);
    both.all(|(a, b)| (a - b).abs() < SPECK_CM)
}

impl<'a> Scope<'a> {
    pub(super) fn drawn(&self, sketch: SketchId) -> Result<Drawn> {
        let scope = self.items.sketches.get(&sketch);
        let scope = scope.ok_or_eyre("a step uses a sketch that is not there yet")?;
        drawn_sketch(self.segment, self.segment.get(*scope)?)
    }

    /// The group of the one body that a step changes or goes through
    pub(super) fn body(&self, reader: &mut Reader<'_>, body: BodyId) -> Result<u64> {
        self.body_in(reader, body, &Table::of(self.segment)?.1)
    }

    pub(super) fn body_in(
        &self,
        reader: &mut Reader<'_>,
        body: BodyId,
        identities: &Identities,
    ) -> Result<u64> {
        ensure!(reader.u32()? == 1, "a step changes one body");
        let group = link(reader)?;
        let made_by = self.items.makers.get(&body).copied();
        ensure!(
            Some(grouped_body_in(self.segment, group, identities)?) == made_by,
            "a step changes another body"
        );
        Ok(group)
    }

    /// The loop of a sketch whose region a step uses, and the body that it changes
    pub(super) fn region(
        &self,
        reader: &mut Reader<'_>,
        sketch: SketchId,
        body: BodyId,
    ) -> Result<()> {
        ensure!(reader.u32()? == 1, "a step uses one region");
        let group = self.record(link(reader)?, item::GROUP.guid())?;
        zeros(reader, 12)?;
        self.body(reader, body)?;

        ensure!(
            Reader::at(&group.body, 10).u32()? == 1,
            "a step uses one region"
        );
        let region = self.record(at(group, 14)?, item::REGION.guid())?;
        let drawn = self.drawn(sketch)?;
        let mut values = Reader::at(&region.body, 10);
        let curves = self.record(link(&mut values)?, item::CURVES.guid())?;
        values.take(4)?;
        values.utf16()?;
        ensure!(
            values.utf16()? == drawn.container().to_string(),
            "the region belongs to another sketch"
        );
        let mut values = Reader::at(&curves.body, 10);
        ensure!(
            link(&mut values)? == region.id && [values.u32()?, values.u32()?] == [1, 1],
            "the curves belong to another region"
        );
        let around = (0..values.count(40)?).map(|_| {
            values.take(4)?;
            let id = values.u64()?;
            values.take(28)?;
            Ok(id)
        });
        let around = around.collect::<Result<Vec<_>>>()?;
        let wanted = pocket_loop(self.recipe.sketch_of(sketch))?;
        let wanted = curve_numbers(self.recipe, sketch, &drawn, &wanted)?;
        ensure!(
            around == wanted,
            "the region has the curves {around:?} and not {wanted:?}"
        );
        Ok(())
    }

    fn place(&self, id: u64, name: &str, track: &str) -> Result<Place<'a>> {
        let place = self.record(id, item::PLACE.guid())?;
        let mut values = Reader::at(&place.body, 10);
        let name = self.record(link(&mut values)?, name)?;
        ensure!(values.u32()? == 1, "an input has another form");
        values.utf16()?;
        values.utf16()?;
        ensure!(
            [values.u32()?, values.u32()?, values.u32()?] == [2, 0, 1],
            "an input has another form"
        );
        let track = self.record(link(&mut values)?, track)?;
        Ok(Place { name, track })
    }

    /// Whether a record names a point of a sketch
    fn check_point_name(&self, name: &Record, wanted: [u64; 2]) -> Result<()> {
        let mut values = Reader::at(&name.body, 10);
        ensure!(
            [values.u64()?, values.u64()?] == wanted,
            "the hole stays on another point"
        );
        Ok(())
    }

    /// A plain hole through everything, up from a point of a sketch on the ground
    pub(super) fn hole(
        &self,
        sketch: SketchId,
        center: PointId,
        diameter: SizeId,
        body: BodyId,
    ) -> Result<()> {
        let drawn = self.drawn(sketch)?;
        let tag = point_tag(self.recipe, sketch, &drawn, center)?;
        let named = [drawn.container(), tag];
        let [x, y] = self
            .recipe
            .sketch_of(sketch)
            .place(center)
            .map(|mm| mm / CM);

        let mut values = Reader::at(&self.feature.body, HOLE_FORM);
        ensure!(
            values.u32()? == 0
                && values.take(4)? == [1, 1, 1, 0]
                && values.u32()? == 1
                && values.take(16)? == [0; 16]
                && values.u32()? == 0,
            "the hole is not a plain one through everything"
        );
        ensure!(
            values.u8()? == 1 && values.u32()? == 0,
            "the hole does not follow the normal of its sketch"
        );
        ensure!(values.u32()? == 1, "a hole has one point");
        let held = self.record(link(&mut values)?, item::POINTER.guid())?;
        let held = self.record(at(held, 14)?, item::SKETCH_POINT.guid())?;
        self.check_point_name(held, named)?;
        let identities: Identities = Table::of(self.segment)?.1;
        ensure!(
            identities.scope(values.u64()?) == Some(self.feature.id),
            "the hole has the number of another feature"
        );
        zeros(&mut values, 4)?;
        ensure!(values.u32()? == 1, "a hole has one point");
        self.hole_point(link(&mut values)?, [x, y, 0.0], named)?;
        self.hole_carrier(link(&mut values)?, drawn.container())?;
        zeros(&mut values, 1)?;
        self.driver(link(&mut values)?, "HoleDiameter", diameter)?;
        let settings = self.record(link(&mut values)?, item::SETTINGS.guid())?;
        ensure!(
            at(settings, 10)? == self.feature.id,
            "the settings belong to another feature"
        );
        zeros(&mut values, 6)?;
        let tip = self.parameter(link(&mut values)?, "TipAngle")?;
        ensure!(
            tip.unit == "deg"
                && tip.equation == format!("{TIP} deg")
                && (tip.value.to_degrees() - TIP).abs() < super::super::SPECK,
            "the hole has a tip of {}",
            tip.equation
        );
        self.body(&mut values, body)?;
        zeros(&mut values, 20)?;
        self.body(&mut values, body)?;
        Ok(())
    }

    fn hole_point(&self, id: u64, wanted: [f64; 3], named: [u64; 2]) -> Result<()> {
        let point = self.record(id, item::HOLE_POINT.guid())?;
        let mut values = Reader::at(&point.body, 10 + 4 + 17);
        let place = floats(&mut values)?;
        ensure!(
            is_near(place, wanted),
            "the hole is at {place:?} and not at {wanted:?}"
        );
        values.take(4 + 3 * 8 + 4)?;
        let input = self.place(
            link(&mut values)?,
            item::SKETCH_POINT.guid(),
            item::POINT_TRACK.guid(),
        )?;
        self.check_point_name(input.name, named)?;
        let mut values = Reader::at(&input.track.body, 10);
        let place = floats(&mut values)?;
        ensure!(
            is_near(place, wanted),
            "the point of the hole was at {place:?} and not at {wanted:?}"
        );
        zeros(&mut values, 1)?;
        let matrix: [f64; 16] = floats(&mut values)?;
        let still = std::array::from_fn(|place| if place % 5 == 0 { 1.0 } else { 0.0 });
        ensure!(
            matrix == still,
            "the point of the hole is not on the ground"
        );
        let pointer = self.record(link(&mut values)?, item::POINTER.guid())?;
        let name = self.record(at(pointer, 10)?, item::SKETCH_POINT.guid())?;
        self.check_point_name(name, named)
    }

    fn hole_carrier(&self, id: u64, container: u64) -> Result<()> {
        const PLANE: u32 = 13;
        let carrier = self.record(id, item::HOLE_CARRIER.guid())?;
        let mut values = Reader::at(&carrier.body, 10);
        ensure!(values.u32()? == 8, "a carrier has another form");
        ensure!(
            floats(&mut values)? == [0., 0., 0., 0., 0., 1.],
            "the hole does not go straight up from the ground"
        );
        zeros(&mut values, 16)?;
        ensure!(
            values.u32()? == PLANE,
            "the hole does not follow the plane of a sketch"
        );
        values.take(1 + 3 * 8 + 4)?;
        let input = self.place(
            link(&mut values)?,
            item::WHOLE.guid(),
            item::PLANE_TRACK.guid(),
        )?;
        ensure!(
            Reader::at(&input.name.body, 10).u64()? == container,
            "the hole follows the plane of another sketch"
        );
        let mut values = Reader::at(&input.track.body, 10);
        zeros(&mut values, 1)?;
        ensure!(
            floats(&mut values)? == [0., 0., 0., 1., 0., 0., 0., 1., 0.],
            "the plane of the hole is not the ground"
        );
        Ok(())
    }
}
