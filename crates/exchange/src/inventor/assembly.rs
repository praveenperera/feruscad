// SPDX-License-Identifier: Apache-2.0
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Modified for FerusCAD: writes the records that `cadmpeg-codec-inventor` reads in
// `assembly/constraints.rs`, `assembly/segment_records.rs` and `compact_matrix.rs`, from a
// `ParametricModel` with its own parameters, faces and names

//! An Inventor assembly with its parts, whose constraints come from the parametric model
//!
//! Every output is untested in Autodesk Inventor

use super::{
    InventorExport, InventorExportError, NATIVE_STATUS,
    bytes::{Reader, Writer},
    class, display,
    document::Container,
    export_inventor,
    links::{Links, Target, Use},
    lower::Sizes,
    origin,
    package::{self, Draft, Identity, Kind},
    parameters::{Expression, Operator, ParameterId, Parameters},
    records::{Amount, Arena, CM, Drawn, LIST, Records, Ref, record_head, refs},
};
use crate::relationships::{
    Anchor, AssemblyExport, AssemblyExportError, AssemblyPart, Candidate, Pair, ReadAssembly,
    RelationshipAccount, RelationshipError, Sense, UnsupportedReason, candidates,
    without_assembly_refusals,
};
use crate::{Origin, Outcome, Transfer};
use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::{HistoryMode, Key, Rebuilt};
use feruscad_kernel::{Placement, Plane, V3};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

type Error = AssemblyExportError<InventorExportError>;

/// What no offline check can show
const NATIVE_CHECKS: &[&str] = &[
    "Inventor opens the assembly, resolves every part by name and document ID, and asks for no repair",
    "Inventor accepts the assembly without AmApp, AmBRx, AmBREP, AmRx and Notebook segments",
    "Inventor accepts the seven assembly classes whose revision and bases in the type table are unmeasured",
    "the browser shows every component, constraint and origin item under a root with only a common head",
    "each constraint resolves its geometry copy, which has part coordinates and no persistent face key",
    "each constraint moves its component after a drag or a rebuild, and only a grounded one stands still",
    "the sign of an offset and the side of an undirected angle match the saved place",
    "an axis constraint keeps the direction of both axes, because its record doesn't store one",
    "an edit of an assembly parameter changes the constraint that reads it",
];

fn encoding(error: eyre::Report) -> Error {
    Error::Encoding(format!("{error:#}"))
}

