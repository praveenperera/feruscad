//! Free-form solids, repairs and feature edits against the kernel, and what an edit rebuilds.
mod freeform_topo;
use feruscad_files::parametric::freeform_topo::{
    Closing, FeatureChange, FeaturePick, FeatureQuery, FeatureRule, FixedTriangles, ImplicitGraph,
    ImplicitGraphError, ImplicitNode, NodeId, Surface,
};
use feruscad_files::parametric::surface_detail::PlannedHeightMap;
use feruscad_files::parametric::terms::{
    Cells, Measure, Planned, Point, Positive, Seed, Term, Translate,
};
use feruscad_files::parametric::*;
use feruscad_kernel as k;
use freeform_topo::{Case, cases, key, mm, model, verify};
use std::collections::BTreeSet;
use std::sync::Arc;

fn single(first: PlannedSolid, edit: Option<PlannedSolidEdit>) -> PlannedPart {
    let edits = edit.map(|e| (key("edit"), e));
    PlannedPart::from_steps(
        key("part"),
        key("stock"),
        first,
        edits.into_iter().collect(),
    )
}
fn checked(part: PlannedPart, driver: Option<Formula>) -> Result<ParametricModel, ModelError> {
    let drivers = driver.into_iter().map(|f| (key("size"), f)).collect();
    let own = ModelParts {
        parameters: Parameters::new(drivers).unwrap(),
        parts: vec![part],
        ..Default::default()
    };
    ParametricModel::new(key("design"), own)
}
fn case(name: &str) -> Case {
    cases().into_iter().find(|case| case.name == name).unwrap()
}
fn cell() -> Cells<Planned> {
    Cells(freeform_topo::sampling(mm(1.), None))
}

#[test]
fn each_edit_matches_the_kernel_and_only_rebuilds_its_part() {
    let m = model();
    let initial = m.rebuild().unwrap();
    for (i, case) in cases().iter().enumerate() {
        let name = key(case.name);
        let before = verify(&initial.parts()[i], case.values[0]);
        let driver = (case.driver)(case.values[1]);
        let edited = m.with_parameter(&name, driver).unwrap();
        let (built, report) = edited.rebuild_from(&initial).unwrap();
        assert_eq!(report.rebuilt_parts, std::slice::from_ref(&name));
        assert_eq!(report.reused_parts.len(), cases().len() - 1);
        let after = verify(&built.parts()[i], case.values[1]);
        // a hole that only moves leaves the volume as it was
        assert_eq!(
            (before - after).abs() < 1e-6,
            case.name == "shift",
            "{name}"
        );
    }
}

/// Puts a parameter of its own in the place of each number. A leaf that it returns as it is would keep
/// the driver of its case, which the test then finds
struct Numbered(usize);

