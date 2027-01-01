use super::{
    Expr, ExprKind, Formula, Kind, Lower, Node, Span, Value, bare,
    expand::{MAX_ITEMS, Named, Trail, fits},
    sketch::Sketch,
};
use crate::syntax::For;
use feruscad_files::parametric::{PlannedLoop, PlannedSketch};

#[derive(Clone)]
pub(super) struct Lists {
    pub(super) driver: Formula,
    pub(super) low: i64,
    pub(super) cases: Vec<Vec<Value>>,
}

impl Lower<'_> {
    pub(super) fn list_cases(
        &mut self,
        step: &For,
        span: Span,
        to: &Expr,
        end: &Node,
        trail: &Trail,
    ) -> Option<Value> {
        let Kind::Integer(driver, bounds) = &end.kind else {
            return None;
        };
        let [low, high] = bounds.hull();
        let ExprKind::Name(n) = &bare(to).kind else {
            return None;
        };
        let result = bare(step.body.result.as_ref()?);
        let flattened =
            matches!(&result.kind,ExprKind::Method{name,..} if name.text.as_ref()=="flat");
        if high.checked_sub(low)? > 7
            || step.guard.is_some()
            || step.state.is_some()
            || !(flattened || matches!(result.kind, ExprKind::List(_) | ExprKind::For(_)))
        {
            return None;
        }
        let declaration = self.syntax.declaration(n.span)?;
        let (_, counted) = self.with_trail(|own| own.lose_fixed(driver));
        let mut trail = trail.clone();
        trail.join(&counted);
        let mut cases = vec![];
        for count in low..=high {
            let local = Named::new(self.node(declaration, Kind::Whole(count)), &trail);
            let result =
                self.supposing(|s| s.with_local(declaration, local, |s| s.unroll(step, span)))?;
            cases.push(result.items()?.to_vec());
        }
        Some(self.node(
            span,
            Kind::Lists(Lists {
                driver: driver.clone(),
                low,
                cases,
            }),
        ))
    }
}

pub(super) fn combine(a: &Node, b: Option<&Node>) -> Option<Kind> {
    let rows = |n: &Node| match &n.kind {
        Kind::Lists(r) => Some((r.driver.clone(), r.low, r.cases.len())),
        _ => None,
    };
    let domain = rows(a).or_else(|| b.and_then(rows));
    if b.and_then(rows).is_some_and(|r| Some(r) != domain) {
        return None;
    }
    fn at(n: &Node, i: usize) -> Option<&[Value]> {
        match &n.kind {
            Kind::Lists(r) => Some(r.cases.get(i)?),
            _ => n.items(),
        }
    }
    let merge = |i| {
        let left = at(a, i)?;
        if let Some(right) = b {
            let right = at(right, i)?;
            return (left.len() + right.len() <= MAX_ITEMS)
                .then(|| left.iter().chain(right).cloned().collect());
        }
        let mut out = vec![];
        for group in left {
            let items = group.items()?;
            if out.len() + items.len() > MAX_ITEMS {
                return None;
            }
            out.extend_from_slice(items);
        }
        Some(out)
    };
    Some(if let Some((driver, low, n)) = domain {
        Kind::Lists(Lists {
            driver,
            low,
            cases: (0..n).map(merge).collect::<Option<_>>()?,
        })
    } else {
        Kind::Items(merge(0)?)
    })
}

type Point = [Formula; 2];

impl Lists {
    pub(super) fn select<const N: usize>(&self, points: &[[Formula; N]]) -> Option<[Formula; N]> {
        let point = std::array::from_fn(|axis| {
            points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let distance =
                        (self.driver.clone() - Formula::number((self.low + i as i64) as f64)).abs();
                    p[axis].clone() * (Formula::number(1.) - distance.min(Formula::number(1.)))
                })
                .fold(Formula::mm(0.), |a, b| a + b)
        });
        point.iter().all(fits).then_some(point)
    }

    fn outline(&self, plan: &mut Sketch, rows: &[&[Value]]) -> Option<PlannedLoop> {
        let width = rows.iter().map(|r| r.len()).max()?;
        if width > 256 || rows.iter().any(|r| r.len() < 3) {
            return None;
        }
        let mut pins = vec![];
        for i in 0..width {
            let points = rows
                .iter()
                .map(|row| {
                    let extra = width - row.len();
                    if i > extra {
                        return row[i - extra].coords();
                    }
                    let start: Point = row[0].coords()?;
                    if i == 0 {
                        return Some(start);
                    }
                    let end: Point = row[1].coords()?;
                    let t = i as f64 / (extra + 1) as f64;
                    Some(std::array::from_fn(|j| {
                        start[j].clone() * (1. - t) + end[j].clone() * t
                    }))
                })
                .collect::<Option<Vec<_>>>()?;
            pins.push(plan.pin(self.select(&points)?));
        }
        Some(PlannedLoop::UnorientedPolygon(pins))
    }
    pub(super) fn polygon(&self, plan: &mut Sketch) -> Option<PlannedLoop> {
        self.outline(
            plan,
            &self.cases.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        )
    }

    pub(super) fn holes(&self) -> Option<Vec<PlannedSketch>> {
        let count = self.cases.iter().map(Vec::len).max()?;
        if count > 64 || self.cases.iter().any(Vec::is_empty) {
            return None;
        }
        let mut holes = vec![];
        for i in 0..count {
            let rows = self
                .cases
                .iter()
                .map(|case| {
                    let hole = case.get(i).unwrap_or(&case[0]);
                    if hole.call() != "polygon" {
                        return None;
                    }
                    hole.arg(0)?.items()
                })
                .collect::<Option<Vec<_>>>()?;
            let mut plan = Sketch::default();
            let outline = self.outline(&mut plan, &rows)?;
            holes.push(plan.finish(outline)?);
        }
        Some(holes)
    }
}
