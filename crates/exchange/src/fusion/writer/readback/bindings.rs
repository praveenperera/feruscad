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
        segment::{Record, Segment},
    },
};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::{Placement, V3};
use std::collections::BTreeMap;

/// Each local parameter belongs to one dimension, even for a shared driving size
pub(crate) type Dimensions = BTreeMap<String, (SketchId, Rule)>;

/// The step in the file that made each body
pub(crate) type Makers = BTreeMap<BodyId, u64>;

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
    makers: &'a Makers,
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
        let size = Parameter::read(self.segment, at(record, 37)?)?;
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
    ) -> Result<()> {
        let mut reader = Reader::at(&self.feature.body, 21);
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
            Some(lean) => self.stated(taper, "TaperAngle", lean, Kind::Angle),
            None => {
                let found = self.parameter(taper, "TaperAngle")?;
                ensure!(found.value == 0., "unexpected taper {}", found.equation);
                Ok(())
            }
        }
    }

    /// A full turn to one side that makes a new solid
    fn revolution(&self) -> Result<()> {
        const NEW_BODY: u32 = 4;
        const BY_ANGLE: u32 = 2;
        const FULL_TURN: &str = "360.0 deg";
        let mut reader = Reader::at(&self.feature.body, 14);
        ensure!(
            [reader.u32()?, reader.u32()?] == [NEW_BODY, BY_ANGLE],
            "the revolution makes no new body or has another extent"
        );
        reader.take(6)?;
        let turn = self.parameter(link(&mut reader)?, "AlongAngle")?;
        ensure!(
            turn.equation == FULL_TURN && (turn.value - std::f64::consts::TAU).abs() < super::SPECK,
            "the revolution turns by {}",
            turn.equation
        );
        let axis = self.record(link(&mut reader)?, item::GROUP.guid())?;
        reader.take(1)?;
        let start = self.record(link(&mut reader)?, item::REVOLVE_START)?;
        ensure!(
            at(start, 10)? == self.feature.id,
            "the start belongs to another feature"
        );
        self.record(at(axis, 14)?, item::PLACE.guid()).map(drop)
    }

    fn motion(&self, by: Placement) -> Result<()> {
        let record = self.record(at(self.feature, 14)?, item::TRANSFORM.guid())?;
        let mut values = Reader::at(&record.body, 37);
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
        Ok(())
    }

    fn combination(&self, op: Boolean, target: BodyId, tool: BodyId) -> Result<()> {
        let made_by = |body: BodyId| {
            let own = self.makers.get(&body).copied();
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
            Step::Sketch(id) => self.sketch(id, targets),
            Step::Extrude {
                ref start, height, ..
            } => self.extrusion(start.as_ref(), height, None),
            Step::Revolve { .. } => self.revolution(),
            Step::Pocket {
                ref start,
                depth,
                ref lean,
                ..
            } => self.extrusion(start.as_ref(), depth, lean.as_ref()),
            Step::Move { by, .. } => self.motion(by),
            Step::Combine { body, tool, op } => self.combination(op, body, tool),
            Step::Hole { diameter, .. } => {
                // the writer emits a simple through drill with no thread or counterbore
                self.driver(at(self.feature, 182)?, "HoleDiameter", diameter)
                    .map(drop)
            }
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
    makers: &Makers,
    targets: &mut Dimensions,
) -> Result<()> {
    Scope {
        recipe,
        segment,
        feature: segment.get(id)?,
        makers,
    }
    .check(step, targets)
    .wrap_err_with(|| format!("parameter binding of feature {id}"))
}
