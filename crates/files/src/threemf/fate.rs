//! What becomes of everything that a 3MF file can say when its parts go onto another plate

use std::num::NonZeroU8;

/// A setting of an object that a plate writes again
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrintSetting {
    /// `wall_loops`
    WallLoops,
    /// `sparse_infill_density`
    InfillDensity,
    /// `enable_support`
    Support,
    /// `support_on_build_plate_only`
    SupportOnBedOnly,
    /// `brim_type`
    BrimType,
    /// `brim_width`
    BrimWidth,
}

impl PrintSetting {
    /// Its name in the files of OrcaSlicer
    pub fn key(self) -> &'static str {
        match self {
            Self::WallLoops => "wall_loops",
            Self::InfillDensity => "sparse_infill_density",
            Self::Support => "enable_support",
            Self::SupportOnBedOnly => "support_on_build_plate_only",
            Self::BrimType => "brim_type",
            Self::BrimWidth => "brim_width",
        }
    }
}

/// What the reader does with something that it knows
#[derive(Clone, Copy)]
pub(super) enum Fate {
    /// It is part of what the reader gives back
    Carried,
    /// It is a setting that the reader gives back
    Setting(PrintSetting),
    /// It says nothing about the print. For an element this holds for all that is in it
    Harmless,
    /// It says nothing about the print as long as its value passes
    Checked(fn(&str) -> bool),
}

