//! Turns the history of a solid into the objects that a person would have made in FreeCAD

use std::slice;

use feruscad_kernel::{Color, Drawing, Placement, Plane, Solid, V3};

use super::object::{Id, Kind, Object, Objects, Ride, Seams};
use super::ride::Growing;
use super::shape::Shape;
use super::tools::{Removal, Tool, removals};
use super::{FcstdBody, brep};
use crate::StepWriteError;
use crate::history::sketch::{Sketched, TooManyElements};
use crate::history::{Finish, FixedReason, Similarity, Turned};

/// Most faces of a finished surface that other features work on. Open CASCADE compares the faces of
/// both sides with each other, which takes it minutes beyond this
const MOST_FACES: usize = 4000;

/// Why the features of a body cannot be in the file
enum Obstacle {
    /// Only its finished surface can
    Fixed(FixedReason),
    /// Not even that
    Surface(StepWriteError),
}

impl From<TooManyElements> for Obstacle {
    fn from(_: TooManyElements) -> Self {
        Self::Fixed(FixedReason::Outline)
    }
}

/// The features of a body, each of which works on the result of those before it
struct Chain {
    first: Tool,
    rest: Vec<Step>,
}

/// A later feature of a body
enum Step {
    Add(Tool),
    Remove(Removal),
    Dress { edges: Vec<usize>, finish: Finish },
}

/// What became of a body
pub(super) struct Planned {
    /// What the group of the part holds. FreeCAD warns of a Boolean whose parts are not in the
    /// group of the Boolean
    pub(super) members: Vec<Id>,
    /// The object that stands for the whole body
    pub(super) root: Id,
    /// Why surfaces in it have no description
    pub(super) fixed: Vec<FixedReason>,
}

#[derive(Default)]
pub(super) struct Planner {
    pub(super) objects: Objects,
}

impl Planner {
    /// The objects of a body. Where features cannot describe it, it is one finished surface
    pub(super) fn body(&mut self, own: &FcstdBody) -> Result<Planned, StepWriteError> {
        let first = self.objects.len();
        let (root, fixed) = match self.features(own) {
            Ok(planned) => planned,
            Err(Obstacle::Surface(e)) => return Err(e),
            Err(Obstacle::Fixed(why)) => {
                self.objects.truncate(first);
                (self.surface(own.solid)?, vec![why])
            }
        };
        Ok(self.planned(own, first, root, fixed))
    }

    /// Finishes the object that stands for a whole body
    pub(super) fn planned(
        &mut self,
        own: &FcstdBody,
        first: usize,
        root: Id,
        fixed: Vec<FixedReason>,
    ) -> Planned {
        self.objects.name(root, own.name.to_string());
        self.objects.show(root);
        if let Some(color) = own.paint.main() {
            self.paint(root, color);
        }
        let members = self.members(first, root);
        Planned {
            members,
            root,
            fixed,
        }
    }

    /// Standalone Part features need their sources in the same App::Part.
    pub(super) fn members(&self, first: usize, root: Id) -> Vec<Id> {
        match self.objects.get(root).kind {
            // it holds its features itself
            Kind::Body { .. } => vec![root],
            Kind::Mirror { source, .. }
                if matches!(self.objects.get(source).kind, Kind::Body { .. }) =>
            {
                vec![source, root]
            }
            _ => self.objects.from(first).collect(),
        }
    }

    /// FreeCAD shows a body in the color of its last feature
    fn paint(&mut self, root: Id, color: Color) {
        self.objects.paint(root, color);
        if let Kind::Body { children, .. } = &self.objects.get(root).kind {
            for child in children.clone() {
                self.objects.paint(child, color);
            }
        }
    }

    fn features(&mut self, own: &FcstdBody) -> Result<(Id, Vec<FixedReason>), Obstacle> {
        let shape = Shape::of(own.history, Similarity::NONE)
            .map_err(|_| Obstacle::Fixed(FixedReason::OutOfReach))?;
        let root = if let Shape::Fixed { solid, .. } = &shape {
            self.surface(solid).map_err(Obstacle::Surface)?
        } else if let Some(chain) = chain_of(&shape) {
            self.part_design(chain)?
        } else {
            self.tree(&shape)?
        };
        Ok((root, shape.fixed_reasons()))
    }

    /// A drawing on its plane, which `ride` may tie to a pad
    fn sketch(
        &mut self,
        drawing: &Drawing,
        plane: Plane,
        ride: impl FnOnce(V3) -> Option<Ride>,
    ) -> Result<Id, Obstacle> {
        let sketch = Kind::Sketch {
            ellipse: None,
            drawn: Sketched::of(drawing)?,
            rides: ride(plane.origin()),
        };
        Ok(self.objects.add_placed(sketch, Placement::onto(plane)))
    }

