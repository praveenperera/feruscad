//! Combining parts from several `.3mf` or verified `.fcad` designs onto one print plate

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use feruscad_files::{
    BodyFilament, PartsError, PrintSetting, SlotFilament, ThreeMfBody, ThreeMfPrint,
    read_threemf_parts,
};
use feruscad_kernel::{self as kernel, Affine, Bounds, v3};
use feruscad_units::{Length, Volume};

use crate::checks::check_layout;
use crate::fault::{Fault, FaultCode, InStep, Result as SdkResult};
use crate::filament::{Color, Filament};
use crate::item::PartItem;
use crate::name::Name;
use crate::part::{Berth, Body, Brim, Infill, PartOptions, Supports, WallLoops};
use crate::pictures::{PlatePicture, plate_picture, plate_viewer};
use crate::piece::{PLAIN_COLOR, Piece, PieceSet, UNCHOSEN_SLOT};
use crate::plates::{Laid, Order, Plates, Turn};
use crate::point::Point3;
use crate::print::{self, PartId, Project, check_brim, stand_in_name};
use crate::printer::Printer;
use crate::report::Answer;
use crate::solid::Solid;
use crate::text::settled;
use crate::verify::Verified;

const MAX_NAME_LEN: usize = 60;

type Result<T> = std::result::Result<T, PlateError>;

/// Outcome error for loading or combining parts onto one print plate
#[derive(Clone, Debug)]
pub enum PlateError {
    /// A requested `:part` selector did not match any printable part in the source
    UnknownPart {
        /// Input file path label
        source: String,
        /// Requested part name
        requested: String,
        /// Printable part names available in the source
        available: Vec<String>,
    },
    /// A requested `:part` selector matched a reference (non-printed) part
    ReferencePart {
        /// Input file path label
        source: String,
        /// Requested reference part name
        requested: String,
    },
    /// A requested `:part` selector matched more than one object in the same file
    DuplicatePart {
        /// Input file path label
        source: String,
        /// Ambiguous part name
        requested: String,
        /// Number of matching objects
        count: usize,
    },
    /// The input file could not be read or contained invalid geometry/archive syntax
    BadInput {
        /// Input file path label
        source: String,
        /// Underlying engine fault code
        code: FaultCode,
        /// Human-readable reason
        message: String,
        /// Optional actionable hint
        hint: Option<String>,
    },
    /// The input carries settings, modifiers, paint, or filament conflicts that cannot be preserved cleanly
    SettingsRefused {
        /// Input file path label
        source: String,
        /// Offending part name, if scoped to one part
        part: Option<String>,
        /// Specific uncarryable settings or conflicts
        issues: Vec<String>,
    },
    /// The combined parts do not fit onto one plate or fail bed/margin/blocked-area/gap checks
    LayoutRefused {
        /// Number of plates required to fit all parts
        plates_needed: usize,
        /// Detailed layout check answers
        answers: Vec<Answer>,
        /// Summary explanation
        reason: String,
    },
}

impl PlateError {
    /// Whether this error is a refusal of settings or plate layout (exit 1) rather than a bad input or selector (exit 2)
    pub fn is_refusal(&self) -> bool {
        matches!(
            self,
            Self::SettingsRefused { .. } | Self::LayoutRefused { .. }
        )
    }

    /// Stable machine-readable error code
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownPart { .. } | Self::ReferencePart { .. } => "unknown_part",
            Self::DuplicatePart { .. } => "name_taken",
            Self::BadInput { code, .. } => code.as_str(),
            Self::SettingsRefused { .. } => "unsupported_plate_settings",
            Self::LayoutRefused { .. } => "plate_layout_refused",
        }
    }

    /// Actionable guidance for resolving the error
    pub fn hint(&self) -> Option<String> {
        match self {
            Self::UnknownPart { available, .. } => {
                if available.is_empty() {
                    Some("this file has no printable parts".into())
                } else {
                    Some(format!("available parts: {}", available.join(", ")))
                }
            }
            Self::ReferencePart { .. } => {
                Some("reference parts are hardware and do not print; select a printed part".into())
            }
            Self::DuplicatePart { .. } => Some(
                "give each object in the 3MF file a unique name or omit the :part selector".into(),
            ),
            Self::BadInput { hint, .. } => hint.clone(),
            Self::SettingsRefused { part: Some(_), .. } => Some(
                "change this in the model or the slicer, or pick the other parts of the file with FILE:PART"
                    .into(),
            ),
            Self::SettingsRefused { part: None, .. } => Some(
                "save the file without this, or export its parts again with `feruscad export`"
                    .into(),
            ),
            Self::LayoutRefused { .. } => Some(
                "remove parts, select fewer parts with path:name, or use a printer with a larger bed"
                    .into(),
            ),
        }
    }
}

