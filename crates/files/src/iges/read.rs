//! IGES 5.3 model-space solid reader.
mod assembly;
mod geometry;
mod records;
mod topology;

use IgesReadError::{Limit, Rejected};
use feruscad_kernel::{
    Axis, Bounds, Color, CornerNumber, Direction, EdgeCurve, EdgeNumber, EdgeSpline, EdgeUse,
    ORIGIN, Solid, Surface, SurfaceSpline, Tolerance, TrimmedBody, TrimmedEdge, TrimmedFace,
    TrimmedSurface, V3, v3,
};
pub use geometry::IgesPlacement;
use records::{Entry, File};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
type Result<T> = std::result::Result<T, IgesReadError>;

/// A damaged file or a hard resource limit.
#[derive(Debug, thiserror::Error)]
pub enum IgesReadError {
    /// Invalid records, fields or references.
    #[error("invalid IGES data at line {line}, directory entry {entity:?}")]
    Syntax {
        /// Physical record, or first record of the affected section or entity
        line: usize,
        /// Directory sequence, when available
        entity: Option<usize>,
    },
    /// Work stopped before the next occurrence could be completed
    #[error("IGES work budget exhausted")]
    WorkLimit,
    /// Input, geometry or nesting limit exceeded
    #[error("IGES limit exceeded")]
    Limit,
    /// Recursive transformation or assembly.
    #[error("cyclic IGES reference")]
    Cycle,
    /// Unknown unit.
    #[error("unknown IGES unit")]
    Units,
    /// Entity-specific failure, normally captured in the report.
    #[error("IGES entity {0}: {1:?}")]
    Rejected(usize, IgesIssue),
}
const SYNTAX: IgesReadError = IgesReadError::Syntax {
    line: 0,
    entity: None,
};
impl IgesReadError {
    fn located(self, line: usize, entity: Option<usize>) -> Self {
        match self {
            Self::Syntax { line: 0, .. } => Self::Syntax { line, entity },
            other => other,
        }
    }
}
/// Reason for a missing entity or body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgesIssue {
    /// Unused point, wire, drawing or other non-solid.
    NonSolid,
    /// Unsupported basis surface.
    Surface,
    /// Unsupported boundary curve.
    Curve,
    /// No usable model-space trim.
    Trim,
    /// Invalid, open or non-manifold boundary.
    Shell,
    /// Transformation cannot preserve the representation.
    Transform,
    /// Uninstantiated definition.
    Definition,
    /// Hidden by the directory blank status
    Blanked,
    /// Unsupported color number or definition
    Color,
    /// A conversion, sewing or file work limit was reached
    WorkLimit,
    /// The file does not distinguish between valid interpretations
    Ambiguous,
    /// Named group has no imported member
    GroupName,
}
/// An odd directory sequence number in this file
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IgesEntity(usize);

impl IgesEntity {
    /// Original directory sequence number
    pub fn number(self) -> usize {
        self.0
    }
}

impl fmt::Display for IgesEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// IGES entity type code, including unknown types
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IgesKind(usize);

impl IgesKind {
    /// Original numeric type code
    pub fn number(self) -> usize {
        self.0
    }
}

