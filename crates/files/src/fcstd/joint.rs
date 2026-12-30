// SPDX-License-Identifier: Apache-2.0
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Sources: crates/cadmpeg-codec-freecad/src/joint.rs and src/native/joint.rs
// Modified for FerusCAD: the records also describe joints to write, a streaming XML reader replaces
// the property records, families are a closed list, and a joint with an unread part is an error
//! Native assembly joints, as FreeCAD stores them in their properties

use std::collections::BTreeMap;
use std::fmt;

use feruscad_kernel::Placement;

use super::object::Id;
use crate::ImportError;
use crate::xml::Element;

/// The families of joints in the order in which FreeCAD numbers them
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names are those of FreeCAD")]
pub enum FcstdJointType {
    Fixed,
    Revolute,
    Cylindrical,
    Slider,
    Ball,
    Distance,
    Parallel,
    Perpendicular,
    Angle,
    RackPinion,
    Screw,
    Gears,
    Belt,
}

impl FcstdJointType {
    pub(super) const ALL: [Self; 13] = [
        Self::Fixed,
        Self::Revolute,
        Self::Cylindrical,
        Self::Slider,
        Self::Ball,
        Self::Distance,
        Self::Parallel,
        Self::Perpendicular,
        Self::Angle,
        Self::RackPinion,
        Self::Screw,
        Self::Gears,
        Self::Belt,
    ];

    /// Its name in FreeCAD
    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "Fixed",
            Self::Revolute => "Revolute",
            Self::Cylindrical => "Cylindrical",
            Self::Slider => "Slider",
            Self::Ball => "Ball",
            Self::Distance => "Distance",
            Self::Parallel => "Parallel",
            Self::Perpendicular => "Perpendicular",
            Self::Angle => "Angle",
            Self::RackPinion => "RackPinion",
            Self::Screw => "Screw",
            Self::Gears => "Gears",
            Self::Belt => "Belt",
        }
    }
}

impl fmt::Display for FcstdJointType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// The scripted object behind a joint
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JointClass {
    Joint,
    Grounded,
}

impl JointClass {
    pub(super) const MODULE: &str = "JointObject";

    pub(super) fn object(self) -> &'static str {
        match self {
            Self::Joint => "Joint",
            Self::Grounded => "GroundedJoint",
        }
    }

    pub(super) fn view(self) -> &'static str {
        match self {
            Self::Joint => "ViewProviderJoint",
            Self::Grounded => "ViewProviderGroundedJoint",
        }
    }
}

/// One side of a joint: the frame that the solver moves, and what it belongs to
#[derive(Clone, Debug)]
pub(super) struct Connector {
    /// The part and the body from the assembly down
    pub(super) path: [Id; 2],
    /// The frame in the coordinates of the body, whose z axis is what the joint relates
    pub(super) place: Placement,
}

/// What a joint relates, with the values of now
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Relation {
    /// Both z axes lie on one line
    Cylindrical,
    /// The planes across the z axes are this far apart along that of the first connector
    Distance(f64),
    /// The z axes have this angle in degrees between them
    Angle(f64),
}

impl Relation {
    pub(super) fn family(self) -> FcstdJointType {
        match self {
            Self::Cylindrical => FcstdJointType::Cylindrical,
            Self::Distance(_) => FcstdJointType::Distance,
            Self::Angle(_) => FcstdJointType::Angle,
        }
    }

    /// FreeCAD 1.0 reads the angle of an angle joint from its distance
    pub(super) fn distance(self) -> f64 {
        match self {
            Self::Cylindrical => 0.0,
            Self::Distance(amount) | Self::Angle(amount) => amount,
        }
    }

    pub(super) fn angle(self) -> Option<f64> {
        match self {
            Self::Angle(degrees) => Some(degrees),
            Self::Cylindrical | Self::Distance(_) => None,
        }
    }
}

/// A joint between two bodies
#[derive(Clone, Debug)]
pub(super) struct Joint {
    pub(super) assembly: Id,
    pub(super) relation: Relation,
    pub(super) connectors: Box<[Connector; 2]>,
}

/// The kind of value that a property of a joint carries
#[derive(Clone, Copy, PartialEq, Eq)]
enum ParameterKind {
    Angle,
    Length,
    Boolean,
}