impl fmt::Display for PlateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPart {
                source,
                requested,
                available,
            } => {
                write!(f, "{source} has no part named {requested:?}")?;
                if !available.is_empty() {
                    write!(f, " (available: {})", available.join(", "))?;
                }
                Ok(())
            }
            Self::ReferencePart { source, requested } => {
                write!(
                    f,
                    "part {requested:?} in {source} is a reference part and is not printed"
                )
            }
            Self::DuplicatePart {
                source,
                requested,
                count,
            } => write!(
                f,
                "{source} has {count} objects named {requested:?}, so the selector is ambiguous"
            ),
            Self::BadInput {
                source, message, ..
            } => write!(f, "{source}: {message}"),
            Self::SettingsRefused {
                source,
                part,
                issues,
            } => {
                match part {
                    Some(part) => write!(
                        f,
                        "cannot carry settings from {source} (part {part:?}) without dropping them: "
                    )?,
                    None => write!(
                        f,
                        "cannot carry settings from {source} without dropping them: "
                    )?,
                }
                write!(f, "{}", issues.join("; "))
            }
            Self::LayoutRefused { reason, .. } => f.write_str(reason),
        }
    }
}

impl std::error::Error for PlateError {}

impl PlateError {
    fn bad_input(source: &str, fault: Fault) -> Self {
        Self::BadInput {
            source: source.to_owned(),
            code: fault.code,
            message: format!("{}: {}", fault.subject, fault.reason),
            hint: (!fault.hints.is_empty()).then(|| fault.hints.join(". ")),
        }
    }
}

/// A filament slot that a part on a combined plate prints with
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateFilament {
    /// 1-based slicer filament slot
    pub slot: u32,
    /// Whether the input names this slot. Otherwise the slicer takes its first filament
    pub is_chosen: bool,
    /// Material display name, if an input has it
    pub name: Option<String>,
    /// Material display color, if an input has it
    pub color: Option<Color>,
}

/// One part selected from a `.3mf` or verified `.fcad` input, ready to combine onto one plate
#[derive(Clone, Debug)]
pub struct PlatePart {
    source_label: String,
    source_stem: String,
    source_part: String,
    kind: PlatePartKind,
}

#[derive(Clone, Debug)]
enum PlatePartKind {
    ThreeMf {
        bodies: Vec<ThreeMfBody>,
        options: Box<PartOptions>,
    },
    Verified(Box<Piece>),
}

impl PlatePart {
    /// Reads one or all parts of a `.3mf` archive. Anything in it that a combined plate would lose,
    /// or that is not known, is refused
    pub fn from_threemf(
        source_label: &str,
        source_stem: &str,
        bytes: &[u8],
        selector: Option<&str>,
    ) -> Result<Vec<Self>> {
        let prints = read_threemf_parts(bytes, source_stem, selector).map_err(|e| {
            let source = source_label.to_owned();
            let requested = selector.unwrap_or_default().to_owned();
            match e {
                PartsError::File(e) => {
                    PlateError::bad_input(source_label, crate::import::refused("3MF file", e))
                }
                PartsError::Unknown { available } => PlateError::UnknownPart {
                    source,
                    requested,
                    available,
                },
                PartsError::Several { count } => PlateError::DuplicatePart {
                    source,
                    requested,
                    count,
                },
                PartsError::Lost { object, losses } => PlateError::SettingsRefused {
                    source,
                    part: object,
                    issues: losses.lines(),
                },
            }
        })?;
        let part = |print: ThreeMfPrint| {
            let options =
                options_of(&print.settings).map_err(|issues| PlateError::SettingsRefused {
                    source: source_label.to_owned(),
                    part: Some(print.name.clone()),
                    issues,
                })?;
            Ok(Self {
                source_label: source_label.to_owned(),
                source_stem: source_stem.to_owned(),
                source_part: print.name,
                kind: PlatePartKind::ThreeMf {
                    bodies: print.bodies,
                    options: Box::new(options),
                },
            })
        };
        prints.into_iter().map(part).collect()
    }