/// Write every placed part and one assembly document with native constraints and parameters
///
/// A component transform is numeric. A placement formula is a reported loss in AllowFixed
/// and is refused in Strict mode.
/// Strict mode also refuses a part that loses history and a mate without a native constraint. AllowFixed
/// leaves such a mate out, grounds a component that no other mate places, and reports both
///
/// Coincident and distance mates become Mate or Flush, a concentric mate becomes a Mate of two axes,
/// and an angle mate becomes an undirected Angle. The parts and the assembly have separate copies of
/// the shared parameters. 0 native Autodesk Inventor runs
pub fn export_inventor_assembly(
    rebuilt: &Rebuilt,
    mode: HistoryMode,
) -> Result<AssemblyExport<InventorExport>, Error> {
    let model = rebuilt.model();
    let name = model.name().as_str();
    let mut used = Vec::new();
    for placed in rebuilt.placed() {
        if !used.contains(&placed.part) {
            used.push(placed.part);
        }
    }
    distinct(used.iter().map(|part| &rebuilt.parts()[*part].name)).map_err(encoding)?;
    distinct(rebuilt.placed().iter().map(|placed| &placed.name)).map_err(encoding)?;
    let mut parts = Vec::with_capacity(used.len());
    for part in &used {
        let part = rebuilt.parts()[*part].name.clone();
        crate::relationships::check_part_name(&part).map_err(encoding)?;
        let export = export_inventor(rebuilt, &part, mode);
        let mut export = export.map_err(|source| Error::Part {
            part: part.clone(),
            source,
        })?;
        without_assembly_refusals(&mut export.transfers);
        parts.push(AssemblyPart {
            file_name: format!("{part}.ipt"),
            part,
            export,
        });
    }

    let mut sizes = Sizes::new(model.parameters());
    let mut mates = Vec::new();
    let mut refused = crate::relationships::placement_losses(rebuilt);
    for candidate in candidates(rebuilt) {
        let checked = candidate.and_then(|own| {
            if let Some(formula) = own.formula() {
                let mut alone = Sizes::new(model.parameters());
                let found = alone.size("value", formula, |term| term);
                found.map_err(|why| {
                    own.unsupported(UnsupportedReason::Formula, format!("{why:#}"))
                })?;
            }
            Ok(own)
        });
        match checked {
            Ok(own) => mates.push(own),
            Err(why) => refused.push(why),
        }
    }
    crate::relationships::retain_anchored(rebuilt, &mut mates, |m| m.planned, &mut refused);
    if mode == HistoryMode::Strict && !refused.is_empty() {
        return Err(Error::StrictRelationshipsRefused(refused));
    }
    let mut constraints = Vec::with_capacity(mates.len());
    for mate in &mates {
        constraints.push(Constraint::new(mate, &mut sizes).map_err(encoding)?);
    }
    let functioning = mates.iter().zip(&constraints).map(|(mate, constraint)| {
        let expression = constraint
            .fit
            .size()
            .map(|ParameterId(at)| text(&sizes.own.list()[at].equation, &sizes.own));
        Ok(mate.functioning(constraint.name.to_owned(), expression, false))
    });
    let names: Vec<_> = rebuilt
        .placed()
        .iter()
        .map(|own| own.name.to_string())
        .collect();
    let account = RelationshipAccount::new(
        rebuilt,
        &names,
        functioning.chain(refused.into_iter().map(Err)),
        Anchor::Grounded,
    );
    let grounded: BTreeSet<_> = account.fixed().iter().map(|own| &own.occurrence).collect();
    let components: Vec<_> = rebuilt
        .placed()
        .iter()
        .map(|own| Component {
            name: own.name.as_str(),
            target: used
                .iter()
                .position(|part| *part == own.part)
                .expect("every placed part has a file"),
            place: own.place,
            is_grounded: grounded.contains(&own.name),
        })
        .collect();
    let formulas = model.parameters().formulas().iter();
    let assembly = Assembly {
        name,
        parameters: &sizes.own,
        reserved: formulas.map(|(key, _)| key.to_string()).collect(),
        components: &components,
        constraints: &constraints,
    };
    let targets: Result<Vec<_>> = parts
        .iter()
        .map(|own| {
            Ok(Target {
                path: own.file_name.clone(),
                identity: identity(&own.export.bytes)?,
            })
        })
        .collect();
    let bytes = targets.and_then(|targets| assembly.write(targets));
    let bytes = bytes.map_err(encoding)?;
    let files: Vec<_> = parts
        .iter()
        .map(|own| (own.file_name.as_str(), own.export.bytes.as_slice()))
        .collect();
    account.check(&read_inventor_assembly(&bytes, &files)?)?;

    let kept = model.parameters().formulas().iter();
    let kept = kept
        .filter(|(key, _)| sizes.translated(key).is_some())
        .map(|(key, _)| key.clone());
    let mut transfers = AssemblyExport::<InventorExport>::evidence(rebuilt, &account, kept);
    let gap = |item: &str, property, reason, text: &str| {
        Transfer {
            origin: Origin::Generated,
            ..Transfer::imported(item, property, Outcome::Missing, reason)
        }
        .detail(text)
    };
    for mate in account.mates().filter_map(|item| item.mate()) {
        transfers.push(gap(mate.mate.as_str(), "constraint_face", "no_persistent_face_key",
            "Inventor constraints store numeric face geometry without a persistent face key and may not follow topology-changing part edits"));
    }
    transfers.push(gap(
        "document",
        "segments",
        "assembly_segments_unmeasured",
        "AmApp, AmBRx, AmBREP, AmRx and Notebook segments are missing, and the browser root is bare",
    ));
    transfers.push(gap(
        "document",
        "types",
        "assembly_classes_unmeasured",
        "Seven assembly classes have revision 0 and no bases in the type table",
    ));
    Ok(AssemblyExport {
        file_name: format!("{name}.iam"),
        bytes,
        parts,
        relationships: account,
        transfers,
        native_validation: NATIVE_STATUS,
        native_checks: NATIVE_CHECKS,
    })
}

/// Read the components, constraints and parameters of an assembly from [`export_inventor_assembly`]
///
/// `parts` has each referenced file by its name. Fails for a record that is cut, changed or missing,
/// for a part with another document ID, and for geometry that doesn't satisfy its constraint
pub fn read_inventor_assembly(
    bytes: &[u8],
    parts: &[(&str, &[u8])],
) -> Result<ReadAssembly, RelationshipError> {
    super::read::relationships::read(bytes, parts)
}

/// Windows and the browser don't tell names apart by their case
fn distinct<'a>(names: impl Iterator<Item = &'a Key>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for name in names {
        ensure!(
            seen.insert(name.as_str().to_ascii_lowercase()),
            "two names differ only in the case of {name}"
        );
    }
    ensure!(!seen.is_empty(), "the assembly has no part");
    Ok(())
}

