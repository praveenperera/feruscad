//! Objects of a 3MF file with all that a slicer needs to print them the same way on another plate
//!
//! Whatever the file says is looked up in one table, [`fate`]. What cannot come along is a loss, and
//! an object with a loss is never given back

mod audit;
mod config;

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::num::NonZeroU8;

use feruscad_kernel::{Color, check_budget};
use thiserror::Error;

use crate::colored::ColoredMesh;
use crate::error::{ImportError, ImportErrorKind};
use crate::text::{MOST_BYTES, check_length};
use crate::xml::Element;

use super::archive::Archive;
use super::build::{Build, Seen, SeenMesh, first_name};
use super::fate::{At, Fate, fate};
use super::model::{Paint, PaintNumber, Shape};
use super::names::Names;
use super::{SLICER_NAMES, models, start_of, text_of};

use audit::{Audit, Brush};
use config::Config;

pub use super::fate::PrintSetting;

/// Most objects that are taken from one file, which is what a plate holds
const MOST_OBJECTS: usize = 1000;
/// Most meshes that are taken from one file
const MOST_BODIES: usize = 10_000;
/// Most losses that are told one by one
const MOST_TOLD: usize = 8;
/// Most names that are listed when none fits
const MOST_NAMES: usize = 50;
/// Longest text that tells a loss
const LONGEST_LOSS: usize = 600;
/// Longest name of a filament, which each mesh has for itself
const LONGEST_FILAMENT: usize = 100;

/// An object of the build of a 3MF file that can be written again without a loss
#[derive(Clone, Debug)]
pub struct ThreeMfPrint {
    /// The name in the file, or one made of the name of the file
    pub name: String,
    /// What somebody chose for the whole object, as the file has it
    pub settings: BTreeMap<PrintSetting, String>,
    /// Its meshes, at least one
    pub bodies: Vec<ThreeMfBody>,
}

/// A mesh of an object, in millimeters and at its place on the bed
#[derive(Clone, Debug)]
pub struct ThreeMfBody {
    /// The name in the file, or the one of the object
    pub name: String,
    /// Its triangles
    pub mesh: ColoredMesh,
    /// What it prints with
    pub filament: BodyFilament,
    /// Another filament slot that the file gives to the only mesh of an object, where a slicer takes
    /// the slot of the object
    pub idle_slot: Option<NonZeroU8>,
}

/// What a mesh prints with
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodyFilament {
    /// The file says nothing, so a slicer takes its first filament
    Unnamed,
    /// All of it in one filament
    One(SlotFilament),
    /// Faces in several filaments
    Faces {
        /// The filament of the inside, and then those of painted faces
        filaments: Vec<SlotFilament>,
        /// The place in `filaments` for each triangle
        of: Vec<usize>,
    },
}

impl BodyFilament {
    /// All of them, the one of the inside first
    pub fn filaments(&self) -> &[SlotFilament] {
        match self {
            Self::Unnamed => &[],
            Self::One(own) => std::slice::from_ref(own),
            Self::Faces { filaments, .. } => filaments,
        }
    }
}

/// A filament slot and what the file says about what is in it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotFilament {
    /// The number of the slot, from 1 to 32
    pub slot: NonZeroU8,
    /// The name of the filament, if the file has one
    pub name: Option<String>,
    /// Its color, if the file has one
    pub color: Option<Color>,
}

impl SlotFilament {
    fn new(slot: NonZeroU8, paint: Option<&Paint>) -> Result<Self, String> {
        let name = paint.map(|p| &p.name).filter(|n| !n.is_empty());
        if let Some(name) = name.filter(|n| n.len() > LONGEST_FILAMENT) {
            return Err(format!(
                "the filament of slot {slot} is called {}, and its name may have {LONGEST_FILAMENT} bytes",
                quoted(name)
            ));
        }
        Ok(Self {
            slot,
            name: name.cloned(),
            color: paint.map(|p| p.color),
        })
    }
}

/// What of a file cannot come along. Each thing is told once, and only the first few are
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Losses {
    told: Vec<String>,
    has_more: bool,
}

impl Losses {
    fn add(&mut self, mut text: String) {
        if text.len() > LONGEST_LOSS {
            text.truncate(text.floor_char_boundary(LONGEST_LOSS));
            text.push_str("...");
        }
        if self.told.contains(&text) {
            return;
        }
        if self.told.len() < MOST_TOLD {
            self.told.push(text);
        } else {
            self.has_more = true;
        }
    }

    fn extend(&mut self, others: &Self) {
        others.told.iter().for_each(|text| self.add(text.clone()));
        self.has_more |= others.has_more;
    }

