//! Writes a solid that the source makes from worms, plain shapes, motions and combinations

use eyre::{Result, WrapErr, bail};
use feruscad_files::parametric::{
    Boolean, FirstFeature, FirstWork, Key, ModelParts, Operand, Origin, ParametricModel,
    PlannedBody, PlannedPart, PlannedSolid, PlannedSolidEdit, PlannedTransform, PlannedWorm,
    RebuiltBody, SolidEdit, SolidOp, SolidRecipe, StepOrigin, WormMember,
};
use feruscad_kernel::Solid;

use super::super::recipe::Source;
use super::grow::{Chain, Fit, Grown, Milestone, Motion};
use super::place::{Driven, Extent, Extents, Frame, is_same_turn};
use super::worm::Place;
use super::{Translated, Translation, Unsupported, contract, preflight, with_through_drills};
use crate::Outcome;

/// A plain body of the source, built again on its own
struct Stock {
    plan: PlannedBody,
    built: RebuiltBody,
}

/// A solid of the source with the parts that steps of the file can make
enum Node<'a> {
    Stock(Box<Stock>),
    Worm(Key, &'a PlannedWorm, Place),
    Moved(&'a Key, Box<Self>, &'a PlannedTransform),
    Combined(Box<Self>, Boolean, Vec<Self>),
}

/// Reads the solids of a body, each with a name of its own
struct Reader<'a> {
    model: &'a ParametricModel,
    /// How many solids have a name so far
    count: usize,
}

impl<'a> Reader<'a> {
    fn fresh(&mut self, name: &Key) -> Result<Key> {
        self.count += 1;
        Ok(match self.count {
            1 => name.clone(),
            count => format!("{name}_{count}").parse()?,
        })
    }

    fn recipe(&mut self, own: &'a SolidRecipe) -> Result<Node<'a>> {
        let mut node = self.solid(&own.name, &own.first)?;
        for (name, edit) in &own.then {
            node = edited(name, node, edit)?;
        }
        Ok(node)
    }

    fn solid(&mut self, name: &'a Key, own: &'a PlannedSolid) -> Result<Node<'a>> {
        Ok(match own {
            SolidOp::Stock { solid } => Node::Stock(Box::new(self.stock(name, &solid.0)?)),
            SolidOp::Steps { recipe } => self.recipe(&recipe.0)?,
            SolidOp::Worm { spec, member } => {
                let place = match member {
                    WormMember::Worm => Place::Upright,
                    WormMember::MeshedWorm => Place::Meshed,
                    WormMember::Wheel => {
                        bail!(Unsupported("the wheel of a worm is unsupported".into()))
                    }
                };
                Node::Worm(self.fresh(name)?, spec, place)
            }
            SolidOp::Edited { base, edit } => edited(name, self.solid(name, &base.0)?, edit)?,
            SolidOp::Boolean { base, op, tools } => {
                let base = Box::new(self.solid(name, &base.0)?);
                let tools = tools.iter().map(|own| self.solid(name, &own.0));
                Node::Combined(base, *op, tools.collect::<Result<_>>()?)
            }
            _ => bail!(Unsupported("a solid operation is unsupported".into())),
        })
    }

    /// A plain body in the form in which the other parts of a model are written
    fn stock(&mut self, name: &Key, own: &Operand) -> Result<Stock> {
        let name = self.fresh(name)?;
        let work = |work| PlannedBody {
            name: name.clone(),
            first: FirstFeature {
                name: name.clone(),
                work,
            },
            then: Vec::new(),
        };
        let source = match own.clone() {
            Operand::Construction(plan) => *plan,
            Operand::Shape(shape) => work(FirstWork::Shape(shape)),
            Operand::Mechanical(own) => work(FirstWork::Mechanical(own)),
            Operand::Prism { on, sketch, height } => work(FirstWork::Pad {
                on,
                sketch,
                height,
                origin: StepOrigin::Authored,
            }),
        };
        let parts = ModelParts {
            parameters: self.model.parameters().clone(),
            parts: vec![PlannedPart::from_body(name.clone(), source.clone())],
            ..ModelParts::default()
        };
        let alone = ParametricModel::new(name.clone(), parts)?;
        let rebuilt = alone
            .rebuild()
            .wrap_err_with(|| format!("{name} alone makes no body"))?;
        let Some((plan, built)) = rebuilt.extrusions(&name) else {
            bail!("{name} is no single body");
        };
        let plan = with_through_drills(&plan, &source).into_owned();
        preflight(&alone, &plan, &built).map_err(|(_, why)| why)?;
        Ok(Stock {
            plan,
            built: built.into_owned(),
        })
    }
}

fn edited<'a>(name: &'a Key, base: Node<'a>, edit: &'a PlannedSolidEdit) -> Result<Node<'a>> {
    match edit {
        SolidEdit::Move { by } => Ok(Node::Moved(name, Box::new(base), &by.0)),
        _ => bail!(Unsupported(format!(
            "the change {name} of a solid is unsupported"
        ))),
    }
}