/// What a part file calls itself
pub(super) fn identity(part: &[u8]) -> Result<Identity> {
    let part = Container::read(part)?;
    let id = |path: &str, skip: usize| {
        let stream = part.stream(path).ok_or_eyre("missing document identity")?;
        let mut r = Reader::new(stream);
        r.take(skip)?;
        r.id()
    };
    Ok(Identity {
        document: id("/RSeStorage/V1/RSeDb", 0)?,
        revision: id("/RSeStorage/RSeDbRevisionInfo", 8)?,
    })
}

/// A number without the noise that the change of unit leaves behind
pub(super) fn number(value: f64) -> String {
    let rounded = (value * 1e9).round() / 1e9;
    format!("{}", if rounded == 0. { 0. } else { rounded })
}

/// The sign between both sides of an equation
pub(super) fn sign(operator: Operator) -> &'static str {
    match operator {
        Operator::Plus => "+",
        Operator::Minus => "-",
        Operator::Times => "*",
        Operator::Over => "/",
    }
}

/// An equation as the parameter dialog shows it
fn text(expression: &Expression, names: &Parameters) -> String {
    match expression {
        Expression::Length(mm) => format!("{} mm", number(*mm)),
        Expression::Degrees(degrees) => format!("{} deg", number(*degrees)),
        Expression::Number(value) => format!("{} ul", number(*value)),
        Expression::Parameter(ParameterId(at)) => names.list()[*at].name.clone(),
        Expression::Pair(operator, sides) => {
            let [a, b] = sides.each_ref().map(|side| text(side, names));
            format!("{a} {} {b}", sign(*operator))
        }
        Expression::Negative(inner) => format!("-{}", text(inner, names)),
        Expression::Group(inner) => format!("({})", text(inner, names)),
    }
}

/// A placed part file
struct Component<'a> {
    name: &'a str,
    /// The file, by its place in the list of links
    target: usize,
    place: Placement,
    is_grounded: bool,
}

/// How two faces lie to each other, the one that stays first. An offset says how far the second lies
/// from the first in the direction that the first looks in, and none is zero
enum Fit {
    /// Two flat faces look against each other
    Mate([Plane; 2], Option<ParameterId>),
    /// Two flat faces look the same way
    Flush([Plane; 2], Option<ParameterId>),
    /// Two round faces have one axis
    Axes([feruscad_kernel::Axis; 2]),
    /// The directions that two flat faces look in are this far apart
    Angle([Plane; 2], ParameterId),
}

impl Fit {
    fn size(&self) -> Option<ParameterId> {
        match self {
            Self::Mate(_, size) | Self::Flush(_, size) => *size,
            Self::Axes(_) => None,
            Self::Angle(_, size) => Some(*size),
        }
    }

    fn kind(&self) -> u8 {
        match self {
            // axes are mated like faces
            Self::Mate(..) | Self::Axes(_) => 1,
            Self::Flush(..) => 2,
            Self::Angle(..) => 3,
        }
    }
}

/// A constraint between two components
struct Constraint<'a> {
    name: &'a str,
    components: [usize; 2],
    fit: Fit,
}

impl<'a> Constraint<'a> {
    fn new(mate: &Candidate<'a>, sizes: &mut Sizes<'_>) -> Result<Self> {
        let name = mate.planned.name.as_str();
        let mut size = |what: &str| -> Result<ParameterId> {
            let formula = mate.formula().ok_or_eyre("the mate has no value")?;
            sizes.size(&format!("{name}_{what}"), formula, |term| term)
        };
        let planar = |planes, size| match mate.sense {
            Sense::Opposed => Fit::Mate(planes, size),
            Sense::Aligned => Fit::Flush(planes, size),
        };
        let fit = match mate.pair {
            Pair::Coincident(planes) => planar(planes, None),
            Pair::Distance(planes, _) => planar(planes, Some(size("offset")?)),
            Pair::Angle(planes, _) => Fit::Angle(planes, size("angle")?),
            Pair::Concentric(axes) => Fit::Axes(axes),
        };
        Ok(Self {
            name,
            components: mate.components,
            fit,
        })
    }
}

struct Assembly<'a> {
    name: &'a str,
    parameters: &'a Parameters,
    /// Names that a parameter without a name can't take
    reserved: Vec<String>,
    components: &'a [Component<'a>],
    constraints: &'a [Constraint<'a>],
}

/// Number that design, graphics and links share for one component
const fn ordinal(index: usize) -> u32 {
    index as u32 + 1
}

