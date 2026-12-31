// SPDX-License-Identifier: Apache-2.0
// Assembly record layouts adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c
// Modified for FerusCAD to emit FreeCAD joint and ground properties in the document XML.
// Upstream codec: cadmpeg-codec-freecad by the cadmpeg contributors.

//! The two XML files of a FreeCAD document: what the objects are, and how they look

use std::collections::HashMap;
use std::fmt::Write;

use feruscad_kernel::{Color, Placement, V3};

use super::brep;
use super::joint::{Connector, FcstdJointType, JointClass};
use super::object::{Coordinate, Depth, Ellipse, Id, Kind, Object, Objects, Ride, Seams};
use crate::PartName;
use crate::history::sketch::{Drawn, Element, Rule, Ruled, SketchAxis, Spot, Subject};
use crate::history::{Finish, Origin, PrimitiveKind};

/// The FreeCAD whose files these are like. Later ones read them as files of this one
const PROGRAM: &str = "1.0R";

/// Which file, by name, has what
pub(super) struct Documents {
    pub(super) document: String,
    pub(super) gui: String,
    /// The surfaces and the lists of rounded edges by the names of their files, in the order in
    /// which the document names them. FreeCAD reads them in one go and would miss any other order
    pub(super) files: Vec<(String, Vec<u8>)>,
}

