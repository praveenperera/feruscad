//! Follow the links in the saved Design segment. A decoder may reconstruct a
//! feature from parameter roles even when the feature names the wrong owner

use super::super::{
    build::pocket_loop,
    formula::Kind,
    recipe::{BodyId, PointId, Recipe, Rule, SizeId, SketchId, Stated, Step},
    structure::{
        bytes::Reader,
        design::{self, CONTAINER, entry_body, grouped_body},
        item::{self, Draft, Kind as Form},
        measure::{CM, SPECK, is_same_place},
        parameter::Parameter,
        plane,
        segment::{Record, Segment},
    },
    write::{TIP, curves_in_file, joining, point_in_file, tip_in_file},
};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::{Placement, V3};
use std::collections::BTreeMap;

/// Each local parameter belongs to one dimension, even for a shared driving size
pub(crate) type Dimensions = BTreeMap<String, (SketchId, Rule)>;

/// The items of the file up to a step
#[derive(Debug, Default)]
pub(crate) struct Earlier {
    /// The one that made each body
    pub(crate) makers: BTreeMap<BodyId, u64>,
    /// The one of each sketch
    pub(crate) sketches: BTreeMap<SketchId, u64>,
}

fn link(reader: &mut Reader<'_>) -> Result<u64> {
    reader
        .reference()?
        .ok_or_eyre("missing dimension reference")
}

fn at(record: &Record, offset: usize) -> Result<u64> {
    link(&mut Reader::at(&record.body, offset))
}

fn is_at(r: &mut Reader<'_>, wanted: [f64; 3]) -> Result<()> {
    let found = [r.f64()?, r.f64()?, r.f64()?];
    ensure!(
        is_same_place(&found, &wanted),
        "wrong place of a hole: {found:?}"
    );
    Ok(())
}

struct Scope<'a> {
    recipe: &'a Recipe,
    segment: &'a Segment,
    feature: &'a Record,
    earlier: &'a Earlier,
}

