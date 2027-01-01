//! Follow the links in the saved Design segment. A decoder may reconstruct a
//! feature from parameter roles even when the feature names the wrong owner

use super::super::write::joining;
use super::super::{
    formula::Kind,
    recipe::{BodyId, Recipe, Rule, SizeId, SketchId, Stated, Step},
    structure::{
        bytes::Reader,
        design::{CONTAINER, entry_body, grouped_body},
        item,
        parameter::Parameter,
        plane,
        segment::{Record, Segment},
        tables::{Identities, Table},
    },
};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::{Placement, V3};
use std::collections::BTreeMap;

mod inputs;
mod loft;

/// Each local parameter belongs to one dimension, even for a shared driving size
pub(crate) type Dimensions = BTreeMap<String, (SketchId, Rule)>;

/// The steps of the file so far that later ones refer to
#[derive(Default)]
pub(crate) struct Items {
    /// The one that made each body
    pub makers: BTreeMap<BodyId, u64>,
    /// The one of each sketch
    pub sketches: BTreeMap<SketchId, u64>,
}

fn link(reader: &mut Reader<'_>) -> Result<u64> {
    reader
        .reference()?
        .ok_or_eyre("missing dimension reference")
}

fn at(record: &Record, offset: usize) -> Result<u64> {
    link(&mut Reader::at(&record.body, offset))
}

struct Scope<'a> {
    recipe: &'a Recipe,
    segment: &'a Segment,
    feature: &'a Record,
    items: &'a Items,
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
        let (unit, value) = match size.kind() {
            Kind::Length => ("mm", found.value * 10.),
            Kind::Angle => ("deg", found.value.to_degrees()),
            Kind::Number => ("", found.value),
        };
        ensure!(
            found.unit == unit && (value - size.value()).abs() < super::SPECK,
            "wrong unit or value for {role} driven by {name}"
        );
        Ok(found.name)
    }

    /// Checks an amount that the step computes from sizes without a name of its own
    fn stated(&self, owner: u64, role: &str, wanted: &Stated, kind: Kind) -> Result<()> {
        let found = self.parameter(owner, role)?;
        let (unit, value) = match kind {
            Kind::Length => ("mm", found.value * 10.),
            Kind::Angle => ("deg", found.value.to_degrees()),
            Kind::Number => ("", found.value),
        };
        ensure!(
            found.equation == self.recipe.words(wanted.formula())
                && found.unit == unit
                && (value - wanted.value()).abs() < super::SPECK,
            "incorrect equation or value of {role}: {}",
            found.equation
        );
        Ok(())
    }

    fn extrusion(
        &self,
        start: Option<&Stated>,
        depth: SizeId,
        lean: Option<&Stated>,
        op: u32,
    ) -> Result<Reader<'a>> {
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
        match lean {
            Some(lean) => self.stated(taper, "TaperAngle", lean, Kind::Angle)?,
            None => {
                let found = self.parameter(taper, "TaperAngle")?;
                ensure!(found.value == 0., "unexpected taper {}", found.equation);
            }
        }
        Ok(reader)
    }

    /// The turn that an owner holds, which is a full one
    fn full_turn(&self, owner: u64, role: &str) -> Result<()> {
        const FULL_TURN: &str = "360.0 deg";
        let turn = self.parameter(owner, role)?;
        ensure!(
            turn.equation == FULL_TURN && (turn.value - std::f64::consts::TAU).abs() < super::SPECK,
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
                && (found.value - count.value()).abs() < super::SPECK,
            "incorrect equation or value of the count: {}",
            found.equation
        );
        match turn {
            None => self.full_turn(angle, "TotalAngle"),
            Some(turn) => self.stated(angle, "TotalAngle", turn, Kind::Angle),
        }
    }

    /// A full turn to one side
    fn revolution(&self, op: u32) -> Result<Reader<'a>> {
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
        self.record(at(axis, 14)?, item::PLACE.guid())?;
        Ok(reader)
    }

    /// A sweep along the whole of one edge that turns by an angle and joins what it makes
    fn sweep(&self, twist: &Stated) -> Result<Reader<'a>> {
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
        self.stated(link(&mut reader)?, "TwistAngle", twist, Kind::Angle)?;
        Ok(reader)
    }

    /// The group selected by the Move can disagree with the bodies in its dependency list.
    fn motion(&self, body: BodyId, by: Placement, identities: &Identities) -> Result<u64> {
        let mut inputs = Reader::at(&self.feature.body, 9);
        ensure!(
            inputs.u8()? == 1 && inputs.u32()? == 0,
            "unexpected Move options"
        );
        let record = self.record(link(&mut inputs)?, item::TRANSFORM.guid())?;
        let group = self
            .segment
            .get(self.body_in(&mut inputs, body, identities)?)?;
        let mut members = Reader::at(&group.body, 9);
        ensure!(
            members.u8()? == 0 && members.u32()? == 1,
            "a Move needs one body in its group"
        );
        let selected = self.record(link(&mut members)?, item::BODY.guid())?;
        let mut pick = Reader::at(&selected.body, 26);
        link(&mut pick)?;
        pick.u32()?;
        pick.utf16()?;
        pick.utf16()?;
        pick.take(8)?;
        ensure!(
            pick.u32()? == 0 && pick.u32()? == 1,
            "invalid Move browser selection"
        );
        let maker = entry_body(self.segment, link(&mut pick)?)?;
        ensure!(
            self.items.makers.get(&body) == Some(&maker),
            "wrong Move browser node"
        );

        const FREE_MOTION: u32 = 5;
        let mut values = Reader::at(&record.body, 32);
        ensure!(
            values.u32()? == FREE_MOTION && values.u8()? == 0,
            "expected a free motion"
        );
        let [x, y, z, origin] = by.map().columns();
        let along = |v: V3| [v.x, v.y, v.z];
        let [x, y, z, origin] = [x, y, z, origin * 0.1].map(along);
        for row in 0..3 {
            for column in [x, y, z, origin] {
                ensure!(
                    (values.f64()? - column[row]).abs() < super::SPECK,
                    "wrong motion"
                );
            }
        }
        for expected in [0., 0., 0., 1.] {
            ensure!(values.f64()? == expected, "non-affine motion matrix");
        }
        // Both the transform and the common item footer name the owning scope.
        ensure!(
            values.take(7)? == [0, 0, 1, 0, 0, 0, 0],
            "unexpected transform options"
        );
        let owner = link(&mut values)?;
        let footer = record.paired.and_then(|end| end.checked_sub(11));
        let footer = footer.ok_or_eyre("missing transform footer")?;
        ensure!(
            owner == self.feature.id && at(record, footer)? == owner,
            "the transform belongs to another Move"
        );
        Ok(selected.id)
    }

    fn combination(&self, op: Boolean, target: BodyId, tool: BodyId) -> Result<()> {
        let made_by = |body: BodyId| {
            let own = self.items.makers.get(&body).copied();
            own.ok_or_eyre("no step made a body of a combination")
        };
        let (target, tool) = (made_by(target)?, made_by(tool)?);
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
                ref start, height, ..
            } => self
                .extrusion(start.as_ref(), height, None, item::NEW_BODY)
                .map(drop),
            Step::Revolve { .. } => self.revolution(item::NEW_BODY).map(drop),
            Step::Turned {
                body, sketch, op, ..
            } => {
                let mut rest = self.revolution(joining(op).feature_word())?;
                rest.take(1)?;
                self.region(&mut rest, sketch, body)
            }
            Step::Swept {
                body,
                sketch,
                ref twist,
                ..
            } => {
                let mut rest = self.sweep(twist)?;
                rest.take(4)?;
                self.region(&mut rest, sketch, body)
            }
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
            } => {
                let op = joining(op).feature_word();
                let mut rest = self.extrusion(start.as_ref(), depth, lean.as_ref(), op)?;
                rest.take(1 + 4 + 36)?;
                self.region(&mut rest, sketch, body)
            }
            Step::Loft { body, sections, op } => self.loft(body, sections, op),
            Step::Move { body, by } => self.motion(body, by, &Table::of(self.segment)?.1).map(drop),
            Step::Combine { body, tool, op } => self.combination(op, body, tool),
            Step::Hole {
                body,
                sketch,
                center,
                diameter,
            } => self.hole(sketch, center, diameter, body),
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