    /// Selects one or all printed parts from a verified `.fcad` design, refusing fixed per-design
    /// plate or bed-spot pins that cannot be carried onto a combined plate
    pub fn from_verified(
        source_label: &str,
        source_stem: &str,
        verified: &Verified,
        selector: Option<&str>,
    ) -> Result<Vec<Self>> {
        let set = &verified.set;
        let those = |is_it: &dyn Fn(&Piece) -> bool| -> Vec<&Piece> {
            set.pieces.iter().filter(|p| is_it(p)).collect()
        };
        let selected = match selector {
            None => those(&|_| true),
            Some(want) => match those(&|p| p.name.as_str() == want) {
                // all pieces of a part that was split
                own if own.is_empty() => those(&|p| p.item.part().as_str() == want),
                own => own,
            },
        };
        if selected.is_empty() {
            let source = source_label.to_owned();
            let Some(requested) = selector.map(str::to_owned) else {
                return Err(PlateError::BadInput {
                    source,
                    code: FaultCode::BadCount,
                    message: "the design has no printable parts".into(),
                    hint: None,
                });
            };
            let mut references = set.references.iter();
            return Err(if references.any(|r| r.piece.name.as_str() == requested) {
                PlateError::ReferencePart { source, requested }
            } else {
                PlateError::UnknownPart {
                    source,
                    requested,
                    available: set.pieces.iter().map(|p| p.name.to_string()).collect(),
                }
            });
        }
        let part = |piece: &Piece| {
            let fixed = match piece.options.berth {
                Berth::Anywhere => None,
                Berth::On(plate) => Some(format!("fixed plate placement (plate {plate})")),
                Berth::At { plate, spot } => Some(format!(
                    "fixed bed spot ({}, {}) on plate {plate}",
                    spot.x, spot.y
                )),
            };
            if let Some(fixed) = fixed {
                return Err(PlateError::SettingsRefused {
                    source: source_label.to_owned(),
                    part: Some(piece.name.to_string()),
                    issues: vec![format!("{fixed} cannot be carried onto a combined plate")],
                });
            }
            Ok(Self {
                source_label: source_label.to_owned(),
                source_stem: source_stem.to_owned(),
                source_part: piece.name.to_string(),
                kind: PlatePartKind::Verified(Box::new(piece.clone())),
            })
        };
        selected.into_iter().map(part).collect()
    }

    fn refused(&self, issues: Vec<String>) -> PlateError {
        PlateError::SettingsRefused {
            source: self.source_label.clone(),
            part: Some(self.source_part.clone()),
            issues,
        }
    }

    fn bad(&self, fault: Fault) -> PlateError {
        PlateError::bad_input(&self.source_label, fault)
    }

    fn piece(&self, name: Name, slots: &Slots, printer: &Printer) -> Result<Piece> {
        match &self.kind {
            PlatePartKind::ThreeMf { bodies, options } => {
                let bodies = self.bodies(bodies, slots)?;
                let piece = Piece::new(PartItem::whole(name), &bodies, options, printer);
                piece.map_err(|f| self.bad(f))
            }
            PlatePartKind::Verified(piece) => {
                let mut piece = (**piece).clone();
                piece.name = name.clone();
                piece.item = PartItem::whole(name);
                piece.options.berth = Berth::Anywhere;
                Ok(piece)
            }
        }
    }