/// The records of one placed component
struct Placed {
    occurrence: Ref,
    state: Ref,
    context: Ref,
}

impl Assembly<'_> {
    fn write(&self, targets: Vec<Target>) -> Result<Vec<u8>> {
        let uses = self.components.iter().enumerate();
        let uses = uses.map(|(index, used)| Use {
            name: used.name.into(),
            target: used.target,
            id: ordinal(index),
        });
        let links = Links {
            uses: uses.collect(),
            targets,
        };
        let design = self.design();
        let graphics = self.graphics();
        let identity = self.identity(&links, [&design, &graphics]);
        let draft = |name, kind, token, drawn| Draft {
            name,
            kind,
            token,
            drawn,
        };
        let drafts = vec![
            draft("AmDcSegment", "AmDcSegmentType", "design", design),
            draft(
                "AmGraphicsSegment",
                "AmGRxSegmentType",
                "graphics",
                graphics,
            ),
            draft(
                "DesignViewSegment",
                "FWxDesignViewManagerType",
                "views",
                display::views(),
            ),
        ];
        package::write(
            Kind::Assembly,
            identity,
            self.name,
            "FerusCAD assembly constraints",
            &links,
            drafts,
        )
    }

    /// The document id stays over edits, and the revision follows every record and every part
    fn identity(&self, links: &Links, drawn: [&Drawn; 2]) -> Identity {
        let mut document = Sha256::new();
        document.update(b"feruscad:inventor:assembly");
        document.update(self.name);
        let mut revision = document.clone();
        for target in &links.targets {
            revision.update(target.identity.document.0);
            revision.update(target.identity.revision.0);
        }
        for (class, record) in drawn.into_iter().flat_map(|drawn| &drawn.records) {
            revision.update(class.0);
            revision.update((record.len() as u64).to_le_bytes());
            revision.update(record);
        }
        Identity::for_part(document.finalize().into(), revision.finalize().into())
    }

    fn design(&self) -> Drawn {
        let mut arena = Arena::default();
        let [root, root_label, table, group] = [
            class::BROWSER_ROOT,
            class::LABEL,
            class::TABLE,
            class::CONSTRAINTS,
        ]
        .map(|class| arena.reserve(class));
        let mut out = Records::new(arena, table, &self.reserved);
        let sizes = out.equations(self.parameters);
        let components = self.components.iter().enumerate();
        let placed: Vec<_> = components
            .map(|(index, own)| place(&mut out, index, own))
            .collect();
        let constraints = self.constraints.iter().enumerate();
        let constraints: Vec<_> = constraints
            .map(|(index, own)| constrain(&mut out, group, index, own, &placed, &sizes))
            .collect();
        let mut w = out.head(group, Ref::NULL, 0x0002_0000);
        w.i32(-1).u32(0);
        refs(&mut w, LIST, &constraints);
        refs(&mut w, LIST, &[]);
        refs(&mut w, LIST, &[]);
        out.arena.set(group, w);
        let origin = origin::write(&mut out);
        // nobody has explained what the root holds beyond the head that it shares with other records
        let w = out.head(root, root_label, 0);
        out.arena.set(root, w);
        let shown: Vec<_> = origin
            .into_iter()
            .chain(placed.iter().map(|own| own.occurrence))
            .chain(constraints)
            .collect();
        out.label(root_label, root, &shown, "", None);
        out.finish(root)
    }

    fn graphics(&self) -> Drawn {
        let mut arena = Arena::default();
        for (index, component) in self.components.iter().enumerate() {
            let number = ordinal(index);
            let at = arena.reserve(class::PLACEMENT);
            let mut w = record_head(at);
            w.u32(0).u32(0).u8(1);
            matrix(&mut w, component.place);
            w.u8(0).u8(7).u32(number).text("GRx").u16(1);
            w.u32(number).u32(0).u32(number);
            // a box around nothing, as real files store it
            for limit in [f64::MAX, f64::MIN] {
                w.f64(limit).f64(limit).f64(limit);
            }
            arena.set(at, w);
        }
        arena.finish()
    }
}

/// A row-major matrix that leaves out ones and zeros
fn matrix(w: &mut Writer, place: Placement) {
    let map = place.map();
    let columns = [map.x, map.y, map.z, map.origin * (1. / CM)].map(|v| [v.x, v.y, v.z]);
    // a cell that only the first mask has is one, only the second zero, both minus one, and none is written out
    let (mut ones, mut zeros, mut explicit) = (0_u16, 0_u16, vec![]);
    for row in 0..4 {
        for (column, values) in columns.iter().enumerate() {
            let bit = 1 << (row * 4 + column);
            let corner = if column == 3 { 1.0 } else { 0.0 };
            let value = values.get(row).copied().unwrap_or(corner);
            if value == 0.0 {
                zeros |= bit;
            } else if value == 1.0 {
                ones |= bit;
            } else if value == -1.0 {
                ones |= bit;
                zeros |= bit;
            } else {
                explicit.push(value);
            }
        }
    }
    w.u16(ones).u16(zeros);
    for value in explicit {
        w.f64(value);
    }
}