/// Where in a 3MF file a name stands. Elements of both kinds of XML files share some names
#[derive(Clone, Copy)]
pub(super) enum At<'a> {
    /// A file in the archive, in small letters
    Archive,
    /// An element of a model file inside of another one
    Model(&'a str),
    /// An attribute of an element in a model file
    ModelKey(&'a str),
    /// The name of a `<metadata>` in a model file
    Metadata,
    /// An element of the file with the settings inside of another one
    Config(&'a str),
    /// An attribute of an element in the file with the settings
    ConfigKey(&'a str),
    /// The key of a `<metadata>` inside of an element in the file with the settings
    Entry(&'a str),
}

/// The fate of a name. None is for a name that nobody has thought about, which is refused, so that
/// nothing gets lost without a word
pub(super) fn fate(at: At<'_>, name: &str) -> Option<Fate> {
    use At::{Archive, Config, ConfigKey, Entry, Metadata, Model, ModelKey};
    use Fate::{Carried, Checked, Harmless, Setting};
    use PrintSetting::{BrimType, BrimWidth, InfillDensity, Support, SupportOnBedOnly, WallLoops};
    Some(match (at, name) {
        // the mesh comes first, as it has most of the names
        (ModelKey("vertex"), "x" | "y" | "z") => Carried,
        (ModelKey("triangle"), "v1" | "v2" | "v3" | "pid" | "p1" | "p2" | "p3") => Carried,
        (ModelKey("triangle"), "paint_color") => Checked(|text| brush(text).is_some()),
        (Model("vertices"), "vertex") | (Model("triangles"), "triangle") => Carried,
        (Model("mesh"), "vertices" | "triangles") => Carried,
        (Model("object"), "mesh" | "components") | (Model("components"), "component") => Carried,
        (Model("object" | "item"), "metadatagroup") => Carried,
        (Model("model" | "metadatagroup"), "metadata") => Carried,
        (Model(""), "model") | (Model("model"), "resources" | "build") => Carried,
        (Model("resources"), "object" | "basematerials" | "colorgroup") => Carried,
        (Model("basematerials"), "base") | (Model("colorgroup"), "color") => Carried,
        (Model("build"), "item") => Carried,

        (ModelKey(_), "xmlns" | "xml:lang" | "xml:space" | "UUID") => Harmless,
        (ModelKey("model"), "unit" | "requiredextensions") => Carried,
        // what an extension adds has names of its own, which count
        (ModelKey("model"), "recommendedextensions") => Harmless,
        (ModelKey("metadata"), "name") => Carried,
        (ModelKey("metadata"), "type" | "preserve") => Harmless,
        (ModelKey("object"), "id" | "name" | "type" | "pid" | "pindex") => Carried,
        (ModelKey("object"), "partnumber" | "thumbnail") => Harmless,
        (ModelKey("component" | "item"), "objectid" | "transform" | "path") => Carried,
        (ModelKey("item"), "partnumber") => Harmless,
        (ModelKey("item"), "printable") => Checked(is_on),
        (ModelKey("basematerials" | "colorgroup"), "id") => Carried,
        (ModelKey("base"), "name" | "displaycolor") => Carried,
        (ModelKey("color"), "name" | "color") => Carried,

        (
            Metadata,
            "Application"
            | "OrcaSlicer"
            | "BambuStudio:3mfVersion"
            | "OrcaSlicer:3mfVersion"
            | "PrusaSlicer:3mfVersion"
            | "slic3rpe:Version3mf",
        ) => Harmless,
        (
            Metadata,
            "Title" | "Designer" | "DesignerUserId" | "DesignerCover" | "Description" | "Copyright"
            | "CopyRight" | "License" | "LicenseTerms" | "Rating" | "Region" | "Origin"
            | "CreationDate" | "ModificationDate" | "ProfileTitle" | "ProfileCover"
            | "ProfileDescription" | "ProfileUserId" | "ProfileUserName" | "MakerLab"
            | "MakerLabVersion" | "Thumbnail_Middle" | "Thumbnail_Small",
        ) => Harmless,
        // the marks by which OrcaSlicer opens plates. They may hold settings too
        (Metadata, "orca_published") => Checked(|text| matches!(text.trim(), "0" | "1")),
        (Metadata, "orca_published_keys") => Checked(|text| matches!(text.trim(), "" | "[]")),
        (Metadata, "orca_published_material_keys") => Checked(only_counts_slots),
        (Metadata, "orca_published_config") => Checked(only_counts_filaments),

        (Config(""), "config") | (Config("config"), "object" | "plate") => Carried,
        (Config("object"), "metadata" | "part") | (Config("part"), "metadata") => Carried,
        (Config("plate"), "metadata" | "model_instance") => Carried,
        (Config("model_instance"), "metadata") => Carried,
        // where the parts are in the view of the finished object, and how a mesh was repaired
        (Config("config"), "assemble") | (Config("part"), "mesh_stat") => Harmless,
        (ConfigKey("object"), "id") | (ConfigKey("part"), "id" | "subtype") => Carried,
        (ConfigKey("object"), "auto_drop") => Checked(is_on),
        (ConfigKey("metadata"), "key" | "value") => Carried,
        // OrcaSlicer counts the faces of an object in an entry without a key
        (ConfigKey("metadata"), "type" | "face_count") => Harmless,

        (Entry("object" | "part"), "name" | "extruder") => Carried,
        (Entry("object"), "wall_loops") => Setting(WallLoops),
        (Entry("object"), "sparse_infill_density") => Setting(InfillDensity),
        (Entry("object"), "enable_support") => Setting(Support),
        (Entry("object"), "support_on_build_plate_only") => Setting(SupportOnBedOnly),
        (Entry("object"), "brim_type") => Setting(BrimType),
        (Entry("object"), "brim_width") => Setting(BrimWidth),
        // which file a mesh came from, for loading it again
        (
            Entry("object" | "part"),
            "matrix" | "module" | "source_file" | "source_object_id" | "source_volume_id"
            | "source_offset_x" | "source_offset_y" | "source_offset_z" | "source_in_inches"
            | "source_in_meters",
        ) => Harmless,
        (Entry("plate"), "plater_id" | "plater_name") => Harmless,
        (
            Entry("plate"),
            "thumbnail_file"
            | "thumbnail_no_light_file"
            | "top_file"
            | "pick_file"
            | "pattern_file"
            | "pattern_bbox_file"
            | "gcode_file",
        ) => Harmless,
        (Entry("plate"), "locked") => Checked(|text| matches!(text.trim(), "" | "0" | "false")),
        (Entry("model_instance"), "object_id") => Carried,
        (Entry("model_instance"), "instance_id" | "identify_id") => Harmless,

        (Archive, "[content_types].xml" | "_rels/.rels") => Carried,
        (Archive, "metadata/model_settings.config") => Carried,
        (Archive, path) if path.starts_with("3d/_rels/") && path.ends_with(".rels") => Harmless,
        (Archive, path) if is_picture(path) => Harmless,
        _ => return None,
    })
}

fn is_picture(path: &str) -> bool {
    let is_there = ["metadata/", "thumbnails/"]
        .iter()
        .any(|f| path.starts_with(f));
    is_there
        && [".png", ".jpg", ".jpeg"]
            .iter()
            .any(|end| path.ends_with(end))
}

fn is_on(text: &str) -> bool {
    matches!(text.trim(), "1" | "true")
}

/// A list such as `[{"slot":1}]`, which only says how many filaments there are
fn only_counts_slots(text: &str) -> bool {
    let plain: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(inner) = plain.strip_prefix('[').and_then(|t| t.strip_suffix(']')) else {
        return plain.is_empty();
    };
    let is_slot = |one: &str| {
        let number = one
            .strip_prefix("{\"slot\":")
            .and_then(|t| t.strip_suffix('}'));
        number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    inner.is_empty() || inner.split(',').all(is_slot)
}

/// The config that stands in every file of an export, whose colors only count the filaments
fn only_counts_filaments(text: &str) -> bool {
    text.lines().all(|line| match line.split_once('=') {
        Some((key, value)) => match key.trim() {
            "wipe_tower_rotation_angle" => value.trim() == "0",
            "filament_colour" => value.trim().split(';').all(|color| color == "#FFFFFF"),
            _ => false,
        },
        None => line.trim().is_empty(),
    })
}

/// The filament that a `paint_color` of OrcaSlicer gives to a whole triangle, or `Some(None)` for a
/// triangle without paint. None for strokes that divide the triangle
pub(super) fn brush(text: &str) -> Option<Option<NonZeroU8>> {
    let slot = match text.trim() {
        "" | "0" => return Some(None),
        "4" => 1,
        "8" => 2,
        text => {
            let (digit, first) = match text.strip_suffix("FC") {
                Some(digit) => (digit, 18),
                None => (text.strip_suffix('C')?, 3),
            };
            // F says that another digit follows
            let is_digit = matches!(digit.as_bytes(), [b'0'..=b'9' | b'A'..=b'E']);
            first + u8::from_str_radix(digit, 16).ok().filter(|_| is_digit)?
        }
    };
    Some(NonZeroU8::new(slot))
}