/// The value of a property, with the type that FreeCAD gives it
enum Value<'a> {
    Bool(bool),
    /// A choice by its number in the list
    Choice(u32),
    Length(f64),
    Distance(f64),
    Angle(f64),
    /// A number with limits
    Number(f64),
    /// A length with limits
    Size(f64),
    Vector(V3),
    Place(Placement),
    Text(&'a str),
    Link(Option<Id>),
    Links(Vec<Id>),
    /// An object with some of its parts
    Parts(Id, Vec<String>),
    /// A shape in a file of its own, or one that FreeCAD builds itself
    Shape(Option<&'a str>),
    /// Numbered edges with a size each, in a file of its own
    Edges(&'a str),
    Geometry(&'a [Drawn], Option<Ellipse>),
    Rules(&'a [Ruled], bool),
    /// A formula for the place of the object
    Ride(Ride),
    Cells(&'a [(String, String)]),
    Variable(f64),
    /// One of the families of joints
    Family(FcstdJointType),
    /// An element of a body, from its assembly down
    Element(Id, &'a Connector),
    Python(JointClass),
    Expressions(&'a [(String, String)]),
}

struct Property<'a> {
    name: &'a str,
    value: Value<'a>,
    /// The group of a property that the type does not have by itself
    added_to: Option<&'static str>,
}

fn with<'a>(name: &'a str, value: Value<'a>) -> Property<'a> {
    Property {
        name,
        value,
        added_to: None,
    }
}

fn added<'a>(group: &'static str, name: &'a str, value: Value<'a>) -> Property<'a> {
    Property {
        name,
        value,
        added_to: Some(group),
    }
}

impl Kind {
    /// The type in FreeCAD, and the name that its objects get
    pub(super) fn names(&self) -> (&'static str, &'static str) {
        match self {
            Self::Sheet(_) => ("Spreadsheet::Sheet", "Parameters"),
            Self::Loft(_) => ("Part::Loft", "Loft"),
            Self::Mirror { .. } => ("Part::Mirroring", "Mirror"),
            Self::Variables(_) => ("App::VarSet", "Parameters"),
            Self::Base(_) => ("PartDesign::Feature", "BaseFeature"),
            Self::Group { .. } => ("App::Part", "Part"),
            Self::Assembly { .. } => ("Assembly::AssemblyObject", "Assembly"),
            Self::JointGroup(_) => ("Assembly::JointGroup", "Joints"),
            Self::Joint(_) => ("App::FeaturePython", "Joint"),
            Self::Ground(_) => ("App::FeaturePython", "GroundedJoint"),
            Self::Body { .. } => ("PartDesign::Body", "Body"),
            Self::Origin(_) => ("App::Origin", "Origin"),
            Self::Datum(own) if own.is_plane() => ("App::Plane", own.role()),
            Self::Datum(own) => ("App::Line", own.role()),
            Self::Sketch { .. } => ("Sketcher::SketchObject", "Sketch"),
            Self::Pad { .. } => ("PartDesign::Pad", "Pad"),
            Self::Pocket { .. } => ("PartDesign::Pocket", "Pocket"),
            Self::Revolution { .. } => ("PartDesign::Revolution", "Revolution"),
            Self::Groove { .. } => ("PartDesign::Groove", "Groove"),
            Self::Dressed { finish, .. } => match finish {
                Finish::Round(_) => ("PartDesign::Fillet", "Fillet"),
                Finish::Chamfer(_) => ("PartDesign::Chamfer", "Chamfer"),
            },
            Self::Primitive(own) => match own {
                PrimitiveKind::Block { .. } => ("Part::Box", "Box"),
                PrimitiveKind::Cylinder { .. } => ("Part::Cylinder", "Cylinder"),
                PrimitiveKind::Cone { .. } => ("Part::Cone", "Cone"),
                PrimitiveKind::Ball { .. } => ("Part::Sphere", "Sphere"),
                PrimitiveKind::Ring { .. } => ("Part::Torus", "Torus"),
            },
            Self::Extrusion { .. } => ("Part::Extrusion", "Extrude"),
            Self::Turned { .. } => ("Part::Revolution", "Revolve"),
            Self::Cut { .. } => ("Part::Cut", "Cut"),
            Self::Fuse { .. } => ("Part::MultiFuse", "Fusion"),
            Self::Common { .. } => ("Part::MultiCommon", "Common"),
            Self::Finished { finish, .. } => match finish {
                Finish::Round(_) => ("Part::Fillet", "Fillet"),
                Finish::Chamfer(_) => ("Part::Chamfer", "Chamfer"),
            },
            Self::Fixed(_) => ("Part::Feature", "Shape"),
        }
    }

    /// The part of FreeCAD that adds properties of its own to this type
    fn extension(&self) -> Option<&'static str> {
        match self {
            Self::Group { .. } | Self::Assembly { .. } | Self::Body { .. } => {
                Some("App::OriginGroupExtension")
            }
            Self::JointGroup(_) => Some("App::GroupExtension"),
            Self::Origin(_) => Some("App::GeoFeatureGroupExtension"),
            Self::Sketch { .. } | Self::Primitive(_) => Some("Part::AttachExtension"),
            Self::Pad { .. }
            | Self::Pocket { .. }
            | Self::Revolution { .. }
            | Self::Groove { .. }
            | Self::Dressed { .. } => Some("App::SuppressibleExtension"),
            Self::Datum(_)
            | Self::Extrusion { .. }
            | Self::Turned { .. }
            | Self::Cut { .. }
            | Self::Fuse { .. }
            | Self::Common { .. }
            | Self::Finished { .. }
            | Self::Base(_)
            | Self::Sheet(_)
            | Self::Loft(_)
            | Self::Mirror { .. }
            | Self::Variables(_)
            | Self::Joint(_)
            | Self::Ground(_)
            | Self::Fixed(_) => None,
        }
    }

    /// Whether FreeCAD shows it as a solid or a surface
    fn has_shape(&self) -> bool {
        !matches!(
            self,
            Self::Sheet(_)
                | Self::Variables(_)
                | Self::Group { .. }
                | Self::Assembly { .. }
                | Self::JointGroup(_)
                | Self::Joint(_)
                | Self::Ground(_)
                | Self::Origin(_)
                | Self::Datum(_)
        )
    }

    /// Whether the type has a place of its own
    fn has_place(&self) -> bool {
        !matches!(
            self,
            Self::Origin(_)
                | Self::Variables(_)
                | Self::Sheet(_)
                | Self::JointGroup(_)
                | Self::Joint(_)
                | Self::Ground(_)
        )
    }

    /// The script behind the object and its look
    fn script(&self) -> Option<JointClass> {
        match self {
            Self::Joint(_) => Some(JointClass::Joint),
            Self::Ground(_) => Some(JointClass::Grounded),
            _ => None,
        }
    }

    fn properties<'a>(&'a self, file: Option<&'a str>) -> Vec<Property<'a>> {
        let profile = |sketch: Id| with("Profile", Value::Parts(sketch, Vec::new()));
        let base = |on: Option<Id>| with("BaseFeature", Value::Link(on));
        let around =
            |sketch: Id| with("ReferenceAxis", Value::Parts(sketch, vec!["V_Axis".into()]));
        // the refined shape has no edge between two faces that are one
        let refine = || with("Refine", Value::Bool(true));
        let merged = |seams: Seams| with("Refine", Value::Bool(seams == Seams::Merged));
        match self {
            Self::Group { origin, children } | Self::Assembly { origin, children } => vec![
                with("Origin", Value::Link(Some(*origin))),
                with("Group", Value::Links(children.clone())),
            ],
            Self::Body {
                origin,
                children,
                tip,
            } => vec![
                with("Origin", Value::Link(Some(*origin))),
                with("Group", Value::Links(children.clone())),
                with("Tip", Value::Link(Some(*tip))),
                // a sketch may have areas that no later feature joins
                with("AllowCompound", Value::Bool(true)),
            ],
            Self::JointGroup(joints) => vec![with("Group", Value::Links(joints.clone()))],
            Self::Joint(own) => {
                let [first, second] = &*own.connectors;
                let (one, two) = ("Joint Connector 1", "Joint Connector 2");
                let angle = own.relation.angle();
                let mut all = vec![
                    added("Joint", "Activated", Value::Bool(true)),
                    added("Joint", "JointType", Value::Family(own.relation.family())),
                    added("Joint", "Distance", Value::Length(own.relation.distance())),
                ];
                all.extend(angle.map(|own| added("Joint", "Angle", Value::Angle(own))));
                // detached frames stay on the faces of the model, whatever number a face gets
                all.extend([
                    added(one, "Detach1", Value::Bool(true)),
                    added(one, "Offset1", Value::Place(Placement::STILL)),
                    added(one, "Placement1", Value::Place(first.place)),
                    added(one, "Reference1", Value::Element(own.assembly, first)),
                    added(two, "Detach2", Value::Bool(true)),
                    added(two, "Offset2", Value::Place(Placement::STILL)),
                    added(two, "Placement2", Value::Place(second.place)),
                    added(two, "Reference2", Value::Element(own.assembly, second)),
                ]);
                all
            }
            Self::Ground(object) => {
                vec![added(
                    "Ground",
                    "ObjectToGround",
                    Value::Link(Some(*object)),
                )]
            }
            Self::Origin(all) => vec![with("OriginFeatures", Value::Links(all.to_vec()))],
            Self::Datum(datum) => vec![with("Role", Value::Text(datum.role()))],
            Self::Sketch {
                drawn,
                rides,
                ellipse,
            } => {
                let mut all = vec![
                    with("Geometry", Value::Geometry(&drawn.elements, *ellipse)),
                    with("Constraints", Value::Rules(&drawn.rules, ellipse.is_some())),
                ];
                all.extend(rides.map(|own| with("ExpressionEngine", Value::Ride(own))));
                all
            }
            Self::Pad {
                sketch,
                on,
                length,
                seams,
            } => vec![
                profile(*sketch),
                base(*on),
                with("Type", Value::Choice(0)),
                with("Length", Value::Length(length.abs())),
                with("Reversed", Value::Bool(*length < 0.0)),
                merged(*seams),
            ],
            Self::Pocket {
                sketch,
                on,
                depth,
                seams,
            } => {
                let (choice, length, is_reversed) = match depth {
                    Depth::Through { .. } => (1, 5.0, false),
                    Depth::OneSided { reversed } => (1, 5.0, *reversed),
                    // a pocket goes against the normal of its sketch by itself
                    Depth::Blind(length) => (0, length.abs(), *length > 0.0),
                };
                vec![
                    profile(*sketch),
                    base(Some(*on)),
                    with("Type", Value::Choice(choice)),
                    with("Length", Value::Length(length)),
                    with("Reversed", Value::Bool(is_reversed)),
                    with(
                        "Midplane",
                        Value::Bool(matches!(depth, Depth::Through { .. })),
                    ),
                    merged(*seams),
                ]
            }
            Self::Revolution {
                sketch,
                on,
                degrees,
            } => vec![
                profile(*sketch),
                base(*on),
                around(*sketch),
                with("Type", Value::Choice(0)),
                with("Angle", Value::Angle(*degrees)),
                refine(),
            ],
            Self::Groove {
                sketch,
                on,
                degrees,
            } => vec![
                profile(*sketch),
                base(Some(*on)),
                around(*sketch),
                with("Type", Value::Choice(0)),
                with("Angle", Value::Angle(*degrees)),
                refine(),
            ],
            Self::Dressed { on, edges, finish } => {
                let names = edges.iter().map(|i| format!("Edge{i}")).collect();
                let mut all = vec![
                    with("Base", Value::Parts(*on, names)),
                    base(Some(*on)),
                    refine(),
                ];
                all.push(match finish {
                    Finish::Round(radius) => with("Radius", Value::Size(*radius)),
                    Finish::Chamfer(size) => with("Size", Value::Size(*size)),
                });
                all
            }
            Self::Primitive(kind) => sizes_of(*kind),
            Self::Extrusion { sketch, length } => vec![
                with("Base", Value::Link(Some(*sketch))),
                // along the normal of the sketch
                with("DirMode", Value::Choice(2)),
                with("LengthFwd", Value::Distance(length.abs())),
                with("Reversed", Value::Bool(*length < 0.0)),
                with("Solid", Value::Bool(true)),
                with("FaceMakerClass", Value::Text("Part::FaceMakerBullseye")),
            ],
            Self::Turned {
                sketch,
                through,
                along,
                degrees,
            } => vec![
                with("Source", Value::Link(Some(*sketch))),
                with("Base", Value::Vector(*through)),
                with("Axis", Value::Vector(*along)),
                with("Angle", Value::Number(*degrees)),
                with("Solid", Value::Bool(true)),
                with("FaceMakerClass", Value::Text("Part::FaceMakerBullseye")),
            ],
            Self::Cut { base, tool, seams } => vec![
                with("Base", Value::Link(Some(*base))),
                with("Tool", Value::Link(Some(*tool))),
                merged(*seams),
            ],
            Self::Fuse { all, seams } => {
                vec![with("Shapes", Value::Links(all.clone())), merged(*seams)]
            }
            Self::Common { of, seams } => {
                vec![with("Shapes", Value::Links(of.to_vec())), merged(*seams)]
            }
            Self::Finished { of, .. } => {
                let mut all = vec![with("Base", Value::Link(Some(*of)))];
                all.extend(file.map(|file| with("Edges", Value::Edges(file))));
                all
            }
            Self::Sheet(cells) => vec![with("cells", Value::Cells(cells))],
            Self::Loft(sections) => vec![
                with("Sections", Value::Links(sections.clone())),
                with("Solid", Value::Bool(true)),
                with("Ruled", Value::Bool(true)),
                with("Closed", Value::Bool(false)),
            ],
            Self::Mirror {
                source,
                base,
                normal,
            } => vec![
                with("Source", Value::Link(Some(*source))),
                with("Base", Value::Vector(*base)),
                with("Normal", Value::Vector(*normal)),
            ],
            Self::Variables(values) => values
                .iter()
                .map(|(name, value)| added("Design", name, Value::Variable(*value)))
                .collect(),
            Self::Base(_) | Self::Fixed(_) => Vec::new(),
        }
    }
}

fn sizes_of(kind: PrimitiveKind) -> Vec<Property<'static>> {
    let length = |name, size| with(name, Value::Length(size));
    match kind {
        PrimitiveKind::Block { size } => vec![
            length("Length", size.x),
            length("Width", size.y),
            length("Height", size.z),
        ],
        PrimitiveKind::Cylinder { radius, height } => vec![
            length("Radius", radius),
            length("Height", height),
            with("Angle", Value::Angle(360.0)),
        ],
        PrimitiveKind::Cone {
            bottom,
            top,
            height,
        } => vec![
            length("Radius1", bottom),
            length("Radius2", top),
            length("Height", height),
            with("Angle", Value::Angle(360.0)),
        ],
        PrimitiveKind::Ball { radius } => vec![
            length("Radius", radius),
            with("Angle1", Value::Angle(-90.0)),
            with("Angle2", Value::Angle(90.0)),
            with("Angle3", Value::Angle(360.0)),
        ],
        PrimitiveKind::Ring { ring, tube } => vec![
            length("Radius1", ring),
            length("Radius2", tube),
            with("Angle1", Value::Angle(-180.0)),
            with("Angle2", Value::Angle(180.0)),
            with("Angle3", Value::Angle(360.0)),
        ],
    }
}

impl Value<'_> {
    fn type_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "App::PropertyBool",
            Self::Choice(_) => "App::PropertyEnumeration",
            Self::Length(_) => "App::PropertyLength",
            Self::Distance(_) => "App::PropertyDistance",
            Self::Angle(_) => "App::PropertyAngle",
            Self::Number(_) => "App::PropertyFloatConstraint",
            Self::Size(_) => "App::PropertyQuantityConstraint",
            Self::Vector(_) => "App::PropertyVector",
            Self::Place(_) => "App::PropertyPlacement",
            Self::Text(_) => "App::PropertyString",
            Self::Link(_) => "App::PropertyLink",
            Self::Links(_) => "App::PropertyLinkList",
            Self::Parts(..) => "App::PropertyLinkSub",
            Self::Shape(_) => "Part::PropertyPartShape",
            Self::Edges(_) => "Part::PropertyFilletEdges",
            Self::Geometry(..) => "Part::PropertyGeometryList",
            Self::Rules(..) => "Sketcher::PropertyConstraintList",
            Self::Cells(_) => "Spreadsheet::PropertySheet",
            Self::Variable(_) => "App::PropertyFloat",
            Self::Family(_) => "App::PropertyEnumeration",
            Self::Element(..) => "App::PropertyXLinkSubHidden",
            Self::Python(_) => "App::PropertyPythonObject",
            Self::Expressions(_) | Self::Ride(_) => "App::PropertyExpressionEngine",
        }
    }

    fn needs(&self) -> Vec<Id> {
        match self {
            Self::Link(Some(id)) | Self::Parts(id, _) => vec![*id],
            Self::Links(all) => all.clone(),
            Self::Ride(own) => vec![own.pad],
            _ => Vec::new(),
        }
    }
}