    /// The bodies with the middle of all of them at x = y = 0 and the lowest point at z = 0
    fn bodies(&self, all: &[ThreeMfBody], slots: &Slots) -> Result<Vec<Body>> {
        let bad = |e| self.bad(Fault::of_shape(&format!("part {}", self.source_part), e));
        let mut names = Names::default();
        let mut bodies = Vec::with_capacity(all.len());
        for body in all {
            let base = sanitize_name(&body.name);
            let mesh = body.mesh.mesh().clone();
            let filament = match &body.filament {
                BodyFilament::Unnamed => None,
                BodyFilament::One(own) => Some(slots.stand_in(own.slot.get().into(), &[])),
                BodyFilament::Faces { filaments, of } => {
                    // the faces of a shape find their filaments by color
                    let mut own: Vec<Filament> = Vec::with_capacity(filaments.len());
                    for f in filaments {
                        let slot = f.slot.get().into();
                        if slots.color(slot).is_none() {
                            return Err(self.refused(vec![format!(
                                "body {:?} has painted faces, and no file says the color of filament slot {}, which the plate needs then",
                                body.name, slot
                            )]));
                        }
                        own.push(slots.stand_in(slot, &own));
                    }
                    let colors: Vec<Option<kernel::Color>> =
                        of.iter().map(|&i| Some(own[i].color().into())).collect();
                    for shape in mesh.to_painted(&colors).map_err(bad)? {
                        bodies.push(Body::faced(names.take(&base), shape, &own));
                    }
                    continue;
                }
            };
            let solid = Solid::imported(mesh.to_solid().map_err(bad)?);
            bodies.push(Body::plain(names.take(&base), solid, filament));
        }
        let boxes = bodies.iter().map(|b| b.solid().kernel().bounds());
        let bounds = boxes.fold(Bounds::NONE, Bounds::join);
        let middle = bounds.center();
        let shift = Affine::shift(v3(-middle.x, -middle.y, -bounds.low.z));
        bodies.iter().map(|b| b.moved(shift).map_err(bad)).collect()
    }

    fn idle_slot(&self) -> Option<u32> {
        match &self.kind {
            PlatePartKind::ThreeMf { bodies, .. } => {
                let mut all = bodies.iter().filter_map(|b| b.idle_slot);
                all.next().map(|slot| slot.get().into())
            }
            PlatePartKind::Verified(_) => None,
        }
    }

    /// The filaments that the input names, with what it says about them
    fn filaments(&self) -> Vec<SlotLabel<'_>> {
        match &self.kind {
            PlatePartKind::ThreeMf { bodies, .. } => {
                let all = bodies.iter().flat_map(|b| b.filament.filaments());
                all.map(SlotLabel::from).collect()
            }
            PlatePartKind::Verified(piece) => {
                let all = piece.bodies.iter().flat_map(Body::filaments);
                all.map(SlotLabel::from).collect()
            }
        }
    }
}

/// What an input says about a slot
struct SlotLabel<'a> {
    slot: u32,
    name: Option<&'a str>,
    color: Option<Color>,
}

impl<'a> From<&'a SlotFilament> for SlotLabel<'a> {
    fn from(f: &'a SlotFilament) -> Self {
        let slot = f.slot.get().into();
        let name = f.name.as_deref();
        Self {
            slot,
            name: name.filter(|own| *own != stand_in_name(slot)),
            color: f.color.map(Color::from),
        }
    }
}

impl<'a> From<&'a Filament> for SlotLabel<'a> {
    fn from(f: &'a Filament) -> Self {
        Self {
            slot: f.slot(),
            name: Some(f.name()),
            color: Some(f.color()),
        }
    }
}

/// What all inputs together say about the filaments, as a slot holds one for the whole plate
///
/// Two slots may have the same name and color, so nothing looks for a filament by these
struct Slots<'a>(BTreeMap<u32, Slot<'a>>);

/// A name and a color with the inputs that said them first
#[derive(Clone, Copy, Default)]
struct Slot<'a> {
    name: Option<(&'a str, &'a PlatePart)>,
    color: Option<(Color, &'a PlatePart)>,
}

impl<'a> Slots<'a> {
    fn of(parts: &'a [PlatePart]) -> Result<Self> {
        let mut slots: BTreeMap<u32, Slot<'a>> = BTreeMap::new();
        for part in parts {
            for own in part.filaments() {
                if let Some(Err(fault)) = own.name.map(|n| Filament::new(own.slot, n, PLAIN_COLOR))
                {
                    return Err(part.refused(vec![format!("{}: {}", fault.subject, fault.reason)]));
                }
                let known = slots.entry(own.slot).or_default();
                let refused = |here: String, there: String, by: &PlatePart| {
                    Err(part.refused(vec![format!(
                        "filament slot {} is {here} here and {there} in {} (part {:?}), so one of them needs another slot",
                        own.slot, by.source_label, by.source_part
                    )]))
                };
                if let Some((here, there, by)) = clash(&mut known.color, own.color, part) {
                    return refused(here.to_string(), there.to_string(), by);
                }
                if let Some((here, there, by)) = clash(&mut known.name, own.name, part) {
                    return refused(format!("{here:?}"), format!("{there:?}"), by);
                }
            }
        }
        Ok(Self(slots))
    }