impl ParameterKind {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "Angle" | "AngleMin" | "AngleMax" => Self::Angle,
            "Distance" | "Distance2" | "LengthMin" | "LengthMax" => Self::Length,
            "EnableAngleMin" | "EnableAngleMax" | "EnableLengthMin" | "EnableLengthMax"
            | "Detach1" | "Detach2" | "Suppressed" | "Activated" => Self::Boolean,
            _ => return None,
        })
    }

    /// The element of the value of a property of type `type_name`, where such a property carries
    /// this kind. A plain number is none of them, as FreeCAD 1.1 drops the formulas of those
    fn tag(self, type_name: &str) -> Option<&'static str> {
        match (self, type_name) {
            (Self::Angle, "App::PropertyAngle") | (Self::Length, "App::PropertyLength") => {
                Some("Float")
            }
            (Self::Boolean, "App::PropertyBool") => Some("Bool"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum JointParameter {
    Scalar(f64),
    Boolean(bool),
}

impl JointParameter {
    fn from_raw(kind: ParameterKind, raw: &str) -> Option<Self> {
        match kind {
            ParameterKind::Angle | ParameterKind::Length => {
                let value = raw.parse::<f64>().ok().filter(|own| own.is_finite())?;
                Some(Self::Scalar(value))
            }
            ParameterKind::Boolean => Some(Self::Boolean(raw == "true")),
        }
    }
}

/// An object with some of its elements
#[derive(Clone, Debug, PartialEq, Eq)]
struct LinkTarget {
    object: String,
    subelements: Vec<String>,
}

#[derive(Clone, Debug)]
struct JointConnectorRecord {
    reference: LinkTarget,
    placement: Placement,
    offset: Placement,
}

#[derive(Clone, Debug)]
enum JointBody {
    Grounded {
        reference: String,
        placement: Placement,
    },
    Pair {
        family: FcstdJointType,
        connectors: Box<[JointConnectorRecord; 2]>,
    },
}

/// One joint or one grounded part out of a document
#[derive(Clone, Debug)]
pub(super) struct JointRecord {
    proxy: [String; 2],
    body: JointBody,
    parameters: BTreeMap<String, JointParameter>,
}

/// Something that a joint has to have is missing or unreadable
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Unread;

impl From<ImportError> for Unread {
    fn from(_: ImportError) -> Self {
        Self
    }
}

#[derive(Debug, Default)]
struct StoredProperty {
    type_name: String,
    /// The tag and the value of each element, in their order
    values: Vec<(String, String)>,
    /// The object of a link, or the module of a scripted object
    target: Option<String>,
    frame: Option<Placement>,
}

/// The properties of one object while the document streams by
#[derive(Debug, Default)]
pub(super) struct StoredJoint(BTreeMap<String, StoredProperty>);

impl StoredJoint {
    /// Keeps what an element says about a property that joints have
    pub(super) fn take(
        &mut self,
        property: &str,
        element: &Element<'_>,
        placement: impl FnOnce(&Element<'_>) -> Option<Placement>,
    ) -> Result<(), Unread> {
        let is_known = ParameterKind::of(property).is_some()
            || matches!(
                property,
                "JointType"
                    | "ObjectToGround"
                    | "Reference1"
                    | "Reference2"
                    | "Placement"
                    | "Placement1"
                    | "Placement2"
                    | "Offset1"
                    | "Offset2"
                    | "Proxy"
            );
        if !is_known {
            return Ok(());
        }
        let text = |name: &str| -> Result<String, Unread> {
            Ok(element.text(name)?.ok_or(Unread)?.into_owned())
        };
        if element.name() == "Property" {
            let stored = StoredProperty {
                type_name: text("type")?,
                ..StoredProperty::default()
            };
            return match self.0.insert(property.to_owned(), stored) {
                None => Ok(()),
                Some(_) => Err(Unread),
            };
        }
        let stored = self.0.get_mut(property).ok_or(Unread)?;
        match element.name() {
            "PropertyPlacement" => stored.frame = Some(placement(element).ok_or(Unread)?),
            "XLink" => stored.target = Some(text("name")?),
            "Python" => {
                stored.target = Some(text("module")?);
                stored.values.push(("Python".into(), text("class")?));
            }
            "CustomEnumList" => {}
            tag => stored.values.push((tag.to_owned(), text("value")?)),
        }
        Ok(())
    }

    fn typed(&self, name: &str, types: &[&str]) -> Result<&StoredProperty, Unread> {
        let own = self.0.get(name).ok_or(Unread)?;
        if types.contains(&own.type_name.as_str()) {
            Ok(own)
        } else {
            Err(Unread)
        }
    }

    fn frame(&self, name: &str) -> Result<Placement, Unread> {
        let own = self.typed(name, &["App::PropertyPlacement"])?;
        own.frame.ok_or(Unread)
    }

    fn connector(&self, side: usize) -> Result<JointConnectorRecord, Unread> {
        let own = self.typed(
            &format!("Reference{side}"),
            &["App::PropertyXLinkSub", "App::PropertyXLinkSubHidden"],
        )?;
        Ok(JointConnectorRecord {
            reference: LinkTarget {
                object: own.target.clone().ok_or(Unread)?,
                subelements: own.values.iter().map(|(_, sub)| sub.clone()).collect(),
            },
            placement: self.frame(&format!("Placement{side}"))?,
            offset: self.frame(&format!("Offset{side}"))?,
        })
    }

    fn family(&self) -> Result<FcstdJointType, Unread> {
        let own = self.typed("JointType", &["App::PropertyEnumeration"])?;
        let [(tag, selected), labels @ ..] = own.values.as_slice() else {
            return Err(Unread);
        };
        let is_list = labels.len() == FcstdJointType::ALL.len()
            && labels
                .iter()
                .zip(FcstdJointType::ALL)
                .all(|((tag, label), family)| tag == "Enum" && label == family.label());
        if tag != "Integer" || !is_list {
            return Err(Unread);
        }
        let row: usize = selected.parse().map_err(|_| Unread)?;
        FcstdJointType::ALL.get(row).copied().ok_or(Unread)
    }

    /// The joint that the properties describe, once all of them are there
    pub(super) fn record(&self) -> Result<JointRecord, Unread> {
        let body = match (
            self.0.contains_key("ObjectToGround"),
            self.0.contains_key("JointType"),
        ) {
            (true, false) => {
                let own = self.typed(
                    "ObjectToGround",
                    &["App::PropertyLink", "App::PropertyLinkGlobal"],
                )?;
                let [(_, reference)] = own.values.as_slice() else {
                    return Err(Unread);
                };
                JointBody::Grounded {
                    reference: reference.clone(),
                    placement: self.frame("Placement")?,
                }
            }
            (false, true) => JointBody::Pair {
                family: self.family()?,
                connectors: Box::new([self.connector(1)?, self.connector(2)?]),
            },
            (true, true) | (false, false) => return Err(Unread),
        };
        let mut parameters = BTreeMap::new();
        for (name, own) in &self.0 {
            let Some(kind) = ParameterKind::of(name) else {
                continue;
            };
            let [(tag, raw)] = own.values.as_slice() else {
                return Err(Unread);
            };
            if kind.tag(&own.type_name) != Some(tag) {
                return Err(Unread);
            }
            let value = JointParameter::from_raw(kind, raw).ok_or(Unread)?;
            parameters.insert(name.clone(), value);
        }
        let proxy = self.typed("Proxy", &["App::PropertyPythonObject"])?;
        let class = proxy.values.first().map(|(_, class)| class.clone());
        Ok(JointRecord {
            proxy: [proxy.target.clone().ok_or(Unread)?, class.ok_or(Unread)?],
            body,
            parameters,
        })
    }
}

/// Whether two places are the same but for the rounding of a quaternion
pub(super) fn is_near(a: Placement, b: Placement) -> bool {
    let (a, b) = (a.map(), b.map());
    let long = a.origin.len().max(1.0);
    (a.x - b.x).len() < 1e-9
        && (a.y - b.y).len() < 1e-9
        && (a.z - b.z).len() < 1e-9
        && (a.origin - b.origin).len() < 1e-9 * long
}

impl JointRecord {
    fn is_of(&self, class: JointClass) -> bool {
        self.proxy == [JointClass::MODULE, class.object()]
    }

    fn scalar(&self, name: &str) -> Option<f64> {
        match self.parameters.get(name) {
            Some(JointParameter::Scalar(value)) => Some(*value),
            _ => None,
        }
    }

    fn is_on(&self, name: &str) -> bool {
        self.parameters.get(name) == Some(&JointParameter::Boolean(true))
    }

    fn is_suppressed(&self) -> bool {
        self.parameters.contains_key("Suppressed") || !self.is_on("Activated")
    }

    /// Whether it grounds this object at this place
    pub(super) fn grounds(&self, object: &str, place: Placement) -> bool {
        self.is_of(JointClass::Grounded)
            && self.parameters.is_empty()
            && matches!(
                &self.body,
                JointBody::Grounded { reference, placement }
                    if reference == object && is_near(*placement, place)
            )
    }

    /// Whether it is this active joint, with frames that stay where they were put
    pub(super) fn is(&self, joint: &Joint, name_of: impl Fn(Id) -> String) -> bool {
        let JointBody::Pair { family, connectors } = &self.body else {
            return false;
        };
        let is_side = |(own, wanted): (&JointConnectorRecord, &Connector)| {
            let sub = wanted.sub(&name_of);
            own.reference.object == name_of(joint.assembly)
                && own.reference.subelements == [sub.clone(), sub]
                && is_near(own.placement, wanted.place)
                && is_near(own.offset, Placement::STILL)
        };
        self.is_of(JointClass::Joint)
            && *family == joint.relation.family()
            && !self.is_suppressed()
            && self.is_on("Detach1")
            && self.is_on("Detach2")
            && self.scalar("Distance") == Some(joint.relation.distance())
            && self.scalar("Angle") == joint.relation.angle()
            && connectors.iter().zip(&*joint.connectors).all(is_side)
    }
}

impl Connector {
    /// What the assembly calls its element. The dot at its end stands for the whole body, as only
    /// FreeCAD can number the faces that its own features make
    pub(super) fn sub(&self, name_of: impl Fn(Id) -> String) -> String {
        let [part, body] = self.path.map(name_of);
        format!("{part}.{body}.")
    }
}