    /// A feature that adds something to what is there already
    fn addition(
        &mut self,
        tool: Tool,
        on: Option<Id>,
        base: Option<Growing>,
    ) -> Result<[Id; 2], Obstacle> {
        let corners = tool.corners();
        let ride = |at: V3| base?.ride(&corners, at);
        let (sketch, kind) = match tool {
            Tool::Prism(own) => {
                let sketch = self.sketch(&own.drawing, own.plane, ride)?;
                let length = own.height;
                (
                    sketch,
                    Kind::Pad {
                        sketch,
                        on,
                        length,
                        seams: Seams::Merged,
                    },
                )
            }
            Tool::Turned(own) => {
                let own = upright(&own)?;
                let sketch = self.sketch(&own.drawing, own.plane, ride)?;
                let degrees = own.degrees;
                let revolution = Kind::Revolution {
                    sketch,
                    on,
                    degrees,
                };
                (sketch, revolution)
            }
        };
        Ok([sketch, self.objects.add_hidden(kind)])
    }

    fn removal(
        &mut self,
        removal: Removal,
        on: Id,
        base: Option<Growing>,
    ) -> Result<[Id; 2], Obstacle> {
        let ride = |at: V3| base?.removal_ride(&removal, at);
        let (sketch, kind) = match &removal {
            Removal::Pocket { prism, depth } => {
                let sketch = self.sketch(&prism.drawing, prism.plane, ride)?;
                (
                    sketch,
                    Kind::Pocket {
                        seams: Seams::Merged,
                        sketch,
                        on,
                        depth: *depth,
                    },
                )
            }
            Removal::Groove(own) => {
                let own = upright(own)?;
                let sketch = self.sketch(&own.drawing, own.plane, ride)?;
                let degrees = own.degrees;
                let groove = Kind::Groove {
                    sketch,
                    on,
                    degrees,
                };
                (sketch, groove)
            }
        };
        Ok([sketch, self.objects.add_hidden(kind)])
    }

    /// A body of `PartDesign` with one feature on top of the other
    fn part_design(&mut self, chain: Chain) -> Result<Id, Obstacle> {
        let first = match &chain.first {
            Tool::Prism(own) => Some(own.clone()),
            Tool::Turned(_) => None,
        };
        let [sketch, mut tip] = self.addition(chain.first, None, None)?;
        let base = first.and_then(|own| Growing::of(tip, &own));
        let mut children = vec![sketch, tip];
        for step in chain.rest {
            let made = match step {
                Step::Add(tool) => self.addition(tool, Some(tip), base)?.to_vec(),
                Step::Remove(own) => self.removal(own, tip, base)?.to_vec(),
                Step::Dress { edges, finish } => {
                    let on = tip;
                    let dressed = Kind::Dressed { on, edges, finish };
                    vec![self.objects.add_hidden(dressed)]
                }
            };
            tip = made.last().copied().unwrap_or(tip);
            children.extend(made);
        }
        self.objects.show(tip);
        let origin = self.objects.add_origin();
        Ok(self.objects.add_hidden(Kind::Body {
            origin,
            children,
            tip,
        }))
    }

    /// Ready-made shapes and Booleans of the `Part` workbench, which keep each part of a Boolean
    fn tree(&mut self, shape: &Shape) -> Result<Id, Obstacle> {
        let seams = Seams::between(slice::from_ref(shape));
        let kind = match shape {
            Shape::Primitive(own) => {
                let kind = Kind::Primitive(own.kind);
                return Ok(self.objects.add_placed(kind, own.place));
            }
            Shape::Prism(own) => Kind::Extrusion {
                sketch: self.sketch(&own.drawing, own.plane, |_| None)?,
                length: own.height,
            },
            Shape::Turned(own) => {
                let own = upright(own)?;
                Kind::Turned {
                    sketch: self.sketch(&own.drawing, own.plane, |_| None)?,
                    through: own.axis.through,
                    along: own.axis.direction.vector(),
                    degrees: own.degrees,
                }
            }
            Shape::Cut { base, tools, .. } => {
                let base = self.tree(base)?;
                let ids = self.trees(tools)?;
                let tool = match ids.as_slice() {
                    [only] => *only,
                    _ => self.objects.add_hidden(Kind::Fuse {
                        all: ids,
                        seams: Seams::between(tools),
                    }),
                };
                Kind::Cut { base, tool, seams }
            }
            Shape::Join(all) => Kind::Fuse {
                all: self.trees(all)?,
                seams,
            },
            Shape::Common(all) => return self.common(all, seams),
            Shape::Finished { of, edges, finish } => Kind::Finished {
                of: self.tree(of)?,
                edges: edges.clone(),
                finish: *finish,
            },
            Shape::Fixed { solid, .. } => {
                let surface = brep::surface_of(solid).map_err(Obstacle::Surface)?;
                if surface.face_count > MOST_FACES {
                    return Err(Obstacle::Fixed(FixedReason::ManyFaces));
                }
                Kind::Fixed(surface)
            }
        };
        Ok(self.objects.add_hidden(kind))
    }