    fn name(&self, slot: u32) -> Option<String> {
        Some(self.0.get(&slot)?.name?.0.to_owned())
    }

    fn color(&self, slot: u32) -> Option<Color> {
        Some(self.0.get(&slot)?.color?.0)
    }

    /// A filament for the shapes and pictures, in a color that none of `others` has. The file says
    /// what the inputs say in place of this
    fn stand_in(&self, slot: u32, others: &[Filament]) -> Filament {
        let name = self.name(slot).unwrap_or_else(|| stand_in_name(slot));
        let mut color = self.color(slot).unwrap_or(PLAIN_COLOR);
        while others.iter().any(|f| f.color() == color) {
            color.blue = color.blue.wrapping_add(1);
        }
        Filament::new(slot, &name, color).expect("slots and names are checked")
    }

    /// All that a piece prints with, each slot once
    fn used_by(&self, piece: &Piece) -> Vec<PlateFilament> {
        let mut slots: BTreeMap<u32, bool> = BTreeMap::new();
        for body in &piece.bodies {
            let own = body.filaments();
            if own.is_empty() {
                slots.insert(UNCHOSEN_SLOT, false);
            }
            for f in own {
                slots.entry(f.slot()).or_insert(true);
            }
        }
        let filament = |(slot, is_chosen)| PlateFilament {
            slot,
            is_chosen,
            name: self.name(slot),
            color: self.color(slot),
        };
        slots.into_iter().map(filament).collect()
    }
}

/// Keeps what is told first. Gives both when somebody tells something else
fn clash<'a, T: Copy + PartialEq>(
    known: &mut Option<(T, &'a PlatePart)>,
    own: Option<T>,
    by: &'a PlatePart,
) -> Option<(T, T, &'a PlatePart)> {
    let own = own?;
    let (first, by) = *known.get_or_insert((own, by));
    (first != own).then_some((own, first, by))
}

/// One part placed on a combined print plate, with its preserved per-part slicer settings
#[derive(Clone, Debug)]
pub struct PlacedPlatePart {
    /// Assigned name on the combined plate
    pub name: Name,
    /// Original input file label
    pub source: String,
    /// Original part name inside the input file
    pub source_part: String,
    /// Whether the part was renamed or disambiguated to avoid collisions or invalid characters
    pub renamed: bool,
    /// 1-based plate number (always 1 for a combined plate)
    pub plate: usize,
    /// Placed bounding-box center in mm relative to the bed center
    pub spot_mm: [f64; 2],
    /// Rotation around Z on the bed in degrees (0 or 90)
    pub rotation_deg: f64,
    /// Placed bounding-box extents along X, Y, and Z
    pub size: Point3,
    /// Mesh volume
    pub volume: Volume,
    /// Filament slots used by the part
    pub filaments: Vec<PlateFilament>,
    /// Another slot that the input gives to the only body of the part. It does not count, as OrcaSlicer
    /// takes the one of the object
    pub idle_slot: Option<u32>,
    /// Preserved per-part wall loop count, if set
    pub wall_loops: Option<WallLoops>,
    /// Preserved per-part sparse infill density, if set
    pub infill: Option<Infill>,
    /// Preserved per-part support setting, if set
    pub supports: Option<Supports>,
    /// Preserved per-part brim setting, if set
    pub brim: Option<Brim>,
}

/// A validated single-plate layout combining parts from one or more designs
#[derive(Clone, Debug)]
pub struct CombinedPlate {
    title: String,
    printer: Printer,
    set: PieceSet,
    plates: Plates,
    project: Project,
    parts: Vec<PlacedPlatePart>,
    answers: Vec<Answer>,
}