/// Resolve the component's body makers by their new record numbers after joining.
pub(crate) fn component_moves(
    recipe: &Recipe,
    segment: &Segment,
    ids: &[u64],
    identities: &Identities,
    start: usize,
    moves: &mut BTreeMap<usize, super::JoinedMove>,
) -> Result<()> {
    ensure!(
        ids.len() == recipe.steps().count(),
        "incomplete component timeline"
    );
    let mut items = Items::default();
    for (position, (step, &id)) in recipe.steps().zip(ids).enumerate() {
        if let Some(body) = step.made() {
            items.makers.insert(body, id);
        }
        if let Step::Move { body, by } = *step {
            let input = Scope {
                recipe,
                segment,
                feature: segment.get(id)?,
                items: &items,
            }
            .motion(body, by, identities)?;
            let maker = ids[..position]
                .iter()
                .position(|record| Some(record) == items.makers.get(&body))
                .ok_or_eyre("the Move has no earlier body maker")?;
            moves.insert(
                start + position,
                super::JoinedMove {
                    maker: start + maker,
                    input,
                    by,
                },
            );
        }
    }
    Ok(())
}

/// Check the dimensions of one entry after the timeline kinds match
pub(crate) fn check(
    recipe: &Recipe,
    segment: &Segment,
    id: u64,
    step: &Step,
    items: &Items,
    targets: &mut Dimensions,
) -> Result<()> {
    Scope {
        recipe,
        segment,
        feature: segment.get(id)?,
        items,
    }
    .check(step, targets)
    .wrap_err_with(|| format!("parameter binding of feature {id}"))
}