/// A body of worms, plain shapes, motions and combinations as a recipe, with the solid that it has to
/// give in the end
pub(in super::super) fn translate(
    model: &ParametricModel,
    source: &SolidRecipe,
    solid: &Solid,
) -> Result<Translated> {
    let node = Reader { model, count: 0 }.recipe(source)?;
    let mut work = Translation::new(model, contract::required(model))?;
    let mut grown = work.solid(&node, Frame::default())?;
    work.put_up(&mut grown)?;
    work.milestones.push(Milestone {
        after: work.recipe.item_count(),
        body: grown.body(),
        stage: 0,
        solid: solid.clone(),
        fit: grown.fit(),
    });
    Ok(Translated {
        recipe: work.recipe,
        milestones: work.milestones,
        assumptions: work.assumptions,
    })
}

/// The steps that the source states itself
const AUTHORED: Source = Source {
    origin: Origin::Authored,
    stage: 0,
};

impl<'a> Translation<'a> {
    /// Writes a solid in the frame of the body that needs it
    fn solid(&mut self, node: &'a Node<'a>, beside: Frame) -> Result<Grown> {
        match node {
            Node::Stock(own) => {
                self.promised.extend(contract::facts(self.model, &own.plan));
                self.keep_promises()?;
                let chain = Chain {
                    plan: &own.plan,
                    built: &own.built,
                    prefix: 0,
                    stage: Some(0),
                };
                self.grow(&chain, beside)
            }
            Node::Worm(name, spec, place) => {
                self.recipe.next_steps_are(AUTHORED);
                self.worm(name, spec, *place, beside)
                    .wrap_err_with(|| name.to_string())
            }
            Node::Moved(name, base, motions) => self.carried_solid(name, base, motions, beside),
            Node::Combined(base, op, tools) => {
                let mut grown = self.solid(base, beside)?;
                for tool in tools {
                    let mut tool = self.solid(tool, grown.frame().clone())?;
                    self.recipe.next_steps_are(AUTHORED);
                    if !is_same_turn(grown.frame().turn, tool.frame().turn) {
                        self.put_up(&mut grown)?;
                        self.put_up(&mut tool)?;
                    }
                    self.recipe.combine(grown.body(), tool.body(), *op)?;
                    grown = alike(grown, tool.fit());
                }
                Ok(grown)
            }
        }
    }

    /// Writes a solid and moves it. What follows sizes is in the places of all sketches before it, and
    /// each other motion is a step of its own
    fn carried_solid(
        &mut self,
        name: &Key,
        base: &'a Node<'a>,
        by: &'a PlannedTransform,
        beside: Frame,
    ) -> Result<Grown> {
        let Frame {
            driven: mut left,
            turn,
        } = beside;
        let mut motions = Vec::new();
        self.flat(by, &mut motions)?;
        let mut moving: Vec<(&Motion<'a>, Driven)> = Vec::new();
        for motion in motions.iter().rev() {
            let before = self.before(&left, motion)?;
            moving.push((motion, std::mem::replace(&mut left, before)));
        }
        let mut grown = self.solid(base, Frame { driven: left, turn })?;
        self.recipe.next_steps_are(AUTHORED);
        for (motion, driven) in moving.into_iter().rev() {
            match motion {
                Motion::Fixed(by) => {
                    self.put_up(&mut grown)?;
                    self.recipe.motion(grown.body(), *by)?;
                }
                Motion::Shift(_) => self.noted_motion(
                    name,
                    "translation_in_sketch_positions",
                    "The translation follows parameters, so the sketches before it are drawn at its end",
                ),
                Motion::Spin(..) => self.noted_motion(
                    name,
                    "rotation_in_sketch_positions",
                    "The rotation follows parameters, so the sketches before it are drawn turned",
                ),
            }
            let turn = grown.frame().turn;
            grown = placed(&grown, Frame { driven, turn });
        }
        Ok(grown)
    }

    fn noted_motion(&mut self, name: &Key, reason: &'static str, detail: &str) {
        let own = super::super::evidence(
            name.as_str(),
            "motion",
            crate::Origin::Inferred,
            Outcome::Translated,
            reason,
        );
        self.assumptions.push(own.detail(detail));
    }
}

/// The same body in another frame, for solids that no later sketch lies on
fn placed(own: &Grown, frame: Frame) -> Grown {
    let nowhere = Extents::of(Extent([None, None, None]));
    let moved = Grown::new(own.body(), frame, Vec::new(), nowhere, Vec::new());
    alike(moved, own.fit())
}

/// The body with a fit no closer than another one
fn alike(own: Grown, other: Fit) -> Grown {
    match other {
        Fit::Exact => own,
        Fit::Within(mm) => own.within(mm),
    }
}