/// A text as the value of an attribute
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The names of all objects: what each one is, with a number from the second one on
pub(super) struct Names(Vec<String>);

impl Names {
    pub(super) fn of(objects: &Objects) -> Self {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let names = objects.all().map(|(_, own)| {
            let (_, name) = own.kind.names();
            let count = counts.entry(name).or_default();
            *count += 1;
            match *count - 1 {
                0 => name.into(),
                more => format!("{name}{more:03}"),
            }
        });
        Self(names.collect())
    }

    pub(super) fn get(&self, id: Id) -> &str {
        &self.0[id.row()]
    }
}

/// Writes one of the files. Writing to a String never fails, so its results mean nothing
struct Xml<'a> {
    out: String,
    names: &'a Names,
}

impl Xml<'_> {
    fn line(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn property(&mut self, own: &Property) {
        let (name, kind) = (own.name, own.value.type_name());
        let extra = own.added_to.map_or(String::new(), |group| {
            format!(r#" group="{group}" doc="" attr="0" ro="0" hide="0""#)
        });
        let _ = writeln!(
            self.out,
            "<Property name=\"{name}\" type=\"{kind}\"{extra}>"
        );
        self.value(&own.value);
        self.line("</Property>");
    }

    fn value(&mut self, value: &Value) {
        let line = match value {
            Value::Bool(yes) => format!("<Bool value=\"{yes}\"/>"),
            Value::Choice(number) => format!("<Integer value=\"{number}\"/>"),
            Value::Cells(cells) => {
                let mut text = format!(r#"<Cells Count="{}">"#, cells.len());
                for (row, (alias, content)) in cells.iter().enumerate() {
                    let _ = writeln!(
                        text,
                        r#"<Cell address="A{}" content="{}" alias="{}"/>"#,
                        row + 1,
                        escaped(content),
                        escaped(alias)
                    );
                }
                text + "</Cells>"
            }
            Value::Expressions(bindings) => {
                let mut text = format!("<ExpressionEngine count=\"{}\">\n", bindings.len());
                for (path, expr) in *bindings {
                    let _ = writeln!(
                        text,
                        "<Expression path=\".{}\" expression=\"{}\"/>",
                        escaped(path),
                        escaped(expr)
                    );
                }
                text + "</ExpressionEngine>"
            }
            Value::Variable(x)
            | Value::Length(x)
            | Value::Distance(x)
            | Value::Angle(x)
            | Value::Number(x)
            | Value::Size(x) => format!("<Float value=\"{x}\"/>"),
            Value::Vector(V3 { x, y, z }) => {
                format!("<PropertyVector valueX=\"{x}\" valueY=\"{y}\" valueZ=\"{z}\"/>")
            }
            Value::Place(place) => {
                let V3 { x, y, z } = place.map().origin;
                let [a, b, c, w] = quaternion(*place);
                format!(
                    "<PropertyPlacement Px=\"{x}\" Py=\"{y}\" Pz=\"{z}\" \
                     Q0=\"{a}\" Q1=\"{b}\" Q2=\"{c}\" Q3=\"{w}\"/>"
                )
            }
            Value::Text(text) => format!("<String value=\"{}\"/>", escaped(text)),
            Value::Link(id) => {
                let name = id.map_or("", |id| self.names.get(id));
                format!("<Link value=\"{name}\"/>")
            }
            Value::Links(all) => {
                let count = all.len();
                let mut text = format!("<LinkList count=\"{count}\">\n");
                for id in all {
                    let _ = writeln!(text, "<Link value=\"{}\"/>", self.names.get(*id));
                }
                text + "</LinkList>"
            }
            Value::Parts(id, parts) => {
                let (name, count) = (self.names.get(*id), parts.len());
                let mut text = format!("<LinkSub value=\"{name}\" count=\"{count}\">\n");
                for part in parts {
                    let _ = writeln!(text, "<Sub value=\"{part}\"/>");
                }
                text + "</LinkSub>"
            }
            Value::Ride(own) => {
                let (sign, pad) = (if own.is_down { '-' } else { '+' }, self.names.get(own.pad));
                let coordinate = match own.along {
                    Coordinate::X => 'x',
                    Coordinate::Y => 'y',
                    Coordinate::Z => 'z',
                };
                format!(
                    "<ExpressionEngine count=\"1\">\n\
                     <Expression path=\".Placement.Base.{coordinate}\" \
                     expression=\"{} mm {sign} {pad}.Length\"/>\n\
                     </ExpressionEngine>",
                    own.start
                )
            }
            Value::Family(own) => {
                let all = FcstdJointType::ALL;
                let row = *own as usize;
                let mut text = format!(
                    "<Integer value=\"{row}\" CustomEnum=\"true\"/>\n\
                     <CustomEnumList count=\"{}\">\n",
                    all.len()
                );
                for family in all {
                    let _ = writeln!(text, "<Enum value=\"{family}\"/>");
                }
                text + "</CustomEnumList>"
            }
            Value::Element(assembly, connector) => {
                let name = self.names.get(*assembly);
                let sub = connector.sub(|id| self.names.get(id).to_owned());
                // FreeCAD keeps the element and the point on it that the frame snaps to
                format!(
                    "<XLink file=\"\" stamp=\"\" name=\"{name}\" count=\"2\">\n\
                     <Sub value=\"{sub}\"/>\n<Sub value=\"{sub}\"/>\n</XLink>"
                )
            }
            Value::Python(class) => script(class.object()),
            Value::Shape(None) => "<Part/>".into(),
            Value::Shape(Some(file)) => format!("<Part file=\"{file}\"/>"),
            Value::Edges(file) => format!("<FilletEdges file=\"{file}\"/>"),
            Value::Geometry(all, e) => return self.geometry(all, *e),
            Value::Rules(all, e) => return self.rules(all, *e),
        };
        self.line(&line);
    }

    fn geometry(&mut self, all: &[Drawn], ellipse: Option<Ellipse>) {
        if let Some(e) = ellipse {
            self.line(r#"<GeometryList count="3">"#);
            let c = e.center;
            self.element(1,"GeomEllipse",&format!(r#"<Ellipse CenterX="{}" CenterY="{}" CenterZ="0" NormalX="0" NormalY="0" NormalZ="1" MajorRadius="{}" MinorRadius="{}" AngleXU="{}"/>"#,c.x,c.y,e.major,e.minor,e.angle()),0,0);
            let x = if e.vertical {
                feruscad_kernel::v2(0., 1.)
            } else {
                feruscad_kernel::v2(1., 0.)
            };
            let y = feruscad_kernel::v2(-x.y, x.x);
            for (i, d) in [(1, x * e.major), (2, y * e.minor)] {
                let (kind, line) = shown(&Element::Line {
                    from: c + d,
                    to: c - d,
                });
                self.element(i + 1, kind, &line, i, 2);
            }
        } else {
            let _ = writeln!(self.out, "<GeometryList count=\"{}\">", all.len());
            for (i, own) in all.iter().enumerate() {
                let (kind, line) = shown(&own.element);
                self.element(i + 1, kind, &line, 0, u8::from(own.element.is_spline()));
            }
        }
        self.line("</GeometryList>");
    }

    fn element(&mut self, id: usize, kind: &str, line: &str, internal: usize, flags: u8) {
        let construction = u8::from(internal != 0);
        let _ = write!(
            self.out,
            "<Geometry type=\"Part::{kind}\" id=\"{id}\" migrated=\"1\">\n\
             <GeoExtensions count=\"1\">\n\
             <GeoExtension type=\"Sketcher::SketchGeometryExtension\" id=\"{id}\" \
             internalGeometryType=\"{internal}\" geometryModeFlags=\"{flags:032b}\" \
             geometryLayer=\"0\"/>\n\
             </GeoExtensions>\n\
             {line}\n\
             <Construction value=\"{construction}\"/>\n\
             </Geometry>\n"
        );
    }

    fn rules(&mut self, all: &[Ruled], ellipse: bool) {
        let _ = writeln!(
            self.out,
            "<ConstraintList count=\"{}\">",
            all.len() + if ellipse { 2 } else { 0 }
        );
        if ellipse {
            for axis in 1..=2 {
                let _ = writeln!(
                    self.out,
                    r#"<Constrain Name="" Type="15" InternalAlignmentType="{axis}" InternalAlignmentIndex="-1" Value="0" First="{axis}" FirstPos="0" Second="0" SecondPos="0" Third="-2000" ThirdPos="0" LabelDistance="10" LabelPosition="0" IsDriving="1" IsInVirtualSpace="0" IsActive="1"/>"#
                );
            }
        }
        for (row, own) in (1..).zip(all) {
            let Constraint { kind, value, ends } = constraint(own.rule);
            let name = match own.origin {
                Origin::Inferred => format!("inferred_{}_{row}", own.rule.kind()),
                Origin::Authored | Origin::Imported | Origin::Generated => String::new(),
            };
            let [first, second, third] = ends;
            let _ = writeln!(
                self.out,
                "<Constrain Name=\"{name}\" Type=\"{kind}\" Value=\"{value}\" \
                 First=\"{}\" FirstPos=\"{}\" Second=\"{}\" SecondPos=\"{}\" \
                 Third=\"{}\" ThirdPos=\"{}\" LabelDistance=\"10\" LabelPosition=\"0\" \
                 IsDriving=\"1\" IsInVirtualSpace=\"0\" IsActive=\"1\"/>",
                first.0, first.1, second.0, second.1, third.0, third.1
            );
        }
        self.line("</ConstraintList>");
    }
}

/// A scripted object without any state of its own
fn script(class: &str) -> String {
    let module = JointClass::MODULE;
    // the state is the word null in Base64
    format!("<Python value=\"bnVsbA==\" encoded=\"yes\" module=\"{module}\" class=\"{class}\"/>")
}

/// The turn of a placement as x, y, z and w
pub(super) fn quaternion(place: Placement) -> [f64; 4] {
    let map = place.map();
    let (x, y, z) = (map.x, map.y, map.z);
    // twice each of the four numbers squared, of which the largest one is safe to divide by
    let squares = [
        1.0 + x.x - y.y - z.z,
        1.0 - x.x + y.y - z.z,
        1.0 - x.x - y.y + z.z,
        1.0 + x.x + y.y + z.z,
    ];
    let largest = (0..4).fold(
        3,
        |most, i| if squares[i] > squares[most] { i } else { most },
    );
    let row = match largest {
        0 => [squares[0], x.y + y.x, z.x + x.z, y.z - z.y],
        1 => [x.y + y.x, squares[1], y.z + z.y, z.x - x.z],
        2 => [z.x + x.z, y.z + z.y, squares[2], x.y - y.x],
        _ => [y.z - z.y, z.x - x.z, x.y - y.x, squares[3]],
    };
    let long = row.iter().map(|own| own * own).sum::<f64>().sqrt();
    // without a minus in front of a zero
    row.map(|own| own / long + 0.0)
}

/// The type of an element, and the line that says where it is
fn shown(element: &Element) -> (&'static str, String) {
    let normal = "NormalX=\"0\" NormalY=\"0\" NormalZ=\"1\" AngleXU=\"0\"";
    match element {
        Element::Line { from, to } => (
            "GeomLineSegment",
            format!(
                "<LineSegment StartX=\"{}\" StartY=\"{}\" StartZ=\"0\" \
                 EndX=\"{}\" EndY=\"{}\" EndZ=\"0\"/>",
                from.x, from.y, to.x, to.y
            ),
        ),
        Element::Circle { center, radius } => (
            "GeomCircle",
            format!(
                "<Circle CenterX=\"{}\" CenterY=\"{}\" CenterZ=\"0\" {normal} \
                 Radius=\"{radius}\"/>",
                center.x, center.y
            ),
        ),
        Element::Arc {
            center,
            radius,
            from,
            to,
        } => (
            "GeomArcOfCircle",
            format!(
                "<ArcOfCircle CenterX=\"{}\" CenterY=\"{}\" CenterZ=\"0\" {normal} \
                 Radius=\"{radius}\" StartAngle=\"{from}\" EndAngle=\"{to}\"/>",
                center.x, center.y
            ),
        ),
        Element::Spline(own) => {
            let mut text = format!(
                "<BSplineCurve PolesCount=\"{}\" KnotsCount=\"{}\" Degree=\"{}\" \
                 IsPeriodic=\"0\">\n",
                own.poles.len(),
                own.knots.len(),
                own.degree
            );
            for (at, weight) in &own.poles {
                let _ = writeln!(
                    text,
                    "<Pole X=\"{}\" Y=\"{}\" Z=\"0\" Weight=\"{weight}\"/>",
                    at.x, at.y
                );
            }
            for (at, count) in &own.knots {
                let _ = writeln!(text, "<Knot Value=\"{at}\" Mult=\"{count}\"/>");
            }
            ("GeomBSplineCurve", text + "</BSplineCurve>")
        }
    }
}

/// A place in a sketch as FreeCAD numbers it: the element, and which place on it
type End = (i64, u8);

/// Nothing
const NONE: End = (-2000, 0);

/// The x axis, whose start is the origin
const X_AXIS: i64 = -1;

const Y_AXIS: i64 = -2;

/// A rule as FreeCAD writes it
struct Constraint {
    kind: u8,
    value: f64,
    ends: [End; 3],
}

fn end_of((i, spot): (usize, Spot)) -> End {
    let spot = match spot {
        Spot::Start => 1,
        Spot::End => 2,
        Spot::Middle => 3,
    };
    (whole(i).0, spot)
}

/// An element without a certain place on it
fn whole(i: usize) -> End {
    // no sketch has so many elements that this could overflow
    (i64::try_from(i).unwrap_or(i64::MAX), 0)
}

fn place_of(subject: Subject) -> End {
    match subject {
        Subject::Origin => (X_AXIS, 1),
        Subject::On(i, spot) => end_of((i, spot)),
    }
}

fn axis_of(axis: SketchAxis) -> End {
    match axis {
        SketchAxis::X => (X_AXIS, 0),
        SketchAxis::Y => (Y_AXIS, 0),
    }
}

fn constraint(rule: Rule) -> Constraint {
    let made = |kind: u8, value: f64, first: End, second: End, third: End| Constraint {
        kind,
        value,
        ends: [first, second, third],
    };
    match rule {
        Rule::Coincident(a, b) => made(1, 0.0, place_of(a), place_of(b), NONE),
        Rule::Horizontal(i) => made(2, 0.0, whole(i), NONE, NONE),
        Rule::Vertical(i) => made(3, 0.0, whole(i), NONE, NONE),
        Rule::Tangent {
            first,
            second,
            angle,
        } => made(5, angle, end_of(first), end_of(second), NONE),
        Rule::Length(i, long) => made(6, long, whole(i), NONE, NONE),
        Rule::DistanceX(a, b, by) => made(7, by, place_of(a), place_of(b), NONE),
        Rule::DistanceY(a, b, by) => made(8, by, place_of(a), place_of(b), NONE),
        Rule::Angle(i, angle) => made(9, angle, whole(i), NONE, NONE),
        Rule::Radius(i, radius) => made(11, radius, whole(i), NONE, NONE),
        Rule::Equal(a, b) => made(12, 0.0, whole(a), whole(b), NONE),
        Rule::OnAxis(own, axis) => made(13, 0.0, end_of(own), axis_of(axis), NONE),
        Rule::AroundOrigin([a, b]) => made(14, 0.0, end_of(a), end_of(b), (X_AXIS, 1)),
        Rule::AcrossAxis([a, b], axis) => made(14, 0.0, end_of(a), end_of(b), axis_of(axis)),
        Rule::Block(i) => made(17, 0.0, whole(i), NONE, NONE),
        Rule::Diameter(i, size) => made(18, size, whole(i), NONE, NONE),
    }
}

/// The edges of a fillet or chamfer of the `Part` workbench: how many, and the number and both
/// sizes of each one
fn edge_list(edges: &[usize], size: f64) -> Vec<u8> {
    // a solid never has so many edges that this could overflow
    let number = |n: usize| i32::try_from(n).unwrap_or(i32::MAX).to_le_bytes();
    let mut out = number(edges.len()).to_vec();
    for &edge in edges {
        out.extend(number(edge));
        out.extend(size.to_le_bytes());
        out.extend(size.to_le_bytes());
    }
    out
}

fn packed(color: Color) -> u32 {
    // the last part says how much shines through
    u32::from_be_bytes([color.red, color.green, color.blue, 0])
}

impl Documents {
    pub(super) fn of(name: &PartName, objects: &Objects) -> Self {
        let names = Names::of(objects);
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut file_names: HashMap<Id, String> = HashMap::new();
        for (id, own) in objects.all() {
            let (end, bytes) = match &own.kind {
                Kind::Finished { edges, finish, .. } => {
                    let (Finish::Round(size) | Finish::Chamfer(size)) = *finish;
                    ("Edges", edge_list(edges, size))
                }
                Kind::Base(surface) | Kind::Fixed(surface) => {
                    ("Shape.brp", surface.text.clone().into_bytes())
                }
                Kind::Sketch { drawn, .. } => {
                    let text = brep::text_of_sketch(drawn, own.place);
                    ("Shape.brp", text.into_bytes())
                }
                _ => match &own.cache {
                    Some(surface) => ("Shape.brp", surface.text.clone().into_bytes()),
                    None => continue,
                },
            };
            let file = format!("{}.{end}", names.get(id));
            file_names.insert(id, file.clone());
            files.push((file, bytes));
        }
        Self {
            document: document(name, objects, &names, &file_names),
            gui: gui(objects, &names),
            files,
        }
    }
}

fn properties<'a>(
    id: Id,
    own: &'a Object,
    names: &'a Names,
    files: &'a HashMap<Id, String>,
) -> Vec<Property<'a>> {
    let name = names.get(id);
    let file = files.get(&id).map(String::as_str);
    let mut all = own.kind.properties(file);
    // FreeCAD shows one without a label as unnamed
    let label = own.label.as_deref().unwrap_or(name);
    all.push(with("Label", Value::Text(label)));
    if !own.expressions.is_empty() {
        all.push(with(
            "ExpressionEngine",
            Value::Expressions(&own.expressions),
        ));
    }
    if own.kind.has_place() {
        all.push(with("Placement", Value::Place(own.place)));
    }
    if let Kind::Ground(_) = own.kind {
        all.push(added("Ground", "Placement", Value::Place(own.place)));
    }
    all.extend(
        own.kind
            .script()
            .map(|class| with("Proxy", Value::Python(class))),
    );
    if own.kind.has_shape() {
        // FreeCAD builds all others itself
        let surface = file.filter(|_| !matches!(own.kind, Kind::Finished { .. }));
        all.push(with("Shape", Value::Shape(surface)));
    }
    all.push(with("Visibility", Value::Bool(own.is_shown)));
    all
}

fn document(
    name: &PartName,
    objects: &Objects,
    names: &Names,
    files: &HashMap<Id, String>,
) -> String {
    let mut xml = Xml {
        out: String::from("<?xml version='1.0' encoding='utf-8'?>\n"),
        names,
    };
    let _ = writeln!(
        xml.out,
        "<Document SchemaVersion=\"4\" ProgramVersion=\"{PROGRAM}\" FileVersion=\"1\">"
    );
    let name = name.to_string();
    let mut metadata = vec![with("Label", Value::Text(&name))];
    if !objects.comment.is_empty() {
        metadata.push(with("Comment", Value::Text(&objects.comment)));
    }
    let _ = writeln!(
        xml.out,
        r#"<Properties Count="{}" TransientCount="0">"#,
        metadata.len()
    );
    for property in metadata {
        xml.property(&property);
    }
    xml.line("</Properties>");
    let count = objects.len();
    let _ = writeln!(xml.out, "<Objects Count=\"{count}\" Dependencies=\"1\">");
    for (id, own) in objects.all() {
        let all = properties(id, own, names, files);
        let mut needs: Vec<Id> = all.iter().flat_map(|own| own.value.needs()).collect();
        if !own.expressions.is_empty()
            && !matches!(own.kind, Kind::Variables(_) | Kind::Sheet(_))
            && let Some((id, _)) = objects
                .all()
                .next()
                .filter(|(_, o)| matches!(o.kind, Kind::Variables(_) | Kind::Sheet(_)))
        {
            needs.push(id);
        }
        let (name, count) = (names.get(id), needs.len());
        let _ = writeln!(xml.out, "<ObjectDeps Name=\"{name}\" Count=\"{count}\">");
        for need in needs {
            let _ = writeln!(xml.out, "<Dep Name=\"{}\"/>", names.get(need));
        }
        xml.line("</ObjectDeps>");
    }
    for (id, own) in objects.all() {
        let ((kind, _), name, number) = (own.kind.names(), names.get(id), id.row() + 1);
        let _ = writeln!(
            xml.out,
            "<Object type=\"{kind}\" name=\"{name}\" id=\"{number}\" Touched=\"1\"/>"
        );
    }
    xml.line("</Objects>");
    let _ = writeln!(xml.out, "<ObjectData Count=\"{count}\">");
    for (id, own) in objects.all() {
        let name = names.get(id);
        match own.kind.extension() {
            Some(extension) => {
                let short = extension.rsplit("::").next().unwrap_or(extension);
                let _ = write!(
                    xml.out,
                    "<Object name=\"{name}\" Extensions=\"True\">\n\
                     <Extensions Count=\"1\">\n\
                     <Extension type=\"{extension}\" name=\"{short}\"></Extension>\n\
                     </Extensions>\n"
                );
            }
            None => {
                let _ = writeln!(xml.out, "<Object name=\"{name}\">");
            }
        }
        let all = properties(id, own, names, files);
        let _ = writeln!(
            xml.out,
            "<Properties Count=\"{}\" TransientCount=\"0\">",
            all.len()
        );
        all.iter().for_each(|own| xml.property(own));
        xml.line("</Properties>\n</Object>");
    }
    xml.line("</ObjectData>\n</Document>");
    xml.out
}

/// How the objects look
fn gui(objects: &Objects, names: &Names) -> String {
    let mut out =
        String::from("<?xml version='1.0' encoding='utf-8'?>\n<Document SchemaVersion=\"1\">\n");
    let _ = writeln!(out, "<ViewProviderData Count=\"{}\">", objects.len());
    for (id, own) in objects.all() {
        let name = names.get(id);
        let color = own.color.filter(|_| own.kind.has_shape());
        let class = own.kind.script();
        let count = 1 + usize::from(color.is_some()) + usize::from(class.is_some());
        let _ = write!(
            out,
            "<ViewProvider name=\"{name}\" expanded=\"0\">\n\
             <Properties Count=\"{count}\" TransientCount=\"0\">\n"
        );
        if let Some(color) = color {
            let value = packed(color);
            let _ = write!(
                out,
                "<Property name=\"ShapeColor\" type=\"App::PropertyColor\">\n\
                 <PropertyColor value=\"{value}\"/>\n</Property>\n"
            );
        }
        if let Some(class) = class {
            let _ = writeln!(
                out,
                "<Property name=\"Proxy\" type=\"App::PropertyPythonObject\">\n{}\n</Property>",
                script(class.view())
            );
        }
        let shown = own.is_shown;
        let _ = write!(
            out,
            "<Property name=\"Visibility\" type=\"App::PropertyBool\">\n\
             <Bool value=\"{shown}\"/>\n</Property>\n\
             </Properties>\n</ViewProvider>\n"
        );
    }
    out.push_str("</ViewProviderData>\n<Camera settings=\"\"/>\n</Document>\n");
    out
}