impl<'a> Scope<'a> {
    fn record(&self, id: u64, guid: &str) -> Result<&'a Record> {
        let record = self.segment.get(id)?;
        ensure!(
            self.segment.type_of(record).guid.eq_ignore_ascii_case(guid),
            "unexpected type at dimension record {id}"
        );
        Ok(record)
    }

    // the owner stores its scope before the local index and cached value
    fn parameter(&self, owner: u64, role: &str) -> Result<Parameter> {
        let record = self.record(owner, item::OWNER.guid())?;
        ensure!(
            at(record, 13)? == self.feature.id,
            "dimension belongs to another feature"
        );
        let size = Parameter::read(self.segment, at(record, item::OWNED_SIZE)?)?;
        ensure!(
            size.owner == Some(owner),
            "parameter {} names another owner",
            size.name
        );
        ensure!(
            size.role.split('-').next() == Some(role),
            "expected {role}, got {}",
            size.role
        );
        Ok(size)
    }

    fn driver(&self, owner: u64, role: &str, wanted: SizeId) -> Result<String> {
        let found = self.parameter(owner, role)?;
        let size = self.recipe.named(wanted);
        let name = size.name();
        // a shared size gets a local model parameter whose sole expression is its name
        let alias = self.recipe.find(&found.name).is_none() && found.equation == name;
        ensure!(
            found.name == name || alias,
            "{role} must use {name}, got {} = {}",
            found.name,
            found.equation
        );
        let (unit, value) = (size.kind().unit(), size.kind().of_file(found.value));
        ensure!(
            found.unit == unit && (value - size.value()).abs() < SPECK,
            "wrong unit or value for {role} driven by {name}"
        );
        Ok(found.name)
    }

    /// Checks an amount that the step computes from sizes without a name of its own
    fn stated(&self, owner: u64, role: &str, wanted: &Stated, kind: Kind) -> Result<()> {
        let found = self.parameter(owner, role)?;
        let (unit, value) = (kind.unit(), kind.of_file(found.value));
        ensure!(
            found.equation == self.recipe.words(wanted.formula())
                && found.unit == unit
                && (value - wanted.value()).abs() < SPECK,
            "incorrect equation or value of {role}: {}",
            found.equation
        );
        Ok(())
    }

    /// The item that made a body
    fn maker(&self, body: BodyId) -> Result<u64> {
        let own = self.earlier.makers.get(&body).copied();
        own.ok_or_eyre("no step made a body")
    }

    /// A sketch as the file has it
    fn drawn(&self, sketch: SketchId) -> Result<design::Sketch> {
        let scope = self.earlier.sketches.get(&sketch);
        let scope = scope.ok_or_eyre("a step uses a sketch that comes later")?;
        design::sketch(self.segment, self.segment.get(*scope)?)
    }

    /// Checks a group with the body that a step changes
    fn changes(&self, group: u64, body: BodyId) -> Result<()> {
        ensure!(
            grouped_body(self.segment, group)? == self.maker(body)?,
            "the item changes another body"
        );
        Ok(())
    }

    /// Checks a record that has to say the same as one that the writer would put there
    fn says(&self, id: u64, kind: &Form, wanted: &Draft, what: &str) -> Result<()> {
        let own = self.record(id, kind.guid())?;
        ensure!(own.body.starts_with(&wanted.values.0), "wrong {what}");
        Ok(())
    }

    /// Checks a group with the region inside all loops of a sketch
    fn profile(&self, group: u64, sketch: SketchId) -> Result<()> {
        let group = self.record(group, item::GROUP.guid())?;
        let mut members = Reader::at(&group.body, 10);
        ensure!(members.count(11)? == 1, "a profile has several regions");
        let region = self.record(link(&mut members)?, item::REGION.guid())?;
        let around = self.record(at(region, 10)?, item::CURVES.guid())?;
        let mut found = item::curves_around(region, around)?;
        let drawn = self.drawn(sketch)?;
        let mut container = Reader::at(&region.body, 10 + 11 + 4);
        container.utf16()?;
        ensure!(
            container.utf16()? == drawn.container.to_string(),
            "a profile lies in another sketch"
        );
        let own = self.recipe.sketch_of(sketch);
        let mut wanted = curves_in_file(own, &drawn, &pocket_loop(own)?)?;
        wanted.sort_unstable();
        found.sort_unstable();
        ensure!(found == wanted, "a profile has another loop");
        Ok(())
    }

    /// A plain hole up through a body at a point of a sketch
    fn hole(
        &self,
        body: BodyId,
        sketch: SketchId,
        center: PointId,
        diameter: SizeId,
    ) -> Result<()> {
        let parts = item::hole_parts(self.feature)?;
        self.driver(parts.diameter, "HoleDiameter", diameter)?;
        let tip = self.parameter(parts.tip, "TipAngle")?;
        ensure!(
            tip.equation == tip_in_file()
                && tip.unit == Kind::Angle.unit()
                && (Kind::Angle.of_file(tip.value) - TIP).abs() < SPECK,
            "wrong tip of a hole: {}",
            tip.equation
        );
        let settings = self.record(parts.settings, item::SETTINGS.guid())?;
        ensure!(
            at(settings, 10)? == self.feature.id,
            "the settings belong to another feature"
        );
        self.changes(parts.through, body)?;
        self.changes(parts.body, body)?;

        let (own, drawn) = (self.recipe.sketch_of(sketch), self.drawn(sketch)?);
        let tag = point_in_file(own, &drawn, center)?;
        let name = item::sketch_point(drawn.container, tag);
        let is_named = |id| self.says(id, &item::SKETCH_POINT, &name, "point of a hole");
        // the point that it stays on
        let held = at(self.record(parts.track, item::POINTER.guid())?, 14)?;
        self.says(
            parts.track,
            &item::POINTER,
            &item::held_pointer(held),
            "point of a hole",
        )?;
        is_named(held)?;
        // where it starts: the place, what was picked, and where that was
        let place = self.record(parts.point, item::HOLE_POINT.guid())?;
        let [x, y] = own.place(center).map(|mm| mm / CM);
        let spot = [x, y, 0.];
        let mut r = Reader::new(&place.body);
        ensure!(
            r.take(10 + 4 + 17)?.iter().all(|&own| own == 0),
            "wrong start of a hole"
        );
        is_at(&mut r, spot)?;
        ensure!(
            r.u32()? == 10,
            "a hole starts at something else than a point"
        );
        r.take(3 * 8 + 4)?;
        let (picked, track) = self.picked(link(&mut r)?)?;
        is_named(picked)?;
        let track = self.record(track, item::POINT_TRACK.guid())?;
        let mut r = Reader::at(&track.body, 10);
        is_at(&mut r, spot)?;
        r.take(1 + 16 * 8)?;
        let pointer = link(&mut r)?;
        let again = at(self.record(pointer, item::POINTER.guid())?, 10)?;
        is_named(again)?;
        // the direction: the plane of the same sketch, which looks up
        let carrier = self.record(parts.carrier, item::HOLE_CARRIER.guid())?;
        let mut r = Reader::at(&carrier.body, item::CARRIER_INPUT);
        let input = link(&mut r)?;
        ensure!(
            carrier.body.starts_with(&item::plane_carrier().0),
            "wrong direction of a hole"
        );
        let (picked, track) = self.picked(input)?;
        self.says(
            picked,
            &item::WHOLE,
            &item::whole(drawn.container),
            "carrier of a hole",
        )?;
        self.says(
            track,
            &item::PLANE_TRACK,
            &item::plane_track(),
            "carrier of a hole",
        )
    }

    /// The records that name what was picked and where it was
    fn picked(&self, input: u64) -> Result<(u64, u64)> {
        let place = self.record(input, item::PLACE.guid())?;
        let mut r = Reader::at(&place.body, 10);
        let name = link(&mut r)?;
        r.take(4)?;
        r.utf16()?;
        r.utf16()?;
        r.take(4 + 4 + 4)?;
        Ok((name, link(&mut r)?))
    }

    fn extrusion(
        &self,
        sketch: SketchId,
        body: Option<BodyId>,
        start: Option<&Stated>,
        depth: SizeId,
        lean: Option<&Stated>,
        op: u32,
    ) -> Result<()> {
        let mut reader = Reader::at(&self.feature.body, 17);
        ensure!(reader.u32()? == op, "the extrusion has another operation");
        // a distance on one side, not reversed
        ensure!(
            [reader.u32()?, reader.u32()?] == [1, 2] && reader.u8()? == 0,
            "the extrusion is reversed or has another extent"
        );
        reader.take(5)?;
        ensure!(
            [reader.f64()?, reader.f64()?, reader.f64()?] == [0., 0., 1.],
            "the extrusion does not follow the normal of its sketch"
        );
        // the first reference after them is the optional offset
        match (reader.reference()?, start) {
            (Some(owner), Some(start)) => {
                self.stated(owner, "ProfileOffset", start, Kind::Length)?;
            }
            (None, None) => {}
            _ => bail!("wrong extrusion start"),
        }
        ensure!(reader.reference()?.is_none(), "unexpected second offset");
        self.driver(link(&mut reader)?, "AlongDistance", depth)?;
        let settings = self.record(link(&mut reader)?, item::START.guid())?;
        ensure!(
            at(settings, 10)? == self.feature.id,
            "the start belongs to another feature"
        );
        ensure!(reader.reference()?.is_none(), "unexpected second side");
        let taper = link(&mut reader)?;
        if let Some(lean) = lean {
            self.stated(taper, "TaperAngle", lean, Kind::Angle)?;
        } else {
            let found = self.parameter(taper, "TaperAngle")?;
            ensure!(found.value == 0., "unexpected taper {}", found.equation);
        }
        // the region that it uses, and the body that it changes
        let Some(body) = body else {
            return Ok(());
        };
        reader.take(1 + 4 + 36)?;
        ensure!(reader.u32()? == 1, "an extrusion of several profiles");
        self.profile(link(&mut reader)?, sketch)?;
        reader.take(3 * 4)?;
        ensure!(reader.u32()? == 1, "an extrusion changes several bodies");
        self.changes(link(&mut reader)?, body)
    }

    /// The turn that an owner holds, which is a full one
    fn full_turn(&self, owner: u64, role: &str) -> Result<()> {
        const FULL_TURN: &str = "360.0 deg";
        let turn = self.parameter(owner, role)?;
        ensure!(
            turn.equation == FULL_TURN && (turn.value - std::f64::consts::TAU).abs() < SPECK,
            "the item turns by {}",
            turn.equation
        );
        Ok(())
    }

    /// A pattern that repeats the feature before it all the way around an axis, or over an angle
    fn pattern(&self, count: &Stated, turn: Option<&Stated>) -> Result<()> {
        let spread = self.record(at(self.feature, 10)?, item::SPREAD.guid())?;
        let item::SpreadNames {
            angle,
            count: owner,
            ..
        } = item::spread_names(spread)?;
        let number = self.record(owner, item::COUNT_OWNER.guid())?;
        ensure!(
            at(number, 13)? == self.feature.id,
            "the count belongs to another feature"
        );
        let found = Parameter::read(self.segment, at(number, item::COUNTED_SIZE)?)?;
        ensure!(
            found.role.split('-').next() == Some("countU")
                && found.unit.is_empty()
                && found.equation == self.recipe.words(count.formula())
                && (found.value - count.value()).abs() < SPECK,
            "incorrect equation or value of the count: {}",
            found.equation
        );
        match turn {
            None => self.full_turn(angle, "TotalAngle"),
            Some(turn) => self.stated(angle, "TotalAngle", turn, Kind::Angle),
        }
    }

    /// A full turn to one side
    fn revolution(&self, op: u32) -> Result<()> {
        const BY_ANGLE: u32 = 2;
        let mut reader = Reader::at(&self.feature.body, 14);
        ensure!(
            [reader.u32()?, reader.u32()?] == [op, BY_ANGLE],
            "the revolution does something else with its material or has another extent"
        );
        reader.take(6)?;
        self.full_turn(link(&mut reader)?, "AlongAngle")?;
        let axis = self.record(link(&mut reader)?, item::GROUP.guid())?;
        reader.take(1)?;
        let start = self.record(link(&mut reader)?, item::TURNED_START.guid())?;
        ensure!(
            at(start, 10)? == self.feature.id,
            "the start belongs to another feature"
        );
        self.record(at(axis, 14)?, item::PLACE.guid()).map(drop)
    }

    /// A sweep along the whole of one edge that turns by an angle and joins what it makes
    fn sweep(&self, twist: &Stated) -> Result<()> {
        let mut reader = Reader::at(&self.feature.body, 14);
        ensure!(
            reader.u32()? == joining(Boolean::Join).feature_word(),
            "the sweep does something else with its material"
        );
        reader.take(1 + 4 + 2 + 3 + 8 + 16)?;
        for (role, share) in [
            ("AgainstDistance", 0.0),
            ("AgainstRailDistance", 1.0),
            ("AlongDistance", 1.0),
            ("AlongRailDistance", 1.0),
        ] {
            let found = self.parameter(link(&mut reader)?, role)?;
            ensure!(
                found.unit.is_empty() && found.value == share,
                "{role} is {}",
                found.equation
            );
        }
        ensure!(reader.reference()?.is_none(), "unexpected guide faces");
        let path = self.record(link(&mut reader)?, item::GROUP.guid())?;
        self.record(at(path, 14)?, item::EDGE.guid())?;
        ensure!(reader.reference()?.is_none(), "unexpected guide rail");
        let start = self.record(link(&mut reader)?, item::SWEPT_START.guid())?;
        ensure!(
            at(start, 14)? == self.feature.id,
            "the start belongs to another feature"
        );
        let taper = self.parameter(link(&mut reader)?, "TaperAngle")?;
        ensure!(taper.value == 0., "unexpected taper {}", taper.equation);
        self.stated(link(&mut reader)?, "TwistAngle", twist, Kind::Angle)
    }

    fn motion(&self, by: Placement) -> Result<()> {
        let record = self.record(at(self.feature, 14)?, item::TRANSFORM.guid())?;
        let mut values = Reader::at(&record.body, 37);
        let [x, y, z, origin] = by.map().columns();
        let along = |v: V3| [v.x, v.y, v.z];
        let [x, y, z, origin] = [x, y, z, origin * 0.1].map(along);
        for row in 0..3 {
            for column in [x, y, z, origin] {
                ensure!((values.f64()? - column[row]).abs() < SPECK, "wrong motion");
            }
        }
        Ok(())
    }

    fn combination(&self, op: Boolean, target: BodyId, tool: BodyId) -> Result<()> {
        let (target, tool) = (self.maker(target)?, self.maker(tool)?);
        let mut reader = Reader::at(&self.feature.body, 10);
        ensure!(
            reader.u32()? == joining(op).word(),
            "wrong kind of combination"
        );
        reader.take(4 + 2 + 4)?;
        let operation = self.record(link(&mut reader)?, item::OPERATION.guid())?;
        ensure!(
            at(operation, 28 + 4 + 14 + 2)? == self.feature.id,
            "the operation belongs to another feature"
        );
        reader.u64()?;
        let mut only = |unused: usize| {
            ensure!(reader.u32()? == 1, "a combination needs one of each input");
            let input = link(&mut reader)?;
            reader.take(unused)?;
            Ok(input)
        };
        let (used, hidden, kept) = (only(4 + 4)?, only(0)?, only(0)?);
        ensure!(
            grouped_body(self.segment, kept)? == target,
            "wrong target of a combination"
        );
        ensure!(
            grouped_body(self.segment, used)? == tool && entry_body(self.segment, hidden)? == tool,
            "wrong tool of a combination"
        );
        Ok(())
    }

    fn plane(&self, level: &Stated) -> Result<()> {
        let [along, further] = plane::distances(self.feature)?;
        self.stated(along, "AlongDistance", level, Kind::Length)?;
        let further = self.parameter(further, "ExtraOffset")?;
        ensure!(
            further.value == 0.,
            "unexpected offset {}",
            further.equation
        );
        Ok(())
    }

    fn sketch(&self, id: SketchId, targets: &mut Dimensions) -> Result<()> {
        let sketch = self.recipe.sketch_of(id);
        let mut scope = Reader::at(&self.feature.body, 11);
        let count = scope.count(11)?;
        let owners = (0..count)
            .map(|_| link(&mut scope))
            .collect::<Result<Vec<_>>>()?;
        scope.take(5)?;
        let container = self.record(link(&mut scope)?, CONTAINER)?;
        let mut frames = Reader::at(&container.body, 14);
        ensure!(
            frames.ascii()? == "EntityGenesis" && frames.ascii()? == "IntrinsicMetaTypeuint64",
            "unknown sketch container"
        );
        frames.u64()?;
        frames.utf16()?;
        frames.take(9)?;
        let relations = frames.count(11)?;
        frames.take(relations * 11)?;
        ensure!(
            frames.u8()? == 1 && frames.count(11)? == count,
            "wrong sketch dimension count"
        );
        let dimensions = sketch
            .all_rules()
            .iter()
            .filter_map(|rule| rule.size().map(|size| (rule, size)));
        ensure!(
            dimensions.clone().count() == count,
            "wrong number of driving dimensions"
        );
        for (owner, (rule, size)) in owners.into_iter().zip(dimensions) {
            let (guid, role, members) = match rule {
                Rule::Distance(..) => (
                    "8C780195-72C0-4a56-A911-E43AB14357F2",
                    "Linear Dimension",
                    2,
                ),
                Rule::Radius(..) => (
                    "8EDAC24D-35D4-4591-B8E7-B3EA081C9DF0",
                    "Radial Dimension",
                    1,
                ),
                Rule::Angle(..) => (
                    "6EEAFDE5-59C4-424D-8EBE-77CDBC562017",
                    "Angular Dimension",
                    2,
                ),
                _ => unreachable!("only driving rules have sizes"),
            };
            let frame = self.record(link(&mut frames)?, guid)?;
            // the text has variable length. The frame ends with owner, member list and null
            let end = frame
                .paired
                .ok_or_eyre("dimension frame has no inner header")?;
            let start = end
                .checked_sub(11 + 4 + members * 11 + 1)
                .ok_or_eyre("short dimension frame")?;
            let mut tail = Reader::at(&frame.body, start);
            ensure!(
                link(&mut tail)? == owner && tail.count(11)? == members,
                "dimension frame names another owner"
            );
            let name = self.driver(owner, role, size)?;
            ensure!(
                targets.insert(name, (id, *rule)).is_none(),
                "dimension owner used twice"
            );
        }
        Ok(())
    }

    fn check(&self, step: &Step, targets: &mut Dimensions) -> Result<()> {
        match *step {
            Step::Plane { ref level, .. } => self.plane(level),
            Step::Sketch(id) => self.sketch(id, targets),
            Step::Extrude {
                sketch,
                ref start,
                height,
                ..
            } => self.extrusion(sketch, None, start.as_ref(), height, None, item::NEW_BODY),
            Step::Revolve { .. } => self.revolution(item::NEW_BODY),
            Step::Turned { op, .. } => self.revolution(joining(op).feature_word()),
            Step::Swept { ref twist, .. } => self.sweep(twist),
            Step::Around {
                ref count,
                ref turn,
                ..
            } => self.pattern(count, turn.as_ref()),
            Step::Raised {
                body,
                sketch,
                ref start,
                depth,
                ref lean,
                op,
                ..
            } => {
                let op = joining(op).feature_word();
                self.extrusion(sketch, Some(body), start.as_ref(), depth, lean.as_ref(), op)
            }
            Step::Move { by, .. } => self.motion(by),
            Step::Combine { body, tool, op } => self.combination(op, body, tool),
            Step::Hole {
                body,
                sketch,
                center,
                diameter,
            } => self.hole(body, sketch, center, diameter),
            Step::Fillet { radius, .. } => {
                let set = self.record(at(self.feature, 14)?, item::FILLET_SET.guid())?;
                self.driver(at(set, 52)?, "Radius", radius).map(drop)
            }
            Step::Chamfer { size, .. } => {
                let set = self.record(at(self.feature, 34)?, item::CHAMFER_SET.guid())?;
                self.driver(at(set, 13)?, "Distance", size).map(drop)
            }
        }
    }
}

/// Check the dimensions of one entry after the timeline kinds match
pub(crate) fn check(
    recipe: &Recipe,
    segment: &Segment,
    id: u64,
    step: &Step,
    earlier: &Earlier,
    targets: &mut Dimensions,
) -> Result<()> {
    Scope {
        recipe,
        segment,
        feature: segment.get(id)?,
        earlier,
    }
    .check(step, targets)
    .wrap_err_with(|| format!("parameter binding of feature {id}"))
}
