//! Classes of the records that this trial writes, in stored byte order

use crate::bytes::Id;

macro_rules! classes {
    ($($(#[$doc:meta])* $name:ident = $hex:literal;)*) => { $($(#[$doc])* pub const $name: Id = Id::hex($hex);)* };
}

classes! {
    /// Owner of the history and of the parameter table
    ROOT = "164d8790d011f8d10008cabc0663dc09";
    /// All parameters by name
    TABLE = "634d8790d011f8d10008cabc0663dc09";
    /// A parameter
    PARAMETER = "264d8790d011f8d10008cabc0663dc09";
    /// A number in the formula of a parameter
    NUMBER = "047aa7f8d2118f09c0005a9a2378d04f";
    /// A unit made of base units
    UNIT = "fd79a7f8d2118f09c0005a9a2378d04f";
    /// Base unit of lengths
    LENGTH = "bc204162d2119b0b60006ab760fec3b0";
    /// Base unit that a length is typed in
    METRE = "f579a7f8d2118f09c0005a9a2378d04f";
    /// Base unit of angles
    ANGLE = "f0cd305cd2113f0d60006ab760fec3b0";
    /// Base unit that an angle is typed in
    DEGREE = "f6cd305cd2113f0d60006ab760fec3b0";
    /// Name of something in the browser
    LABEL = "2ba4482bd2115864600074b79b49ebb0";
    /// The end of the history
    END = "24fd418fd211ac6e00082aab32a3dc09";
    /// A sketch
    SKETCH = "114d8790d011f8d10008cabc0663dc09";
    /// Where a sketch lies
    TRANSFORM = "184d8790d011f8d10008cabc0663dc09";
    /// A direction
    DIRECTION = "40df52ced011d0d20008ccbc0663dc09";
    /// A point in a sketch
    POINT = "35df52ced011d0d20008ccbc0663dc09";
    /// A line in a sketch
    LINE = "3adf52ced011d0d20008ccbc0663dc09";
    /// Number of a sketch entity that survives edits
    ENTITY_LINK = "154d8790d011f8d10008cabc0663dc09";
    /// Two points at one place
    COINCIDENT = "944d8790d011f8d10008cabc0663dc09";
    /// A line along x
    HORIZONTAL = "984d8790d011f8d10008cabc0663dc09";
    /// A line along y
    VERTICAL = "994d8790d011f8d10008cabc0663dc09";
    /// A point that stays
    FIX = "b07b170fd11196e680006fb1e13554c7";
    /// A dimension between two points
    DISTANCE = "58850511d211e39560000cb38932edb0";
    /// A dimension along x
    ACROSS = "00c0ac00d1115fe0800066b1e13554c7";
    /// A dimension along y
    UP = "40ff8336d1115fe0800066b1e13554c7";
    /// A step of the history
    FEATURE = "914d8790d011f8d10008cabc0663dc09";
    /// New body, cut, join or common part
    PART_OPERATION = "28be9a72d111440900084eba32a3dc09";
    /// How far a feature goes
    EXTENT = "297d6392d1113cb9000831bd0663dc09";
    /// Kind of a hole
    HOLE_FORM = "117ccd43d2119658a00021803603c8c9";
    /// Kind of a fillet
    FILLET_FORM = "2788f278c54dd7be4313b3986039b52e";
    /// A choice of an extrusion that nobody has explained
    EXTRUSION_CHOICE = "7339fdce7a4e4011bee343897908ba92";
    /// A flag
    FLAG = "284d8790d011f8d10008cabc0663dc09";
    /// Outlines that a feature takes
    PATCH = "91739422d11107cf000835bd0663dc09";
    /// One outline of a sketch
    PROFILE = "3b2477a4d1118f96000826bd0663dc09";
    /// Points at an entity of a kernel body
    KERNEL_LINK = "21750fccd1112780e38619962259017a";
    /// A kernel stream
    KERNEL = "5c5945f6d5113313100060a6bba647b5";
    /// Dimensions that a feature shows
    FEATURE_DIMENSIONS = "71f23ed8d2115094a00049803603c8c9";
    /// One dimension that a feature shows
    FEATURE_DIMENSION = "b1377779d2116794a00049803603c8c9";
    /// Bodies that a feature changes
    BODIES = "ae70680ed14a1e86d76248b03c2a96e1";
    /// Identity of a body over the whole history
    BODY = "474d8790d011f8d10008cabc0663dc09";
    /// Points that holes are drilled at
    CENTERS = "b1226593d2115359a00021803603c8c9";
    /// All edge sets of a fillet
    EDGE_SETS = "dae9481bd211dc2c00083eab1b14dc09";
    /// Edges with one radius
    EDGE_SET = "1641d6aad211db2c00083eab1b14dc09";
    /// Edges
    EDGES = "514d8790d011f8d10008cabc0663dc09";
    /// One chosen edge
    EDGE = "82695c37d111516b0008a1ba32a3dc09";
    /// How the edges were chosen
    EDGE_CHOICE = "4a374949d211001d00083bab1b14dc09";
    /// What an edge is recognised by after a change
    EDGE_NAME = "534d8790d011f8d10008cabc0663dc09";
    /// A part or a subassembly placed in an assembly
    OCCURRENCE = "604d8790d011f8d10008cabc0663dc09";
    /// Whether an occurrence is fixed or suppressed
    OCCURRENCE_STATE = "614d8790d011f8d10008cabc0663dc09";
    /// Where an occurrence is drawn
    PLACEMENT = "a26371cad011b2d30008bfbb21eddc09";
    /// A constraint between two occurrences
    CONSTRAINT = "47f0864ed111c36c00085cbb0feddc09";
    /// All constraints
    CONSTRAINTS = "7cbc2d57d111be6c00085cbb0feddc09";
    /// One of the two sides of a constraint
    SIDE = "52ce1fb9514f5091de31edb420f04d7f";
    /// Which occurrence a piece of geometry belongs to
    CONTEXT = "e5ae5e37d111e6f46000e5b1f1bc87b0";
    /// A plane
    PLANE = "42df52ced011d0d20008ccbc0663dc09";
    /// Ties a constraint to its parameter
    HOLDER = "e1c68e253d4f5330cc0627af509ee444";
}