impl fmt::Display for IgesKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Source face and its effective color after placement
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IgesFaceColor {
    /// Directory entry of the face
    pub face: IgesEntity,
    /// Face or inherited color, if available
    pub color: Option<Color>,
}
/// A lost occurrence and the directory entry that prevented import.
#[derive(Debug, Clone)]
pub struct IgesLoss {
    /// Report-local occurrence index shared by face errors from one rejected placement
    pub occurrence: usize,
    /// Directory sequence of the requested entity.
    pub root: IgesEntity,
    /// Directory sequence of the offending entity.
    pub entity: IgesEntity,
    /// IGES type of the offending entity.
    pub kind: IgesKind,
    /// Why it was skipped.
    pub issue: IgesIssue,
}
/// File metadata with directory counts before instancing and losses after expansion
#[derive(Debug)]
#[non_exhaustive]
pub struct IgesReadReport {
    /// Number of directory entries by IGES type.
    pub entities: BTreeMap<IgesKind, usize>,
    /// Original unit name.
    pub unit_name: String,
    /// Millimeters per file unit.
    pub unit_mm: f64,
    /// Global model scale.
    pub scale: f64,
    /// Global resolution converted to millimeters.
    pub resolution_mm: f64,
    /// Entities that could not be imported.
    pub losses: Vec<IgesLoss>,
    /// Names of groups and assemblies by directory sequence
    pub group_names: BTreeMap<IgesEntity, String>,
}
impl IgesReadReport {
    /// Number of entries with this IGES type code
    pub fn entity_count(&self, code: usize) -> usize {
        self.entities.get(&IgesKind(code)).copied().unwrap_or(0)
    }
}
/// One placed closed body.
#[derive(Debug)]
pub struct IgesBody {
    /// Owning solid or first trimmed surface directory sequence.
    pub entity: IgesEntity,
    /// Name property, instance name or directory label.
    pub name: String,
    /// Accumulated transform including conversion to millimeters.
    pub placement: IgesPlacement,
    /// Enclosing groups and assemblies followed by additional selections
    pub groups: Vec<IgesEntity>,
    /// Geometry already in world millimeters.
    pub solid: Solid,
    /// Source faces in world coordinates, before coplanar faces are merged.
    pub boundary: TrimmedBody,
    /// Directory sequence and color in boundary face order, before kernel merging.
    pub face_colors: Vec<IgesFaceColor>,
}
/// All successful occurrences and the file report.
#[derive(Debug)]
pub struct IgesModel {
    /// Closed solids.
    pub bodies: Vec<IgesBody>,
    /// Check losses even when one or more bodies succeeded.
    pub report: IgesReadReport,
}
impl File {
    fn color(&self, number: i32) -> Result<Option<Color>> {
        let [red, green, blue] = match number {
            0 => return Ok(None),
            1 => [0; 3],
            2 => [255, 0, 0],
            3 => [0, 255, 0],
            4 => [0, 0, 255],
            5 => [255, 255, 0],
            6 => [255, 0, 255],
            7 => [0, 255, 255],
            8 => [255; 3],
            n if n < 0 => {
                let c = self.expect(n.unsigned_abs() as usize, 314)?;
                let value = |i| -> Result<u8> {
                    let x = c.real(i)?;
                    if !(0.0..=100.).contains(&x) {
                        return Err(SYNTAX);
                    }
                    Ok((x * 255. / 100.).round() as u8)
                };
                [value(1)?, value(2)?, value(3)?]
            }
            _ => return Err(SYNTAX),
        };
        Ok(Some(Color { red, green, blue }))
    }
    fn name(&self, e: &Entry, at: usize) -> Result<String> {
        if at < e.data.len() {
            let i = at + 1 + e.count(at)?;
            if i == e.data.len() {
                return Ok(e.label.clone());
            }
            for j in 1..=e.count(i)? {
                let prop = self.get(e.n(i + j)?)?;
                if prop.kind == 406 && prop.form == 15 {
                    return Ok(prop.field(2)?.to_owned());
                }
            }
        }
        Ok(e.label.clone())
    }
}

impl IgesModel {
    fn loss(&mut self, file: &File, root: usize, id: usize, issue: IgesIssue) -> Result<()> {
        self.loss_at(file, self.report.losses.len(), root, id, issue)
    }

    fn loss_at(
        &mut self,
        file: &File,
        occurrence: usize,
        root: usize,
        id: usize,
        issue: IgesIssue,
    ) -> Result<()> {
        self.report.losses.push(IgesLoss {
            occurrence,
            root: IgesEntity(file.lookup(root)?.id),
            entity: IgesEntity(id),
            kind: IgesKind(file.lookup(id)?.kind),
            issue,
        });
        Ok(())
    }
}
/// Reads an ASCII IGES file at the kernel's standard tolerance
///
/// A file containing only loose geometry succeeds with an empty body list
pub fn read_iges(data: &[u8]) -> Result<IgesModel> {
    let (file, report) = File::parse(data)?;
    let world = IgesPlacement::scaled(report.unit_mm / report.scale, ORIGIN);
    let mut model = IgesModel {
        report,
        bodies: Vec::new(),
    };
    match model.expand(&file, world) {
        Ok(()) => (),
        Err(IgesReadError::WorkLimit) => {
            let id = file.current.get();
            model.loss(
                &file,
                file.occurrence.get().unwrap_or(id),
                id,
                IgesIssue::WorkLimit,
            )?;
        }
        Err(err) => {
            return Err(match file.lookup(file.current.get()) {
                Ok(e) => err.located(e.line, Some(e.id)),
                Err(_) => err.located(1, None),
            });
        }
    }
    Ok(model)
}
