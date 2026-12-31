//! Editable sketch rule records

use super::{FormulaText, Name, PlannedRule, Read, Written};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum RuleText {
    At {
        point: Name,
        x: FormulaText,
        y: FormulaText,
    },
    Coordinates {
        point: Name,
        x: FormulaText,
        y: FormulaText,
    },
    Horizontal {
        a: Name,
        b: Name,
    },
    Vertical {
        a: Name,
        b: Name,
    },
    Distance {
        a: Name,
        b: Name,
        length: FormulaText,
    },
    OnLine {
        point: Name,
        a: Name,
        b: Name,
    },
    EqualLength {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
    },
    Angle {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
        angle: FormulaText,
    },
    DistanceX {
        a: Name,
        b: Name,
        offset: FormulaText,
    },
    DistanceY {
        a: Name,
        b: Name,
        offset: FormulaText,
    },
    Parallel {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
    },
    Perpendicular {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
    },
    Midpoint {
        point: Name,
        a: Name,
        b: Name,
    },
    Symmetric {
        a: Name,
        b: Name,
        axis_a: Name,
        axis_b: Name,
    },
    PointOnCircle {
        point: Name,
        center: Name,
        radius: FormulaText,
    },
    TangentLineCircle {
        a: Name,
        b: Name,
        center: Name,
        radius: FormulaText,
    },
}