    fn trees(&mut self, all: &[Shape]) -> Result<Vec<Id>, Obstacle> {
        all.iter().map(|own| self.tree(own)).collect()
    }

    /// What all of some shapes share. One after the other, because FreeCAD 1.0 gives what the first
    /// shape shares with any of the others when it gets more than two at once
    fn common(&mut self, all: &[Shape], seams: Seams) -> Result<Id, Obstacle> {
        let mut ids = self.trees(all)?.into_iter();
        let first = ids.next().ok_or(Obstacle::Fixed(FixedReason::OutOfReach))?;
        Ok(ids.fold(first, |left, right| {
            let of = [left, right];
            self.objects.add_hidden(Kind::Common { of, seams })
        }))
    }

    /// A finished surface that stands for all of a body, however many faces it has
    fn surface(&mut self, solid: &Solid) -> Result<Id, StepWriteError> {
        let surface = Kind::Fixed(brep::surface_of(solid)?);
        Ok(self.objects.add_hidden(surface))
    }

    /// Puts parts under one name to one place
    pub(super) fn group(&mut self, name: String, place: Placement, children: Vec<Id>) -> Id {
        let origin = self.objects.add_origin();
        self.container(name, place, Kind::Group { origin, children })
    }

    /// Puts parts under one name, where joints can relate them
    pub(super) fn assembly(&mut self, name: String, children: Vec<Id>) -> Id {
        let origin = self.objects.add_origin();
        self.container(name, Placement::STILL, Kind::Assembly { origin, children })
    }

    fn container(&mut self, name: String, place: Placement, kind: Kind) -> Id {
        self.objects.add(Object {
            label: Some(name),
            cache: None,
            expressions: Vec::new(),
            kind,
            place,
            is_shown: true,
            color: None,
        })
    }
}

impl Seams {
    /// What becomes of the seams where these shapes meet
    fn between(shapes: &[Shape]) -> Self {
        if shapes.iter().all(Shape::is_described) {
            Self::Merged
        } else {
            Self::Kept
        }
    }
}

fn upright(own: &Turned) -> Result<Turned, Obstacle> {
    own.upright()
        .map_err(|_| Obstacle::Fixed(FixedReason::OutOfReach))
}

/// The features of a solid that grows from one sketch. None for one that starts from a ready-made
/// shape, or where a part of a Boolean has a history of its own
fn chain_of(shape: &Shape) -> Option<Chain> {
    match shape {
        Shape::Prism(_) | Shape::Turned(_) => Some(Chain {
            first: Tool::of(shape)?,
            rest: Vec::new(),
        }),
        Shape::Cut {
            base,
            tools,
            room,
            depth,
        } => {
            let mut chain = chain_of(base)?;
            let tools: Vec<Tool> = tools.iter().map(Tool::of).collect::<Option<_>>()?;
            let removals = removals(tools, room, *depth).into_iter();
            chain.rest.extend(removals.map(Step::Remove));
            Some(chain)
        }
        Shape::Join(all) => {
            // the order of a union does not matter, so any part of it can come first
            let grown = |(i, own): (usize, &Shape)| chain_of(own).map(|chain| (i, chain));
            let (first, mut chain) = all.iter().enumerate().find_map(grown)?;
            for (i, own) in all.iter().enumerate() {
                if i != first {
                    chain.rest.push(Step::Add(Tool::of(own)?));
                }
            }
            Some(chain)
        }
        Shape::Finished { of, edges, finish } => {
            let mut chain = chain_of(of)?;
            chain.rest.push(Step::Dress {
                edges: edges.clone(),
                finish: *finish,
            });
            Some(chain)
        }
        Shape::Primitive(_) | Shape::Common(_) | Shape::Fixed { .. } => None,
    }
}
