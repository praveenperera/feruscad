//! Immutable definitions share geometry across instance placements

use super::{
    Definitions, Index, Kind, Layout, Numbers, Records, Refusal, Run, Schema, Solid, Tag, Tags,
    Transmission, part_header, whole,
};
use crate::parasolid::{
    Fault, Name, Vector,
    geometry::{dot, numbers},
};
use std::{collections::HashMap, rc::Rc};

/// A proper rotation followed by a translation in meters
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    rows: [Vector; 3],
    offset: Vector,
}

impl Transform {
    /// No movement
    pub const IDENTITY: Self = Self {
        rows: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        offset: [0.; 3],
    };

    /// Takes matrix rows, rejecting reflections, scaling and shear
    pub fn new(rows: [Vector; 3], offset: Vector) -> Result<Self, Fault> {
        numbers(offset)?;
        let [a, b, c] = rows;
        let cross = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let rigid = rows.iter().enumerate().all(|(i, &x)| {
            rows.iter()
                .enumerate()
                .all(|(j, &y)| (dot(x, y) - f64::from(i == j)).abs() <= 1e-9)
        });
        if !rigid || dot(cross, c) <= 0. {
            return Err(Fault::Placement);
        }
        Ok(Self { rows, offset })
    }

    fn write(&self, out: &mut Records, id: u32, own: Index, instance: Index) {
        let flags =
            u32::from(self.offset != [0.; 3]) | (u32::from(self.rows != Self::IDENTITY.rows) << 1);
        out.start(Kind::Transform, own)
            .int(id)
            .pointer(instance)
            .none(2);
        for row in self.rows {
            out.vector(row);
        }
        out.vector(self.offset).real(1.).int(flags).vector([0.; 3]);
    }
}

/// A reusable body or group. Cloning a part preserves its identity
#[derive(Clone, Debug)]
pub struct Part(Rc<Definition>);

#[derive(Clone, Debug)]
struct Definition {
    name: Option<Name>,
    kind: Content,
}

#[derive(Clone, Debug)]
enum Content {
    Body(Solid),
    Assembly(Vec<Instance>),
}

/// A part placed relative to its containing assembly
#[derive(Clone, Debug)]
pub struct Instance {
    /// Shared definition
    pub part: Part,
    /// Local placement
    pub transform: Transform,
    /// Its own name, where it has another one than its definition
    pub name: Option<Name>,
}

impl Part {
    pub(crate) fn is_assembly(&self) -> bool {
        matches!(self.0.kind, Content::Assembly(_))
    }

    /// A body in its own coordinates
    pub fn body(solid: Solid) -> Self {
        Self(Rc::new(Definition {
            name: None,
            kind: Content::Body(solid),
        }))
    }

    /// A nonempty assembly of previously constructed definitions
    pub fn assembly(children: Vec<Instance>) -> Result<Self, Refusal> {
        if children.is_empty() {
            return Err(Refusal::Empty);
        }
        Ok(Self(Rc::new(Definition {
            name: None,
            kind: Content::Assembly(children),
        })))
    }

    /// A new definition with a name
    #[must_use]
    pub fn named(mut self, name: Name) -> Self {
        Rc::make_mut(&mut self.0).name = Some(name);
        self
    }

    fn key(&self) -> *const Definition {
        Rc::as_ptr(&self.0)
    }
}

enum Plan<'a> {
    Body(Box<Layout<'a>>),
    Group {
        children: &'a [Instance],
        instances: Run,
        transforms: Run,
        /// The names of the group and of its instances
        tags: Tags<'a>,
    },
}