fn vectors(w: &mut Writer, values: &[V3]) {
    for value in values.iter().flat_map(|v| [v.x, v.y, v.z]) {
        // minus zero is a zero to everybody, and only confuses a comparison
        w.f64(value + 0.0);
    }
}

fn place(out: &mut Records, index: usize, component: &Component<'_>) -> Placed {
    let number = ordinal(index);
    let flags = if component.is_grounded { GROUNDED } else { 0 };
    let state = out.add(class::OCCURRENCE_STATE, flags, |_| {});
    let [at, context] =
        [class::ASSEMBLY_OCCURRENCE, class::CONTEXT].map(|class| out.arena.reserve(class));
    let mut w = out.head(at, Ref::NULL, 0x0002_0000);
    w.i32(-1).i32(-1);
    refs(&mut w, LIST, &[]);
    w.u32(number);
    refs(&mut w, LIST, &[state]);
    w.u32(0).u16(0x0200).u32(number).text("DCx").u16(1);
    out.arena.set(at, w);

    let mut w = record_head(context);
    w.put(&[0; 6]).u32(4).text("DCx").text(&number.to_string());
    w.u16(1).u32(number).u32(0).u32(0);
    refs(&mut w, LIST, &[]);
    w.u8(1);
    out.arena.set(context, w);
    Placed {
        occurrence: at,
        state,
        context,
    }
}

/// The flag of a component that stands still
pub(super) const GROUNDED: u32 = 0x0200_0000;

fn constrain(
    out: &mut Records,
    group: Ref,
    index: usize,
    constraint: &Constraint<'_>,
    placed: &[Placed],
    sizes: &[Ref],
) -> Ref {
    let mut sides = vec![];
    for (which, component) in constraint.components.into_iter().enumerate() {
        let Placed { state, context, .. } = placed[component];
        let geometry = match &constraint.fit {
            Fit::Mate(planes, _) | Fit::Flush(planes, _) => {
                let plane = planes[which];
                out.add(class::PLANE, 0x0002_0200, |w| {
                    w.u32(0).u32(context.stored()).u32(0).u32(0).u32(0);
                    let at = plane.origin() * (1. / CM);
                    vectors(w, &[at, plane.x().vector(), plane.y().vector()]);
                })
            }
            Fit::Axes(axes) => {
                let axis = axes[which];
                out.add(class::AXIS, 0x0002_0200, |w| {
                    w.u32(0).u32(context.stored()).u32(0).u32(0);
                    refs(w, LIST, &[]);
                    vectors(w, &[axis.through * (1. / CM), axis.direction.vector()]);
                    w.u8(0);
                })
            }
            Fit::Angle(planes, _) => {
                let normal = planes[which].normal().vector();
                out.add(class::DIRECTION, 0x0002_0200, |w| {
                    w.u32(0).u32(context.stored()).u32(0).u32(0);
                    vectors(w, &[normal]);
                })
            }
        };
        let side = out.arena.reserve(class::SIDE);
        let mut w = record_head(side);
        w.u32(state.stored()).u32(geometry.stored()).u32(0);
        out.arena.set(side, w);
        sides.push(side);
    }
    let size = match constraint.fit.size() {
        Some(ParameterId(at)) => sizes[at],
        None => out.implied(Amount::Length(0.0)),
    };
    let holder = out.arena.reserve(class::HOLDER);
    let mut w = record_head(holder);
    // the value itself, as a length or as an angle
    w.u8(match constraint.fit {
        Fit::Angle(..) => 4,
        _ => 3,
    });
    w.u8(0).u32(size.stored()).u32(0);
    out.arena.set(holder, w);

    let [at, label] = [class::CONSTRAINT, class::LABEL].map(|class| out.arena.reserve(class));
    let mut w = out.head(at, label, 0x0002_0000);
    w.i32(-1).u32(group.stored()).u8(constraint.fit.kind());
    refs(&mut w, LIST, &sides);
    refs(&mut w, LIST, &[holder]);
    w.u8(0).u32(ordinal(index)).u32(0).u8(3);
    out.arena.set(at, w);
    out.label(label, at, &[], constraint.name, None);
    at
}
