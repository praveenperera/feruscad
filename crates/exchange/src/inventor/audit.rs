//! Check links in the finished RSe streams against the typed construction
use super::{
    bytes::{Id, Reader},
    class,
    document::Segment,
    graph::{Body, Graph, Operation, Reach, Relation, Travel},
    parameters::{Dimension, Expression, Operator, ParameterId},
    rse::bulk::Record,
};
use eyre::{OptionExt, Result, ensure};
use std::collections::BTreeMap;
pub struct Evidence {
    pub lengths: BTreeMap<String, f64>,
    pub selectors: Vec<Vec<(u32, u32)>>,
    pub makers: Vec<u32>,
}

fn at(record: &Record, offset: usize) -> Result<Reader<'_>> {
    Ok(Reader::new(
        record
            .payload
            .get(offset..)
            .ok_or_eyre("short Inventor record")?,
    ))
}
fn word(record: &Record, offset: usize) -> Result<u32> {
    at(record, offset)?.u32()
}
fn number(record: &Record, offset: usize) -> Result<f64> {
    Ok(f64::from_le_bytes(at(record, offset)?.array()?))
}
fn text(record: &Record, offset: usize) -> Result<String> {
    Ok(String::from_utf16(&at(record, offset)?.utf16()?)?)
}
fn index(record: &Record) -> u32 {
    record.block as u32 + 1
}
fn link(record: &Record) -> u32 {
    index(record) | 0x8000_0000
}
fn data(records: &[Record], id: u32) -> Result<&Record> {
    records
        .get(((id & 0x7fff_ffff) as usize).wrapping_sub(1))
        .ok_or_eyre("bad Inventor reference")
}
fn records(rows: &[Record], class: Id) -> impl Iterator<Item = &Record> {
    rows.iter().filter(move |r| r.id == class)
}
struct Design<'a> {
    rows: &'a [Record],
    parameters: Vec<&'a Record>,
}
impl Design<'_> {
    fn get(&self, reference: u32, class: Id) -> Result<&Record> {
        let record = data(self.rows, reference)?;
        ensure!(record.id == class, "wrong Inventor record class");
        Ok(record)
    }
    fn size(&self, id: ParameterId) -> u32 {
        link(self.parameters[id.0])
    }
    fn formula(&self, id: u32, term: &Expression) -> Result<()> {
        let r = data(self.rows, id)?;
        match term {
            Expression::Length(_) | Expression::Number(_) | Expression::Degrees(_) => {
                let (value, unit) = match term {
                    Expression::Length(v) => (*v / 10., class::METRE),
                    Expression::Number(v) => (*v, class::UNITLESS),
                    Expression::Degrees(v) => (v.to_radians(), class::DEGREE),
                    _ => unreachable!(),
                };
                let typed = self.get(word(r, 6)?, class::UNIT)?;
                self.get(word(typed, 18)?, unit)?;
                ensure!(
                    r.id == class::NUMBER && number(r, 10)? == value,
                    "wrong literal"
                )
            }
            Expression::Parameter(p) => ensure!(
                r.id == class::SAME_AS && word(r, 10)? == self.size(*p),
                "parameter dependency changed"
            ),
            Expression::Group(inner) | Expression::Negative(inner) => {
                let class = if matches!(term, Expression::Group(_)) {
                    class::BRACKETS
                } else {
                    class::NEGATIVE
                };
                ensure!(r.id == class, "wrong unary equation");
                self.formula(word(r, 10)?, inner)?;
            }
            Expression::Pair(op, pair) => {
                let class = match op {
                    Operator::Plus => class::PLUS,
                    Operator::Minus => class::MINUS,
                    Operator::Times => class::TIMES,
                    Operator::Over => class::OVER,
                };
                ensure!(r.id == class, "wrong equation operator");
                self.formula(word(r, 10)?, &pair[0])?;
                self.formula(word(r, 14)?, &pair[1])?;
            }
        }
        Ok(())
    }

    fn sizes(&self, graph: &Graph) -> Result<BTreeMap<String, f64>> {
        let mut lengths = BTreeMap::new();
        ensure!(
            self.parameters.len() >= graph.sizes.list().len(),
            "missing driving parameter"
        );
        let table = records(self.rows, class::TABLE)
            .next()
            .ok_or_eyre("missing parameter table")?;
        ensure!(
            word(table, 22)? as usize == self.parameters.len(),
            "parameter table count"
        );
        for (i, p) in graph.sizes.list().iter().enumerate() {
            let row = self.parameters[i];
            ensure!(
                word(table, 34 + 4 * i)? == link(row),
                "parameter missing from table"
            );
            let mut r = at(row, 30)?;
            ensure!(
                String::from_utf16(&r.utf16()?)? == p.name,
                "parameter name changed"
            );
            r.u32()?;
            let unit = self.get(r.u32()?, class::UNIT)?;
            let value = graph.sizes.values()[i];
            let (base, magnitude) = match value.dimension {
                Dimension::Length => (class::LENGTH, value.value / 10.),
                Dimension::Angle => (class::ANGLE, value.value),
                Dimension::Plain => (class::UNITLESS, value.value),
            };
            self.get(word(unit, 18)?, base)?;
            self.formula(r.u32()?, &p.equation)?;
            let read = f64::from_le_bytes(r.array()?);
            ensure!(
                read == magnitude && f64::from_le_bytes(r.array()?) == read,
                "stale parameter value"
            );
            if base == class::LENGTH {
                lengths.insert(p.name.clone(), read * 10.);
            }
        }
        Ok(lengths)
    }

    fn sketches(&self, graph: &Graph) -> Result<Vec<u32>> {
        let rows: Vec<_> = records(self.rows, class::SKETCH).collect();
        ensure!(rows.len() == graph.sketches.len(), "sketch count");
        for (r, sketch) in rows.iter().zip(&graph.sketches) {
            let count = sketch.points.len()
                + sketch.lines.len()
                + 2 * sketch.circles.len()
                + sketch.relations.len();
            ensure!(word(r, 34)? as usize == count, "sketch element count");
            let element = |i: usize| word(r, 42 + i * 4);
            for (i, [x, y]) in sketch.points.iter().enumerate() {
                let p = self.get(element(i)?, class::POINT)?;
                ensure!(
                    word(p, 34)? == link(r)
                        && number(p, 38)? == x / 10.
                        && number(p, 46)? == y / 10.,
                    "sketch point moved"
                );
            }
            for (i, (a, b)) in sketch.lines.iter().enumerate() {
                let line = self.get(element(sketch.points.len() + i)?, class::LINE)?;
                ensure!(
                    word(line, 54)? == element(a.0)? && word(line, 58)? == element(b.0)?,
                    "sketch line endpoints changed"
                );
            }
            let transform = self.get(element(count)?, class::TRANSFORM)?;
            let mut matrix = at(transform, 30)?;
            let ones = matrix.u16()?;
            let zeros = matrix.u16()?;
            let z = match zeros {
                0x7bde => 0.,
                0x73de => f64::from_le_bytes(matrix.array()?) * 10.,
                _ => eyre::bail!("wrong sketch rotation"),
            };
            ensure!(
                ones == 0x8421 && (z - sketch.z).abs() < 1e-6,
                "wrong sketch plane"
            );
            let base = sketch.points.len() + sketch.lines.len();
            for (i, c) in sketch.circles.iter().enumerate() {
                let id = element(base + i)?;
                let row = self.get(id, class::CIRCLE)?;
                let radius = self.get(element(count - sketch.circles.len() + i)?, class::RADIUS)?;
                ensure!(
                    word(row, 86)? == element(c.center.0)?
                        && number(row, 90)? == graph.mm(c.radius) / 10.
                        && word(radius, 46)? == self.size(c.radius)
                        && word(radius, 54)? == id,
                    "circle lost its center or radius"
                );
            }
            for (i, relation) in sketch.relations.iter().enumerate() {
                let row = data(self.rows, element(base + sketch.circles.len() + i)?)?;
                match relation {
                    Relation::Across(a, b, p) | Relation::Up(a, b, p) => {
                        let kind = if matches!(relation, Relation::Across(..)) {
                            class::ACROSS
                        } else {
                            class::UP
                        };
                        ensure!(
                            row.id == kind
                                && word(row, 50)? == element(a.0)?
                                && word(row, 54)? == element(b.0)?
                                && word(row, 58)? == self.size(*p),
                            "point dimension changed"
                        );
                    }
                    Relation::Distance(a, b, p) => ensure!(
                        row.id == class::DISTANCE
                            && word(row, 46)? == self.size(*p)
                            && word(row, 54)? == element(a.0)?
                            && word(row, 58)? == element(b.0)?,
                        "distance constraint changed"
                    ),
                    Relation::Angle(a, b, p) => ensure!(
                        row.id == class::ANGLE_BETWEEN
                            && word(row, 46)? == self.size(*p)
                            && word(row, 54)? == element(sketch.points.len() + a.0)?
                            && word(row, 58)? == element(sketch.points.len() + b.0)?,
                        "angle constraint changed"
                    ),
                    _ => {
                        let line = |i: usize| sketch.points.len() + i;
                        let (class, a, b) = match relation {
                            Relation::Fixed(p) => (class::FIX, p.0, None),
                            Relation::Horizontal(l) => (class::HORIZONTAL, line(l.0), None),
                            Relation::Vertical(l) => (class::VERTICAL, line(l.0), None),
                            Relation::Level(a, b) => (class::LEVEL, a.0, Some(b.0)),
                            Relation::Plumb(a, b) => (class::PLUMB, a.0, Some(b.0)),
                            Relation::Coincident(a, b) => (class::COINCIDENT, a.0, Some(b.0)),
                            Relation::On(a, l) => (class::COINCIDENT, a.0, Some(line(l.0))),
                            Relation::Equal(a, b) => (class::EQUAL, line(a.0), Some(line(b.0))),
                            _ => unreachable!(),
                        };
                        ensure!(
                            row.id == class && word(row, 50)? == element(a)?,
                            "sketch constraint changed"
                        );
                        if let Some(b) = b {
                            ensure!(
                                word(row, 54)? == element(b)?,
                                "sketch constraint operand changed"
                            );
                        }
                    }
                }
            }
        }
        Ok(rows.iter().map(|r| index(r)).collect())
    }

    fn features(
        &self,
        graph: &Graph,
        browser: &[Record],
        result: &Record,
    ) -> Result<Vec<Vec<(u32, u32)>>> {
        let sketches = self.sketches(graph)?;
        let features: Vec<_> = records(self.rows, class::FEATURE).collect();
        let nodes: Vec<_> = records(browser, class::FEATURE_NODE).collect();
        ensure!(
            features.len() == graph.features.len()
                && nodes.len() == features.len()
                && word(result, 30)? as usize == features.len(),
            "feature count mismatch"
        );
        let table = records(self.rows, class::NAME_TABLE)
            .next()
            .ok_or_eyre("missing name table")?;
        let mut all = vec![];
        for (i, f) in graph.features.iter().enumerate() {
            let row = features[i];
            ensure!(
                text(nodes[i], 0)? == f.name && word(result, 38 + 4 * i)? == index(row),
                "browser or result order changed"
            );
            let label = self.get(word(row, 6)?, class::LABEL)?;
            if let Some(id) = f.operation.sketch() {
                ensure!(
                    word(label, 46)? == sketches[id.0] | 0x8000_0000,
                    "wrong sketch owner"
                );
            }
            let slot = |n: usize| word(row, 46 + n * 4);
            let choice = |n, class| -> Result<u16> { at(self.get(slot(n)?, class)?, 32)?.u16() };
            let mut selectors = vec![];
            match &f.operation {
                Operation::Extrude { body, travel, .. } => {
                    let op = match body {
                        Body::New(_) => 1,
                        Body::Cut(_) => 2,
                        Body::Join(_) => 3,
                    };
                    let extent = if matches!(body, Body::Cut(Reach::Through)) {
                        5
                    } else {
                        1
                    };
                    let down = at(self.get(slot(3)?, class::FLAG)?, 38)?.u8()?;
                    ensure!(
                        choice(0, class::PART_OPERATION)? == op
                            && choice(6, class::EXTENT)? == extent
                            && down == u8::from(*travel == Travel::Down),
                        "extrusion extent changed"
                    );
                    if let Some(p) = body.length() {
                        ensure!(slot(4)? == self.size(p), "wrong extrusion length")
                    }
                }
                Operation::Hole {
                    sketch,
                    center,
                    diameter,
                } => {
                    let centers = self.get(slot(7)?, class::CENTERS)?;
                    let drawing = self.get(sketches[sketch.0], class::SKETCH)?;
                    ensure!(
                        word(centers, 46)? == word(drawing, 42 + 4 * center.0)?
                            && slot(1)? == self.size(*diameter)
                            && choice(9, class::EXTENT)? == 5,
                        "hole center, diameter or extent changed"
                    );
                }
                Operation::Fillet { radius: size, .. } | Operation::Chamfer { size, .. } => {
                    let (edges, p) = if matches!(f.operation, Operation::Fillet { .. }) {
                        let sets = self.get(slot(0)?, class::EDGE_SETS)?;
                        let set = self.get(word(sets, 46)?, class::EDGE_SET)?;
                        (word(set, 30)?, word(set, 34)?)
                    } else {
                        (slot(0)?, slot(2)?)
                    };
                    let edges = self.get(edges, class::EDGES)?;
                    ensure!(
                        p == self.size(*size)
                            && word(edges, 34)? as usize == f.operation.edges().len(),
                        "edge treatment changed"
                    );
                    for (n, edge) in f.operation.edges().iter().enumerate() {
                        let item = self.get(word(edges, 46 + n * 4)?, class::EDGE)?;
                        let selector = self.get(word(item, 46)?, class::EDGE_NAME)?;
                        let key = word(selector, 77)?;
                        ensure!(
                            key > 0
                                && word(selector, 56)? == index(features[edge.feature.0])
                                && word(selector, 73)? == link(table),
                            "wrong selector generator"
                        );
                        let entry = self.get(
                            word(table, 22 + 8 * (key as usize - 1))?,
                            class::SWEPT_EDGE_NAME,
                        )?;
                        let sketch_id = graph.features[edge.feature.0]
                            .operation
                            .sketch()
                            .ok_or_eyre("edge without sketch")?;
                        let sketch = &graph.sketches[sketch_id.0];
                        let maker = index(features[edge.feature.0]);
                        let point = sketch.point_name(edge.corner);
                        ensure!(
                            word(entry, 6)? == 1
                                && word(entry, 79)? == maker
                                && word(entry, 145)? == point
                                && word(entry, 149)? == 18,
                            "wrong edge name"
                        );
                        let named = |offset, kind| -> Result<_> {
                            ensure!(word(entry, offset)? == link(table), "wrong name table");
                            let k = word(entry, offset + 4)? as usize;
                            ensure!(k > 0 && k <= word(table, 10)? as usize, "missing name");
                            let row = self.get(word(table, 22 + 8 * (k - 1))?, kind)?;
                            ensure!(word(row, 62)? == maker, "wrong name owner");
                            Ok(row)
                        };
                        for (at, kind) in
                            [(46, class::START_CORNER_NAME), (54, class::END_CORNER_NAME)]
                        {
                            ensure!(word(named(at, kind)?, 74)? == point, "wrong sketch corner");
                        }
                        for (at, line) in [91, 100].into_iter().zip(edge.lines) {
                            ensure!(
                                word(named(at, class::FACE_NAME)?, 78)? == sketch.line_name(line),
                                "wrong edge side"
                            );
                        }
                        selectors.push((index(selector), key));
                    }
                }
            }
            all.push(selectors);
        }
        Ok(all)
    }
}

pub fn check(segments: &[Segment], plan: &Graph) -> Result<Evidence> {
    let rows = |kind: &str| {
        segments
            .iter()
            .find(|s| s.kind == kind)
            .map(|s| s.bulk.records.as_slice())
            .ok_or_eyre("missing history segment")
    };
    let design = rows("PmDcSegmentType")?;
    let dc = Design {
        rows: design,
        parameters: records(design, class::PARAMETER).collect(),
    };
    let lengths = dc.sizes(plan)?;
    let makers = records(design, class::FEATURE).map(index).collect();
    let result = records(rows("PmResultSegmentType")?, class::RESULTS)
        .next()
        .ok_or_eyre("no results")?;
    let selectors = dc.features(plan, rows("PmBRxSegmentType")?, result)?;
    Ok(Evidence {
        lengths,
        selectors,
        makers,
    })
}