impl CombinedPlate {
    /// Packs all parts onto one print plate using the printer's bed, margins, and blocked areas,
    /// verifying layout constraints and filament slot consistency across all inputs
    pub fn layout(title: &str, printer: &Printer, inputs: &[PlatePart]) -> Result<Self> {
        let bad = |fault| PlateError::bad_input(title, fault);
        if inputs.is_empty() {
            let reason = "at least one part is required to build a plate";
            return Err(bad(Fault::new(FaultCode::BadCount, "plate", reason)));
        }
        let slots = Slots::of(inputs)?;
        let names = plate_names(inputs);
        let pieces = inputs.iter().zip(names);
        let set = PieceSet {
            pieces: pieces
                .map(|(part, name)| part.piece(name, &slots, printer))
                .collect::<Result<_>>()?,
            ..PieceSet::default()
        };
        let refused = |plates_needed, answers, reason| PlateError::LayoutRefused {
            plates_needed,
            answers,
            reason,
        };
        let plates = Plates::of(&set.pieces, printer.area(), &Order::default())
            .map_err(|f| refused(0, Vec::new(), f.to_string()))?;
        let answers = check_layout(&set.filed(), plates.iter(), printer.area());
        let plates_needed = plates.iter().len();

        let open = answers.iter().filter(|a| a.verdict.is_open());
        let open: Vec<String> = open.map(ToString::to_string).collect();
        if !open.is_empty() {
            let reason = format!("plate layout checks failed: {}", open.join("; "));
            return Err(refused(plates_needed, answers, reason));
        }
        if plates_needed > 1 {
            let others = plates.iter().zip(1..).skip(1);
            let overflow: Vec<String> = others
                .map(|(laid, plate)| {
                    let name = |l: &Laid| set.pieces[l.piece].name.as_str();
                    let names: Vec<&str> = laid.iter().map(name).collect();
                    format!("{} (plate {plate})", names.join(", "))
                })
                .collect();
            let reason = format!(
                "the selected parts require {plates_needed} plates and do not fit on one plate (overflowed: {})",
                overflow.join(", ")
            );
            return Err(refused(plates_needed, answers, reason));
        }

        let laid = plates.iter().next().expect("a layout has a plate");
        let mut project_parts = Vec::with_capacity(laid.len());
        let mut parts = Vec::with_capacity(laid.len());
        for l in laid {
            let (piece, input) = (&set.pieces[l.piece], &inputs[l.piece]);
            let bodies = piece.file_bodies().map_err(|f| input.bad(f))?;
            let label = |slot| (slots.name(slot), slots.color(slot));
            let bodies = bodies.into_iter().map(|b| b.labeled(label)).collect();
            project_parts.push(
                piece
                    .part_for_file(bodies, l.spot)
                    .map_err(|f| input.bad(f))?,
            );
            let placed = piece.lying.moved(l.spot.map()).step("plate");
            let bounds = placed.map_err(|f| input.bad(f))?.bounds();
            let center = bounds.center();
            parts.push(PlacedPlatePart {
                name: piece.name.clone(),
                source: input.source_label.clone(),
                source_part: input.source_part.clone(),
                renamed: piece.name.as_str() != input.source_part,
                plate: l.spot.plate,
                spot_mm: [settled(center.x), settled(center.y)],
                rotation_deg: match l.spot.turn {
                    Turn::None => 0.0,
                    Turn::Quarter => 90.0,
                },
                size: bounds.size().into(),
                volume: Volume::mm3(piece.lying.volume()),
                filaments: slots.used_by(piece),
                idle_slot: input.idle_slot(),
                wall_loops: piece.options.walls,
                infill: piece.options.infill,
                supports: piece.options.supports,
                brim: piece.options.brim,
            });
        }

        let bed = printer.bed();
        let bed = print::Bed::new(bed.width.in_mm(), bed.depth.in_mm()).map_err(bad)?;
        let plate = print::Plate::of_parts(1, project_parts).map_err(bad)?;
        let id = PartId::from(&Name::new("combined-plate").expect("valid plate id"));
        let project = Project::new(id, bed, vec![plate])
            .map_err(|f| refused(1, answers.clone(), f.to_string()))?;

        Ok(Self {
            title: title.to_owned(),
            printer: printer.clone(),
            set,
            plates,
            project,
            parts,
            answers,
        })
    }

