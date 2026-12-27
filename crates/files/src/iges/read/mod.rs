//! IGES 5.3 model-space solid reader.
mod geometry;
mod records;
mod topology;

use IgesReadError::{Limit, Rejected, Syntax};
use feruscad_kernel::{
    Axis, Color, CornerNumber, Direction, EdgeCurve, EdgeNumber, EdgeSpline, EdgeUse, ORIGIN,
    Solid, Surface, SurfaceSpline, Tolerance, TrimmedBody, TrimmedEdge, TrimmedFace,
    TrimmedSurface, V3, v3,
};
pub use geometry::IgesPlacement;
use records::{Entry, File};
use std::collections::{BTreeMap, HashMap, HashSet};
type Result<T> = std::result::Result<T, IgesReadError>;

/// A damaged file or a hard resource limit.
#[derive(Debug, thiserror::Error)]
pub enum IgesReadError {
    /// Invalid records, fields or references.
    #[error("invalid IGES data")]
    Syntax,
    /// Input, geometry, work or nesting limit exceeded.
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
}
/// A lost occurrence and the directory entry that prevented import.
#[derive(Debug, Clone)]
pub struct IgesLoss {
    /// Directory sequence of the requested entity.
    pub root: usize,
    /// Directory sequence of the offending entity.
    pub entity: usize,
    /// IGES type of the offending entity.
    pub kind: usize,
    /// Why it was skipped.
    pub issue: IgesIssue,
}
/// File metadata and losses. Counts refer to definitions before instancing.
#[derive(Debug, Default)]
pub struct IgesReadReport {
    /// Number of directory entries by IGES type.
    pub entities: BTreeMap<usize, usize>,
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
}
/// One placed closed body.
#[derive(Debug)]
pub struct IgesBody {
    /// Owning solid or first trimmed surface directory sequence.
    pub entity: usize,
    /// Name property, instance name or directory label.
    pub name: String,
    /// Accumulated transform including conversion to millimeters.
    pub placement: IgesPlacement,
    /// Geometry already in world millimeters.
    pub solid: Solid,
    /// Source faces in world coordinates, before coplanar faces are merged.
    pub boundary: TrimmedBody,
    /// Directory sequence and color in boundary face order, before kernel merging.
    pub face_colors: Vec<(usize, Option<Color>)>,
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
    fn color(&self, e: &Entry) -> Result<Option<Color>> {
        let [red, green, blue] = match e.color {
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
                        return Err(Syntax);
                    }
                    Ok((x * 255. / 100.).round() as u8)
                };
                [value(1)?, value(2)?, value(3)?]
            }
            _ => return Err(Syntax),
        };
        Ok(Some(Color { red, green, blue }))
    }
    fn name(&self, e: &Entry, at: usize) -> Result<String> {
        if at < e.data.len() {
            let i = at + 1 + e.count(at)?;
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
        self.report.losses.push(IgesLoss {
            root,
            entity: id,
            kind: file.get(id)?.kind,
            issue,
        });
        Ok(())
    }
    fn group(
        &mut self,
        file: &File,
        ids: &[usize],
        parent: IgesPlacement,
        name: &str,
        path: &mut Vec<usize>,
    ) -> Result<()> {
        if path.len() > 32 {
            return Err(Limit);
        }
        let mut patches = Vec::new();
        for &id in ids {
            let e = file.get(id)?;
            let result = match e.kind {
                186 => file.msbo(e, parent, name).map(|b| self.bodies.push(b)),
                143 | 144 => {
                    patches.push(id);
                    continue;
                }
                408 => {
                    let def = file.expect(e.n(1)?, 308)?;
                    if path.contains(&def.id) {
                        return Err(IgesReadError::Cycle);
                    }
                    let scale = match e.data.get(5).map(String::as_str) {
                        None | Some("") => 1.,
                        _ => e.real(5)?,
                    };
                    if scale <= 0. {
                        return Err(Syntax);
                    }
                    let map = file
                        .place(e, parent)?
                        .then(IgesPlacement::scaled(scale, e.xyz(2)?));
                    let members = file.members(def)?;
                    let label = if e.label.is_empty() {
                        def.field(2)?
                    } else {
                        &e.label
                    };
                    path.push(def.id);
                    self.group(file, &members, file.place(def, map)?, label, path)?;
                    path.pop();
                    Ok(())
                }
                _ => self.loss(file, id, id, IgesIssue::NonSolid),
            };
            match result {
                Err(Rejected(bad, issue)) => self.loss(file, id, bad, issue)?,
                other => other?,
            }
        }
        file.patches(&patches, parent, name, self)
    }
}
impl File {
    // Instance cycles can be disconnected from every top-level occurrence.
    fn check_definition(
        &self,
        id: usize,
        active: &mut Vec<usize>,
        done: &mut HashSet<usize>,
    ) -> Result<()> {
        if done.contains(&id) {
            return Ok(());
        }
        if active.contains(&id) {
            return Err(IgesReadError::Cycle);
        }
        if active.len() >= 32 {
            return Err(Limit);
        }
        active.push(id);
        let def = self
            .entries
            .get(id / 2)
            .filter(|e| e.id == id && e.kind == 308)
            .ok_or(Syntax)?;
        for member in self.members(def)? {
            let child = self
                .entries
                .get(member / 2)
                .filter(|e| e.id == member)
                .ok_or(Syntax)?;
            if child.kind == 408 {
                self.check_definition(child.n(1)?, active, done)?
            }
        }
        active.pop();
        done.insert(id);
        Ok(())
    }
    fn members(&self, e: &Entry) -> Result<Vec<usize>> {
        let n = e.count(3)?;
        self.spend(n)?;
        (4..4 + n).map(|i| e.n(i)).collect()
    }
}
/// Reads an ASCII IGES file at the kernel's standard tolerance.
/// A file containing only loose geometry succeeds with an empty body list.
pub fn read_iges(data: &[u8]) -> Result<IgesModel> {
    let (file, report) = File::parse(data)?;
    let world = IgesPlacement::scaled(report.unit_mm / report.scale, ORIGIN);
    let mut model = IgesModel {
        report,
        bodies: Vec::new(),
    };
    let mut children = HashSet::new();
    let mut done = HashSet::new();
    for e in &file.entries {
        if e.kind == 308 {
            file.check_definition(e.id, &mut Vec::new(), &mut done)?;
            children.extend(file.members(e)?)
        }
        if e.kind == 124 && e.matrix != 0 {
            file.place(e, world)?;
        }
    }
    let roots: Vec<_> = file
        .entries
        .iter()
        .filter(|e| matches!(e.kind, 186 | 143 | 144 | 408) && !children.contains(&e.id))
        .map(|e| e.id)
        .collect();
    model.group(&file, &roots, world, "", &mut Vec::new())?;
    for e in &file.entries {
        if e.used.get() {
            continue;
        }
        let issue = match e.kind {
            308 | 408 | 186 | 143 | 144 => IgesIssue::Definition,
            514 | 510 => IgesIssue::Shell,
            124 | 314 => continue,
            406 if e.form == 15 => continue,
            _ if e.status / 10000 % 100 != 0 && matches!(e.kind, 123 | 502 | 504 | 508) => {
                continue;
            }
            _ => IgesIssue::NonSolid,
        };
        model.loss(&file, e.id, e.id, issue)?;
    }
    Ok(model)
}