impl<'a> Plan<'a> {
    fn new(part: &'a Part, own: Run, numbers: &mut Numbers) -> Self {
        let name = part.0.name.as_ref();
        match &part.0.kind {
            Content::Body(s) => Self::Body(Box::new(Layout::new(s, name, own, numbers))),
            Content::Assembly(children) => {
                let instances = numbers.run(children.len());
                let names = children.iter().enumerate();
                let names =
                    names.filter_map(|(i, c)| Some((instances.at(i), Tag::Name(c.name.as_ref()?))));
                let own_name = name.map(|n| (own.head(), Tag::Name(n)));
                Self::Group {
                    children,
                    instances,
                    transforms: numbers.run(children.len()),
                    tags: Tags::new(own_name.into_iter().chain(names).collect(), numbers),
                }
            }
        }
    }

    fn tags(&self) -> &Tags<'a> {
        match self {
            Self::Body(body) => &body.tags,
            Self::Group { tags, .. } => tags,
        }
    }
}

struct Links {
    next: Index,
    previous: Index,
}

impl Transmission {
    /// Lays out a hierarchy once for both encodings, unverified by a licensed Parasolid kernel
    pub fn from_part(root: &Part, schema: Schema) -> Result<Self, Refusal> {
        let mut numbers = Numbers(1);
        let mut definitions = vec![root];
        let mut by_key = HashMap::from([(root.key(), 0)]);
        let mut plans = Vec::new();
        // discovery order fixes record numbers independent of pointer values
        while plans.len() < definitions.len() {
            let part = definitions[plans.len()];
            if let Content::Assembly(children) = &part.0.kind {
                for child in children {
                    by_key.entry(child.part.key()).or_insert_with(|| {
                        definitions.push(&child.part);
                        definitions.len() - 1
                    });
                }
            }
            let own = numbers.run(1);
            plans.push((own, Plan::new(part, own, &mut numbers)));
        }
        let kinds = Definitions::new(plans.iter().map(|(_, p)| p.tags()), &mut numbers);
        if schema == Schema::V12006 && kinds.has_wide_names() {
            return Err(Refusal::WideName);
        }
        Index::new(numbers.0).ok_or(Refusal::TooLarge)?;
        let mut heads = vec![Index::NONE; plans.len()];
        let mut links = HashMap::<Index, Links>::new();
        // the references to a part can span several parent assemblies
        for (_, plan) in plans.iter().rev() {
            if let Plan::Group {
                children,
                instances,
                ..
            } = plan
            {
                for (i, child) in children.iter().enumerate().rev() {
                    let at = instances.at(i);
                    let next = std::mem::replace(&mut heads[by_key[&child.part.key()]], at);
                    if let Some(link) = links.get_mut(&next) {
                        link.previous = at;
                    }
                    links.insert(
                        at,
                        Links {
                            next,
                            previous: Index::NONE,
                        },
                    );
                }
            }
        }
        let mut out = Records::default();
        for ((own, plan), head) in plans.iter().zip(heads) {
            match plan {
                Plan::Body(body) => body.write(&mut out, head, &kinds),
                Plan::Group {
                    children,
                    instances,
                    transforms,
                    tags,
                } => {
                    let count = whole(children.len());
                    out.start(Kind::Assembly, own.head());
                    part_header(&mut out, own.head(), 2 * count, head, tags, 5);
                    out.byte(1).pointer(instances.head());
                    for (i, child) in children.iter().enumerate() {
                        let id = whole(i) + 1;
                        let instance = instances.at(i);
                        let link = &links[&instance];
                        let part = plans[by_key[&child.part.key()]].0.head();
                        out.start(Kind::Instance, instance)
                            .int(id)
                            .pointer(tags.of(instance))
                            .byte(1)
                            .pointer(part)
                            .pointer(transforms.at(i))
                            .pointer(own.head())
                            .pointer(instances.next(i))
                            .pointer(instances.previous(i))
                            .pointer(link.next)
                            .pointer(link.previous);
                        child
                            .transform
                            .write(&mut out, count + id, transforms.at(i), instance);
                    }
                    tags.write(&mut out, own.head(), 2 * count, &kinds);
                }
            }
        }
        kinds.write(&mut out, schema);
        Ok(Self {
            records: out,
            schema,
        })
    }
}