impl Translate<Planned, Planned> for Numbered {
    type Error = std::convert::Infallible;
    fn size(&mut self, _: Measure, _: &'static str, _: Formula) -> Result<Formula, Self::Error> {
        self.0 += 1;
        Ok(Formula::of(&key(&format!("p{}", self.0))))
    }
    fn plane(&mut self, _: PlannedPlane) -> Result<PlannedPlane, Self::Error> {
        let offset = self.size(Measure::Length, "", mm(0.))?;
        Ok(PlannedPlane::xy_offset(offset))
    }
    fn area(&mut self, own: PlannedArea) -> Result<PlannedArea, Self::Error> {
        let on = self.plane(own.on)?;
        let drawing = self.outline(own.drawing)?;
        Ok(PlannedArea { on, drawing })
    }
    fn outline(&mut self, _: PlannedDrawing) -> Result<PlannedDrawing, Self::Error> {
        let radius = self.size(Measure::Positive, "", mm(0.))?;
        Ok(freeform_topo::circle(radius).into())
    }
    fn way(&mut self, _: PlannedDirection) -> Result<PlannedDirection, Self::Error> {
        let mut size = || self.size(Measure::Number, "", mm(0.));
        Ok(PlannedDirection::Vector([size()?, size()?, size()?]))
    }
    fn motion(&mut self, _: PlannedTransform) -> Result<PlannedTransform, Self::Error> {
        let mut size = || self.size(Measure::Length, "", mm(0.));
        Ok(PlannedTransform::Translate([size()?, size()?, size()?]))
    }
    fn stock(&mut self, _: Operand) -> Result<Operand, Self::Error> {
        let radius = self.size(Measure::Positive, "", mm(0.))?;
        let center = [0.; 3].map(mm);
        Ok(Operand::Shape(PlannedShape::Sphere { center, radius }))
    }
    fn seed(&mut self, seed: Arc<k::Solid>) -> Result<Arc<k::Solid>, Self::Error> {
        Ok(seed)
    }
    fn sampling(&mut self, _: PlannedSampling) -> Result<PlannedSampling, Self::Error> {
        let size = self.size(Measure::Positive, "", mm(0.))?;
        Ok(freeform_topo::sampling(size, None))
    }
    fn inner(&mut self, own: Box<PlannedSolid>) -> Result<Box<PlannedSolid>, Self::Error> {
        own.translate("", self)
    }
    fn recipe(&mut self, own: Box<SolidRecipe>) -> Result<Box<SolidRecipe>, Self::Error> {
        let then = own.then.into_iter().map(|(name, edit)| {
            let edit = edit.translate("", &mut *self)?;
            Ok((name, edit))
        });
        let then = then.collect::<Result<_, _>>()?;
        Ok(Box::new(SolidRecipe {
            name: own.name,
            first: own.first.translate("", self)?,
            then,
        }))
    }
    fn face(&mut self, own: k::FaceName) -> Result<k::FaceName, Self::Error> {
        Ok(own)
    }
    fn edges(
        &mut self,
        own: Vec<PlannedEdgeFilter>,
    ) -> Result<Vec<PlannedEdgeFilter>, Self::Error> {
        Ok(own)
    }
    fn rest(&mut self, own: Support) -> Result<Support, Self::Error> {
        Ok(own)
    }
    fn head(&mut self, own: PlannedDrillHead) -> Result<PlannedDrillHead, Self::Error> {
        Ok(own)
    }
    fn layout(&mut self, own: PatternLayout) -> Result<PatternLayout, Self::Error> {
        Ok(own)
    }
    fn heights(&mut self, own: PlannedHeightMap) -> Result<PlannedHeightMap, Self::Error> {
        Ok(own)
    }
    fn named(&mut self, own: Key) -> Result<Key, Self::Error> {
        Ok(own)
    }
}

#[test]
fn no_number_of_a_recipe_escapes_the_parameters() {
    for Case {
        name, first, edit, ..
    } in cases()
    {
        let mut all = Numbered(0);
        let Ok(first) = first.translate("", &mut all);
        let edit = edit.map(|edit| {
            let Ok(edit) = edit.translate("", &mut all);
            edit
        });
        let expected: BTreeSet<_> = (1..=all.0).map(|n| key(&format!("p{n}"))).collect();
        assert!(!expected.is_empty());
        assert_eq!(single(first, edit).parameters(), expected, "{name}");
    }
}

#[test]
fn a_renamed_parameter_is_followed_into_every_recipe() {
    let m = model();
    for part in m.parts() {
        assert_eq!(part.parameters(), BTreeSet::from([part.name.clone()]));
        let renamed = m.with_parameter_renamed(&part.name, &key("other")).unwrap();
        let own = renamed.parts().iter().find(|p| p.name == part.name);
        assert_eq!(own.unwrap().parameters(), BTreeSet::from([key("other")]));
    }
}