impl RuleText {
    pub(super) fn of(own: &PlannedRule) -> Written<Self> {
        Ok(match own {
            PlannedRule::At { point, x, y } => Self::At {
                point: point.into(),
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
            PlannedRule::Coordinates { point, x, y } => Self::Coordinates {
                point: point.into(),
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
            PlannedRule::Horizontal { a, b } => Self::Horizontal {
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::Vertical { a, b } => Self::Vertical {
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::Distance { a, b, length } => Self::Distance {
                a: a.into(),
                b: b.into(),
                length: FormulaText::of(length)?,
            },
            PlannedRule::OnLine { point, a, b } => Self::OnLine {
                point: point.into(),
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::EqualLength { a, b, c, d } => Self::EqualLength {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
            },
            PlannedRule::DistanceX { a, b, offset } => Self::DistanceX {
                a: a.into(),
                b: b.into(),
                offset: FormulaText::of(offset)?,
            },
            PlannedRule::DistanceY { a, b, offset } => Self::DistanceY {
                a: a.into(),
                b: b.into(),
                offset: FormulaText::of(offset)?,
            },
            PlannedRule::Parallel { a, b, c, d } => Self::Parallel {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
            },
            PlannedRule::Perpendicular { a, b, c, d } => Self::Perpendicular {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
            },
            PlannedRule::Midpoint { point, a, b } => Self::Midpoint {
                point: point.into(),
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::Symmetric {
                a,
                b,
                axis_a,
                axis_b,
            } => Self::Symmetric {
                a: a.into(),
                b: b.into(),
                axis_a: axis_a.into(),
                axis_b: axis_b.into(),
            },
            PlannedRule::PointOnCircle {
                point,
                center,
                radius,
            } => Self::PointOnCircle {
                point: point.into(),
                center: center.into(),
                radius: FormulaText::of(radius)?,
            },
            PlannedRule::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => Self::TangentLineCircle {
                a: a.into(),
                b: b.into(),
                center: center.into(),
                radius: FormulaText::of(radius)?,
            },
            PlannedRule::Angle { a, b, c, d, angle } => Self::Angle {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
                angle: FormulaText::of(angle)?,
            },
        })
    }

    pub(super) fn rule(self) -> Read<PlannedRule> {
        Ok(match self {
            Self::At { point, x, y } => PlannedRule::At {
                point: point.0,
                x: x.formula()?,
                y: y.formula()?,
            },
            Self::Coordinates { point, x, y } => PlannedRule::Coordinates {
                point: point.0,
                x: x.formula()?,
                y: y.formula()?,
            },
            Self::Horizontal { a, b } => PlannedRule::Horizontal { a: a.0, b: b.0 },
            Self::Vertical { a, b } => PlannedRule::Vertical { a: a.0, b: b.0 },
            Self::Distance { a, b, length } => PlannedRule::Distance {
                a: a.0,
                b: b.0,
                length: length.formula()?,
            },
            Self::OnLine { point, a, b } => PlannedRule::OnLine {
                point: point.0,
                a: a.0,
                b: b.0,
            },
            Self::EqualLength { a, b, c, d } => PlannedRule::EqualLength {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
            },
            Self::DistanceX { a, b, offset } => PlannedRule::DistanceX {
                a: a.0,
                b: b.0,
                offset: offset.formula()?,
            },
            Self::DistanceY { a, b, offset } => PlannedRule::DistanceY {
                a: a.0,
                b: b.0,
                offset: offset.formula()?,
            },
            Self::Parallel { a, b, c, d } => PlannedRule::Parallel {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
            },
            Self::Perpendicular { a, b, c, d } => PlannedRule::Perpendicular {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
            },
            Self::Midpoint { point, a, b } => PlannedRule::Midpoint {
                point: point.0,
                a: a.0,
                b: b.0,
            },
            Self::Symmetric {
                a,
                b,
                axis_a,
                axis_b,
            } => PlannedRule::Symmetric {
                a: a.0,
                b: b.0,
                axis_a: axis_a.0,
                axis_b: axis_b.0,
            },
            Self::PointOnCircle {
                point,
                center,
                radius,
            } => PlannedRule::PointOnCircle {
                point: point.0,
                center: center.0,
                radius: radius.formula()?,
            },
            Self::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => PlannedRule::TangentLineCircle {
                a: a.0,
                b: b.0,
                center: center.0,
                radius: radius.formula()?,
            },
            Self::Angle { a, b, c, d, angle } => PlannedRule::Angle {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
                angle: angle.formula()?,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Project, ProjectParts, Sources, open_project_bytes, save_project_bytes};
    use feruscad_files::parametric::*;
    use feruscad_kernel::v2;

    fn key(name: &str) -> Key {
        name.parse().unwrap()
    }

    #[test]
    fn slot_constraints_survive_save_reopen_and_edit() {
        use PlannedRule::*;
        let points = [
            ("a", 0., 0.),
            ("b", 8., 0.),
            ("c", 8., 3.),
            ("d", 0., 3.),
            ("m", 4., 0.),
            ("n", 4., 3.),
        ]
        .map(|(name, x, y)| PlannedPoint {
            name: key(name),
            near: v2(x, y),
        });
        let radius = || Formula::of(&key("radius"));
        let rules = vec![
            At {
                point: key("a"),
                x: Formula::mm(0.),
                y: Formula::mm(0.),
            },
            DistanceX {
                a: key("a"),
                b: key("b"),
                offset: Formula::of(&key("width")),
            },
            DistanceY {
                a: key("a"),
                b: key("b"),
                offset: Formula::mm(0.),
            },
            Parallel {
                a: key("a"),
                b: key("b"),
                c: key("c"),
                d: key("d"),
            },
            Perpendicular {
                a: key("a"),
                b: key("b"),
                c: key("a"),
                d: key("d"),
            },
            Midpoint {
                point: key("m"),
                a: key("a"),
                b: key("b"),
            },
            Midpoint {
                point: key("n"),
                a: key("c"),
                b: key("d"),
            },
            Symmetric {
                a: key("a"),
                b: key("b"),
                axis_a: key("m"),
                axis_b: key("n"),
            },
            PointOnCircle {
                point: key("a"),
                center: key("d"),
                radius: radius(),
            },
            TangentLineCircle {
                a: key("a"),
                b: key("b"),
                center: key("d"),
                radius: radius(),
            },
        ];
        let outline = PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec());
        let sketch = PlannedSketch::new(points.to_vec(), rules, outline, vec![]).unwrap();
        let first = FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch,
                height: Formula::mm(2.),
                origin: StepOrigin::Authored,
            },
        };
        let model = ParametricModel::new(
            key("slot"),
            ModelParts {
                parameters: Parameters::new(vec![
                    (key("width"), Formula::mm(8.)),
                    (key("radius"), Formula::mm(3.)),
                ])
                .unwrap(),
                parts: vec![PlannedPart::single(key("plate"), first, vec![])],
                ..Default::default()
            },
        )
        .unwrap();
        let project = Project::new(ProjectParts {
            sources: Sources::new(
                "main.fcad".parse().unwrap(),
                [("main.fcad".parse().unwrap(), b"// slot".to_vec())],
            )
            .unwrap(),
            model,
            imports: Default::default(),
            metadata: Default::default(),
        })
        .unwrap();
        let reopen = |project: &Project| {
            let saved = save_project_bytes(project).unwrap();
            let back = open_project_bytes(&saved.bytes).unwrap();
            assert!(back.report.is_clean());
            assert_eq!(back.project.model().parts(), project.model().parts());
            back.project
        };
        let back = reopen(&project);
        let edited = back
            .model()
            .with_parameter(&key("width"), Formula::mm(10.))
            .unwrap()
            .with_parameter(&key("radius"), Formula::mm(4.))
            .unwrap();
        let again = reopen(&back.with_model(edited, Default::default()).unwrap());
        let rebuilt = again.model().rebuild().unwrap();
        assert!((rebuilt.parts()[0].volume() - 80.).abs() < 1e-6);
    }
}