    /// Generates the combined OrcaSlicer-compatible `.3mf` file bytes with all per-part settings preserved
    pub fn threemf(&self) -> SdkResult<Vec<u8>> {
        Ok(self.project.project_file()?.bytes().to_vec())
    }

    /// Generates the self-contained interactive 3D HTML viewer showing the combined plate
    pub fn viewer(&self) -> SdkResult<String> {
        plate_viewer(&self.title, &self.printer, &self.set, &self.plates)
    }

    /// Renders a PNG picture of the combined plate on the printer's bed
    pub fn picture(&self) -> SdkResult<PlatePicture> {
        let laid = self
            .plates
            .iter()
            .next()
            .expect("a combined plate has plate 1");
        plate_picture(&self.title, &self.printer, &self.set, laid)
    }

    /// All placed parts on the plate, in output order
    pub fn parts(&self) -> &[PlacedPlatePart] {
        &self.parts
    }

    /// All layout check answers (bed bounds, margins, blocked areas, plate gaps)
    pub fn answers(&self) -> &[Answer] {
        &self.answers
    }

    /// Layout warnings (such as a brim reaching into a bed margin or tight spacing)
    pub fn warnings(&self) -> impl Iterator<Item = &Answer> {
        self.answers.iter().filter(|a| a.is_warning)
    }
}