    fn is_empty(&self) -> bool {
        self.told.is_empty()
    }

    /// A line for each, and one more when there are others
    pub fn lines(&self) -> Vec<String> {
        let more = self.has_more.then(|| "and more".to_owned());
        self.told.iter().cloned().chain(more).collect()
    }
}

impl fmt::Display for Losses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.lines().join("; "))
    }
}

/// Why the objects of a file are not given back
#[derive(Clone, Debug, Error)]
pub enum PartsError {
    /// The file cannot be read
    #[error(transparent)]
    File(#[from] ImportError),
    /// No object has the name that was asked for
    #[error("no object has this name")]
    Unknown {
        /// The names of the first objects
        available: Vec<String>,
    },
    /// Several objects have the name that was asked for
    #[error("{count} objects have this name")]
    Several {
        /// How many
        count: usize,
    },
    /// Something that the file asks for would be lost
    #[error("{losses}")]
    Lost {
        /// The name of the object that it is about, or none for all of the file
        object: Option<String>,
        /// What would be lost
        losses: Losses,
    },
}

/// Reads the objects that a 3MF file places on its plates, or only the one named `wanted`. Objects
/// without a name are called after `stem`
///
/// Fails with [`PartsError::Lost`] when the file says anything about these objects that is neither in
/// a [`ThreeMfPrint`] nor known to have no part in the print
pub fn read_threemf_parts(
    data: &[u8],
    stem: &str,
    wanted: Option<&str>,
) -> Result<Vec<ThreeMfPrint>, PartsError> {
    check_length(data)?;
    let mut archive = Archive::open_within(data, MOST_BYTES)?;
    let start = start_of(&mut archive)?;
    let mut audit = Audit::new(start.clone());
    let models = models(&mut archive, &start, &mut audit)?;
    let (names, config) = match archive.read(SLICER_NAMES)? {
        Some(data) => {
            let text = text_of(&data)?;
            let both = Names::read(text).and_then(|names| Ok((names, Config::read(text)?)));
            both.map_err(|e| e.in_file(SLICER_NAMES))?
        }
        None => Default::default(),
    };
    let first = &models[&start];
    let mut shapes = first.objects.iter().map(|(_, o)| &o.shape);
    if first.items.is_empty() && shapes.any(|s| matches!(s, Shape::Group(_))) {
        let mut losses = Losses::default();
        losses.add("its build has no items, so the file does not say where its objects made of components go. Place them in the slicer".into());
        let object = None;
        return Err(PartsError::Lost { object, losses });
    }
    let seen = Build::new(&models, &names).seen(&start)?;
    let tops: Vec<&[Seen<'_>]> = seen.chunk_by(|a, b| a.top == b.top).collect();
    if tops.is_empty() {
        return Err(ImportError::from(ImportErrorKind::Empty).into());
    }

    let title = |own: &[Seen<'_>]| {
        let first = &own[0];
        let label = names.objects.get(&first.number);
        let label = label.map_or("", |l| l.name.as_str());
        match first_name([&first.object.name, label, first.name]) {
            "" if tops.len() == 1 => stem.to_owned(),
            "" => format!("{stem}-{}", first.top + 1),
            name => name.to_owned(),
        }
    };
    let chosen: Vec<&[Seen<'_>]> = match wanted {
        None => tops.clone(),
        Some(wanted) => {
            let is_it = |own: &&[Seen<'_>]| title(own) == wanted;
            tops.iter().copied().filter(is_it).collect()
        }
    };
    match (wanted, chosen.len()) {
        (Some(_), 0) => {
            let available = tops.iter().take(MOST_NAMES).map(|own| title(own));
            return Err(PartsError::Unknown {
                available: available.collect(),
            });
        }
        (Some(_), count @ 2..) => return Err(PartsError::Several { count }),
        (None, MOST_OBJECTS..) if chosen.len() > MOST_OBJECTS => {
            let most = MOST_OBJECTS;
            return Err(ImportError::from(ImportErrorKind::TooMany { most }).into());
        }
        _ => {}
    }

    let mut losses = audit.file.clone();
    losses.extend(&config.losses);
    let known: HashSet<String> = models.keys().map(|p| p.to_ascii_lowercase()).collect();
    for name in archive.names() {
        let path = name.to_ascii_lowercase();
        let is_folder = name.ends_with('/');
        let is_known = known.contains(&path) || fate(At::Archive, &path).is_some();
        if !is_known && !(is_folder && archive.read(&name)?.is_some_and(|d| d.is_empty())) {
            losses.add(format!("the file {}", quoted(&name)));
        }
    }
    let roots: HashSet<usize> = tops.iter().map(|own| own[0].number).collect();
    for (number, _) in config.objects.iter().filter(|(_, o)| o.says_something()) {
        if !roots.contains(number) {
            losses.add(format!(
                "the settings of object {number}, which the file does not place by itself"
            ));
        }
    }
    if !losses.is_empty() {
        let object = None;
        return Err(PartsError::Lost { object, losses });
    }

    let mut room = MOST_BODIES;
    let mut out = Vec::with_capacity(chosen.len());
    for own in chosen {
        check_budget().map_err(ImportError::from)?;
        let name = title(own);
        let mut losses = Losses::default();
        let print = print_of(name.clone(), own, &audit, &config, &mut room, &mut losses)?;
        if !losses.is_empty() {
            let object = Some(name);
            return Err(PartsError::Lost { object, losses });
        }
        out.push(print);
    }
    Ok(out)
}

/// One object with all that is said about it. It may only be used when there are no `losses`
fn print_of(
    name: String,
    own: &[Seen<'_>],
    audit: &Audit,
    config: &Config,
    room: &mut usize,
    losses: &mut Losses,
) -> Result<ThreeMfPrint, ImportError> {
    let (top, number) = (own[0].top, own[0].number);
    if let Some(item) = audit.items.get(top) {
        losses.extend(item);
    }
    let plates = config.plates.iter();
    for plate in plates.filter(|p| p.objects.is_empty() || p.objects.contains(&number)) {
        losses.extend(&plate.losses);
    }
    let mut settings = BTreeMap::new();
    if let Some(said) = config.objects.get(&number) {
        losses.extend(&said.losses);
        settings.clone_from(&said.settings);
        let meshes = own.iter().filter(|s| s.mesh.is_some());
        let meshes: HashSet<usize> = meshes.map(|s| s.number).collect();
        for part in said.slots.iter().filter(|part| !meshes.contains(part)) {
            losses.add(format!(
                "the filament slot of part {part}, which is no mesh of the object"
            ));
        }
    }
    let mut bodies = Vec::new();
    for seen in own {
        let found = audit.objects.get(&(seen.file.clone(), seen.number));
        if let Some(found) = found {
            losses.extend(&found.losses);
        }
        let Some(mesh) = &seen.mesh else {
            continue;
        };
        let body = first_name([seen.name, &name]);
        if !seen.object.is_solid {
            losses.add(format!(
                "{} is a support or the like and no model",
                quoted(body)
            ));
            continue;
        }
        *room = room
            .checked_sub(1)
            .ok_or(ImportErrorKind::TooMany { most: MOST_BODIES })?;
        let (triangles, kept) = mesh.placed()?;
        if triangles.is_empty() {
            continue;
        }
        let brushes = found.map_or(&[][..], |f| &f.brushes);
        match filament_of(mesh, &kept, brushes) {
            Ok(filament) => bodies.push(ThreeMfBody {
                name: body.to_owned(),
                mesh: triangles.finish()?,
                filament,
                idle_slot: mesh.idle_slot,
            }),
            Err(why) => losses.add(format!("body {}: {why}", quoted(body))),
        }
    }
    if bodies.is_empty() && losses.is_empty() {
        losses.add("it has no triangles".into());
    }
    Ok(ThreeMfPrint {
        name,
        settings,
        bodies,
    })
}

/// What the triangles of one slot say about its filament
#[derive(Clone, Default)]
struct Shown<'a> {
    paint: Option<&'a Paint>,
    is_used: bool,
}

/// Finds the filaments of a mesh by their slots. `kept` has the numbers of its triangles
///
/// Colors tell what is in a slot and never which one it is, as two slots may hold the same color.
/// Fails with what would be lost
fn filament_of(
    mesh: &SeenMesh<'_>,
    kept: &[usize],
    brushes: &[Option<Brush>],
) -> Result<BodyFilament, String> {
    let look = mesh.appearance();
    let default = mesh.default_paint();
    if look.non_plain {
        return Err("its texture or list of mixed materials".into());
    }
    if look.gradients {
        return Err("colors that change within a triangle".into());
    }
    if look.transparent || default.is_some_and(|p| p.transparent) {
        return Err("a color that is not solid".into());
    }

    let mut shown: BTreeMap<Option<NonZeroU8>, Shown<'_>> = BTreeMap::new();
    shown.entry(mesh.slot).or_default();
    let (mut has_bare, mut has_colored) = (false, false);
    let mut last: Option<(PaintNumber, Option<&Paint>)> = None;
    for &i in kept {
        let t = &mesh.triangles()[i];
        let brush = brushes.get(i).copied().flatten();
        let paint = match (t.paint, last) {
            (Some(number), Some((known, paint))) if known == number => paint,
            (Some(number), _) => {
                let paint = mesh.paint(t);
                last = Some((number, paint));
                paint
            }
            (None, _) => None,
        };
        let (slot, paint) = match brush {
            // the color of the object is the one of its own slot
            Some(brush) => (Some(brush.slot), paint.filter(|_| brush.has_color)),
            None => {
                has_bare |= paint.is_none();
                has_colored |= paint.is_some();
                (mesh.slot, paint)
            }
        };
        let own = shown.entry(slot).or_default();
        own.is_used = true;
        own.paint = match (own.paint, paint) {
            (Some(a), Some(b)) if a != b => match (slot, a.color == b.color) {
                (_, true) if a.name.is_empty() => Some(b),
                (_, true) if b.name.is_empty() => Some(a),
                (Some(slot), _) => {
                    return Err(format!(
                        "it shows {} and {}, and both have filament slot {slot}. Of the files of `feruscad export` only the one named after the design has the slots of painted faces",
                        told(a),
                        told(b)
                    ));
                }
                (None, _) => Some(a),
            },
            (known, new) => known.or(new),
        };
    }

    let Some(slot) = mesh.slot else {
        let idle = mesh.idle_slot.map_or_else(String::new, |n| {
            format!(", as slot {n} of the only mesh does not count and the object has none")
        });
        if let Some(paint) = shown[&None].paint.or(default) {
            return Err(format!(
                "its color {} has no filament slot{idle}, and OrcaSlicer would print it in the first filament. Give it a slot, as `filament: filament(slot: 2, ...)` does in a .fcad file, or export it without colors. Of the files of `feruscad export` take the one named after the design",
                told(paint)
            ));
        }
        if shown.len() > 1 {
            return Err(format!(
                "it has painted faces and no filament slot for the rest{idle}. Choose a filament for it in the slicer or the model"
            ));
        }
        return Ok(BodyFilament::Unnamed);
    };
    if has_bare && has_colored {
        return Err("only some of its faces have a color".into());
    }
    let own = shown.remove(&Some(slot)).unwrap_or_default();
    let own = own.paint.or(default.filter(|_| !own.is_used));
    let mut filaments = vec![SlotFilament::new(slot, own)?];
    if shown.is_empty() {
        return Ok(BodyFilament::One(filaments.remove(0)));
    }
    let others = shown
        .iter()
        .filter_map(|(slot, own)| Some(((*slot)?, own.paint)));
    for (slot, paint) in others {
        filaments.push(SlotFilament::new(slot, paint)?);
    }
    let place = |&i: &usize| {
        let slot = brushes.get(i).copied().flatten().map_or(slot, |b| b.slot);
        let mut all = filaments.iter();
        all.position(|f| f.slot == slot).unwrap_or_default()
    };
    Ok(BodyFilament::Faces {
        of: kept.iter().map(place).collect(),
        filaments,
    })
}

/// A color with its name for a person
fn told(paint: &Paint) -> String {
    if paint.name.is_empty() {
        paint.color.to_string()
    } else {
        format!("{} {}", quoted(&paint.name), paint.color)
    }
}

/// A text of a file in quotes, and only the start of a long one
fn quoted(text: &str) -> String {
    const MOST: usize = 100;
    match text.floor_char_boundary(MOST) {
        end if end < text.len() => format!("{:?}...", &text[..end]),
        _ => format!("{text:?}"),
    }
}

/// Looks up an element and its attributes and tells whether what is in the element counts too
fn judge(
    e: &Element<'_>,
    element: At<'_>,
    keys: At<'_>,
    mut lose: impl FnMut(String),
) -> Result<bool, ImportError> {
    let name = e.name();
    match fate(element, name) {
        Some(Fate::Carried) => {}
        Some(_) => return Ok(false),
        None => {
            lose(format!("<{name}>"));
            return Ok(false);
        }
    }
    for key in e.keys() {
        // each file chooses the prefixes of extensions itself
        let plain = match key.split_once(':') {
            Some(("xmlns", _)) => "xmlns",
            Some((_, "UUID" | "uuid")) => "UUID",
            Some((_, "path")) => "path",
            _ => key,
        };
        match fate(keys, plain) {
            Some(Fate::Checked(is_fine)) => {
                let value = e.text(key)?.unwrap_or_default();
                if !is_fine(&value) {
                    lose(format!("{key}={} of <{name}>", quoted(&value)));
                }
            }
            Some(_) => {}
            None => lose(format!("{key} of <{name}>")),
        }
    }
    Ok(true)
}