#[test]
fn finished_faces_are_disclosed_and_kept() {
    let m = model();
    for part in m.parts() {
        let id = m.feature_id(&part.name, &part.name, &key("stock")).unwrap();
        let losses: Vec<_> = m
            .transfers()
            .into_iter()
            .filter(|t| t.of == ItemId::Feature(id))
            .map(|t| (t.what, t.outcome, t.origin))
            .collect();
        let is_fixed = ["import", "scan"].contains(&part.name.as_str());
        let expected = if is_fixed { 4 } else { 0 };
        assert_eq!(losses.len(), expected, "{}", part.name);
        assert!(losses.iter().all(|t| t.2 == Origin::Imported));
        if is_fixed {
            assert_eq!(losses[0].0, IntentKind::Features);
            assert_eq!(losses[0].1, Outcome::Fixed);
        }
    }
    let part = m.parts().iter().find(|p| p.name == key("import")).unwrap();
    let all: Vec<_> = part.imported_solids().collect();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].0, all[0].1), (&key("import"), &key("stock")));
}

#[test]
fn a_name_from_a_file_is_not_taken_twice() {
    let seed = k::block(k::v3(9., 9., 9.), k::BoxPosition::Corner(k::ORIGIN)).unwrap();
    let solid = Seed(Arc::new(seed.named("stock").unwrap()));
    let part = single(SolidOp::Imported { solid }, None);
    let why = checked(part, None).unwrap_err();
    assert_eq!(why, ModelError::Twice { name: key("stock") });
}

#[test]
fn a_chosen_feature_that_is_gone_is_an_error() {
    let Case { first, .. } = case("shift");
    let resize = |radius: f64, pick| SolidEdit::Feature {
        query: FeatureQuery {
            rules: vec![FeatureRule::Radius {
                radius: Positive(mm(radius)),
            }],
        },
        pick,
        change: FeatureChange::Resize {
            radius: Positive(mm(2.)),
        },
    };
    let built = |radius, pick| {
        let part = single(first.clone(), Some(resize(radius, pick)));
        checked(part, None).unwrap().rebuild()
    };
    let three = FeaturePick::Listed { index: 1, count: 3 };
    let why = built(1.5, three).unwrap_err().to_string();
    assert!(why.contains("2 features fit"), "{why}");
    assert!(built(1.5, FeaturePick::Only {}).is_err());
    assert!(built(7., FeaturePick::Listed { index: 0, count: 2 }).is_err());
    let past = FeaturePick::Listed { index: 2, count: 2 };
    let part = single(first.clone(), Some(resize(1.5, past)));
    assert!(matches!(
        checked(part, None),
        Err(ModelError::InvalidShape { .. })
    ));
}

#[test]
fn broken_recipes_are_errors_before_a_build() {
    use ImplicitGraphError::{Empty, Forward};
    let node = |a, b| ImplicitNode::<Planned>::Join {
        a: NodeId(a),
        b: NodeId(b),
    };
    let ball = || ImplicitNode::Sphere {
        radius: Positive(mm(2.)),
    };
    assert_eq!(ImplicitGraph::<Planned>::new(vec![]), Err(Empty));
    assert_eq!(ImplicitGraph::new(vec![node(0, 0)]), Err(Forward(0)));
    assert_eq!(
        ImplicitGraph::new(vec![ball(), node(0, 1)]),
        Err(Forward(1))
    );

    let point = || Point([mm(0.), mm(0.), mm(0.)]);
    let uneven = SolidOp::Surface {
        surface: Surface::Through {
            rows: vec![vec![point(), point()], vec![point()]],
            closed_rows: false,
            closed_columns: false,
        },
        closing: Closing::Filled {},
    };
    let nothing = SolidOp::RepairedTriangles {
        triangles: FixedTriangles::new([]),
        sampling: cell(),
        leave_out_thin: false,
    };
    for body in [uneven, nothing] {
        let why = checked(single(body, None), None).unwrap_err();
        assert!(matches!(why, ModelError::InvalidShape { .. }), "{why}");
    }
    let m = model();
    for (name, wrong) in [
        ("twist", mm(3.)),
        ("bar", Formula::mm(0.)),
        ("grain", Formula::mm(-1.)),
        ("stretch", Formula::degrees(3.)),
    ] {
        assert!(m.with_parameter(&key(name), wrong).is_err(), "{name}");
    }
}