/// Reads the settings of a part, or tells each one that it does not understand
fn options_of(
    settings: &BTreeMap<PrintSetting, String>,
) -> std::result::Result<PartOptions, Vec<String>> {
    fn set<T>(own: &mut Option<T>, value: Option<T>) -> bool {
        *own = value;
        own.is_some()
    }
    let is_on = |text| match text {
        "0" | "false" => Some(false),
        "1" | "true" => Some(true),
        _ => None,
    };
    let mut options = PartOptions::default();
    let (mut supports, mut from_bed, mut brim, mut width) = (None, None, None, None);
    let mut issues = Vec::new();
    for (setting, value) in settings {
        let text = value.trim();
        let is_known = match setting {
            PrintSetting::WallLoops => {
                let walls = text.parse().ok().and_then(|n| WallLoops::new(n).ok());
                set(&mut options.walls, walls)
            }
            PrintSetting::InfillDensity => {
                let percent = text.strip_suffix('%').unwrap_or(text).trim_end();
                let infill = percent.parse().ok().and_then(|n| Infill::percent(n).ok());
                set(&mut options.infill, infill)
            }
            PrintSetting::Support => set(&mut supports, is_on(text)),
            PrintSetting::SupportOnBedOnly => set(&mut from_bed, is_on(text)),
            PrintSetting::BrimType => {
                let kind = match text {
                    "outer_only" => Some(Brim::On),
                    "auto_brim" => Some(Brim::Auto),
                    "no_brim" => Some(Brim::Off),
                    _ => None,
                };
                set(&mut brim, kind)
            }
            PrintSetting::BrimWidth => {
                let wide = text.parse().ok().map(|w| Brim::Width(Length::mm(w)));
                set(&mut width, wide.filter(|w| check_brim(*w).is_ok()))
            }
        };
        if !is_known {
            issues.push(format!("{}={value:?}", setting.key()));
        }
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    let told = |setting: PrintSetting| {
        let value = settings.get(&setting).map_or("nothing", String::as_str);
        format!("{}={value}", setting.key())
    };
    options.supports = match (supports, from_bed) {
        (None, None) => None,
        (Some(false), None | Some(false)) => Some(Supports::Off),
        (Some(true), Some(false)) => Some(Supports::Everywhere),
        (Some(true), Some(true)) => Some(Supports::FromBed),
        // the slicer's profile would decide where supports may stand
        (Some(true), None) | (None, Some(_)) | (Some(false), Some(true)) => {
            let (own, other) = (PrintSetting::SupportOnBedOnly, PrintSetting::Support);
            issues.push(format!("{} with {}", told(own), told(other)));
            None
        }
    };
    options.brim = match (brim, width) {
        (brim, None) => brim,
        (Some(Brim::On), width) => width,
        (_, Some(_)) => {
            let (own, other) = (PrintSetting::BrimWidth, PrintSetting::BrimType);
            issues.push(format!("{} with {}", told(own), told(other)));
            None
        }
    };
    if issues.is_empty() {
        Ok(options)
    } else {
        Err(issues)
    }
}

/// Sanitizes an arbitrary 3MF or file stem name into a valid FerusCAD [`Name`] string
pub(crate) fn sanitize_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_NAME_LEN));
    let mut last_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        return "part".to_owned();
    }
    if !out.as_bytes()[0].is_ascii_lowercase() {
        out = format!("p-{out}");
    }
    if out.len() > MAX_NAME_LEN {
        out.truncate(MAX_NAME_LEN);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

/// Names that are all different
#[derive(Default)]
struct Names {
    used: BTreeSet<String>,
    /// The last number behind each name
    last: BTreeMap<String, usize>,
}

impl Names {
    /// The name itself, or the next number behind it if it is taken
    fn take(&mut self, base: &str) -> Name {
        if self.used.insert(base.to_owned()) {
            self.last.insert(base.to_owned(), 1);
            return Name::new(base).expect("the name is clean");
        }
        self.number(base)
    }

    fn number(&mut self, base: &str) -> Name {
        let last = self.last.entry(base.to_owned()).or_default();
        loop {
            *last += 1;
            let end = format!("-{last}");
            let start = &base[..base.len().min(MAX_NAME_LEN - end.len())];
            let name = format!("{}{end}", start.trim_end_matches('-'));
            if self.used.insert(name.clone()) {
                return Name::new(&name).expect("the name is clean");
            }
        }
    }
}

/// Names for all parts. Equal ones get the name of their file in front, and a number behind them if
/// these are equal too
fn plate_names(parts: &[PlatePart]) -> Vec<Name> {
    let plain = parts.iter().map(|p| sanitize_name(&p.source_part));
    let plain: Vec<String> = plain.collect();
    let long = parts.iter().zip(&plain);
    let long = long.map(|(p, own)| sanitize_name(&format!("{}-{own}", p.source_stem)));
    let long: Vec<String> = long.collect();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for name in plain.iter().chain(&long) {
        *counts.entry(name).or_default() += 1;
    }
    let mut own_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for name in &plain {
        *own_counts.entry(name).or_default() += 1;
    }
    let mut names = Names::default();
    // names that stay as they are come first, so that no other part takes them
    let mut given: Vec<Option<Name>> = plain
        .iter()
        .map(|own| (own_counts[&**own] == 1).then(|| names.take(own)))
        .collect();
    for (given, long) in given.iter_mut().zip(&long) {
        if given.is_none() && counts[&**long] == 1 {
            *given = Some(names.take(long));
        }
    }
    let all = given.into_iter().zip(&plain);
    all.map(|(given, own)| given.unwrap_or_else(|| names.number(own)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names_of(parts: &[[&str; 2]]) -> Vec<String> {
        let part = |[stem, name]: &[&str; 2]| PlatePart {
            source_label: format!("{stem}.3mf"),
            source_stem: (*stem).to_owned(),
            source_part: (*name).to_owned(),
            kind: PlatePartKind::ThreeMf {
                bodies: Vec::new(),
                options: Box::default(),
            },
        };
        let parts: Vec<PlatePart> = parts.iter().map(part).collect();
        plate_names(&parts).iter().map(Name::to_string).collect()
    }

    #[test]
    fn names_of_files_become_names_of_parts() {
        assert_eq!(sanitize_name("Clip_A (v2)"), "clip-a-v2");
        assert_eq!(sanitize_name("123-part"), "p-123-part");
        assert_eq!(sanitize_name("___"), "part");
        assert!(Name::new(&sanitize_name(&"a".repeat(80))).is_ok());
    }

    #[test]
    fn equal_names_get_their_file_and_then_a_number() {
        let names = names_of(&[["alpha", "clip"], ["beta", "clip"], ["gamma", "spacer"]]);
        assert_eq!(names, ["alpha-clip", "beta-clip", "spacer"]);
        let names = names_of(&[["alpha", "clip"], ["alpha", "clip"]]);
        assert_eq!(names, ["clip-1", "clip-2"]);
        let names = names_of(&[["a", "clip"], ["b", "clip"], ["c", "a-clip"]]);
        assert_eq!(names, ["clip-1", "b-clip", "a-clip"]);
    }
}
