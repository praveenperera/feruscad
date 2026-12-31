// SPDX-License-Identifier: Apache-2.0
// Assembly record layouts adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c
// Modified for FerusCAD to map Inventor assembly record identifiers into the local class table.
// Upstream codec: cadmpeg-codec-inventor by the cadmpeg contributors.

//! Classes of the records that FerusCAD writes, in stored byte order

use super::bytes::Id;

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
    /// The value of another parameter
    SAME_AS = "057aa7f8d2118f09c0005a9a2378d04f";
    /// The other sign in a formula
    NEGATIVE = "0c7aa7f8d2118f09c0005a9a2378d04f";
    /// Brackets in a formula
    BRACKETS = "0d7aa7f8d2118f09c0005a9a2378d04f";
    /// A sum in a formula
    PLUS = "067aa7f8d2118f09c0005a9a2378d04f";
    /// A difference in a formula
    MINUS = "077aa7f8d2118f09c0005a9a2378d04f";
    /// A product in a formula
    TIMES = "087aa7f8d2118f09c0005a9a2378d04f";
    /// A quotient in a formula
    OVER = "097aa7f8d2118f09c0005a9a2378d04f";
    /// Base unit of plain numbers
    UNITLESS = "22009d5fd2118e09c0005a9a2378d04f";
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
    /// A circle in a sketch
    CIRCLE = "3bdf52ced011d0d20008ccbc0663dc09";
    /// Dimension of a circle
    RADIUS = "00b71b67d11168e0800066b1e13554c7";
    /// Two points at one height
    LEVEL = "c0a3558fd1115ee0800066b1e13554c7";
    /// Two points above each other
    PLUMB = "5052da64d1115ee0800066b1e13554c7";
    /// Two lines of one length
    EQUAL = "e0c281c6d11110e680006eb1e13554c7";
    /// Dimension between two lines
    ANGLE_BETWEEN = "100a0d59d111cae680006fb1e13554c7";
    /// Kind of a chamfer
    CHAMFER_FORM = "3200aa7dd2112b836000f3a89dccefb0";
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
    /// The states that a kernel stream can go back to
    HISTORY = "d5088bf77546a3443532fa8e4d94abf5";
    /// One of those states
    STATE = "570478099846fad4d34fc9be9d74492c";
    /// A body that came to be in a state
    NEW_BODY = "e5a56e76824fc775fd7ca08ce99ca6d3";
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
    /// Names of faces, edges and corners by number
    NAME_TABLE = "4220e9ccd111c5710008a7ba32a3dc09";
    /// Name of a face that an extrusion made
    FACE_NAME = "a5c245062846bbe61da9eda12072ce35";
    /// Name of an edge at the end of an extrusion, or along it
    SWEPT_EDGE_NAME = "1c28b49b02482ca8278b5098fed72ea8";
    /// Name of a corner at the start of an extrusion
    START_CORNER_NAME = "0a82f490d111494a000888ba32a3dc09";
    /// Name of a corner at the end of an extrusion
    END_CORNER_NAME = "08a2042e2d40358fc3a715a2789fb64e";
    /// Default style and material of a part
    DEFAULT_STYLE = "cdecfb11d1116b250008ebbb21eddc09";
    /// How a surface is drawn
    RENDERING_STYLE = "6fd85967d2113878600094b70b02ecb0";
    /// A drawn face
    GRAPHICS_FACE = "a3e99451d2119b2860006ab72c39cdb0";
    /// Styles of a drawn face
    STYLE_COLLECTION = "0786eb48d2110c076000f99ac5361ab0";
    /// All views of a document
    VIEWS = "eac28f32d144c53ef05abeb87d4aabca";
    /// One view of a document
    VIEW = "41a2c29dd211cc99a0002aa976d456c9";
    /// A point in space
    WORK_POINT = "3edf52ced011d0d20008ccbc0663dc09";
    /// A folder of the history
    GROUP = "0913242bd211cc7260007bb79b49ebb0";
    /// The folder of the solid bodies or of the surfaces
    BODY_GROUP = "aa677f3cd74d8a84040c58894ab06552";
    /// A tree of the browser
    TREE = "60359b18d211a50b00086a9a05e5dc09";
    /// What a tree belongs to
    TREE_OWNER = "b0a79cdfd211c00a00086a9a05e5dc09";
    /// All nodes by number
    NODES = "c0bf51b2d2116147a0001580d694c7c9";
    /// A list of nodes that is empty in the control part
    OPEN_NODES = "4a98161bd211ce8f6000bdb72508ebb0";
    /// The node above all others
    TREE_ROOT = "b16a67f7d2111836a0001280d694c7c9";
    /// Node of a step
    FEATURE_NODE = "b26a67f7d2111836a0001280d694c7c9";
    /// Node of a sketch
    SKETCH_NODE = "b06a67f7d2111836a0001280d694c7c9";
    /// Node of a body
    BODY_NODE = "96df1add8f4b6282093074b9bed6c949";
    /// Node of all solid bodies or of all surfaces
    BODIES_NODE = "69f10b244d443861e0b7b0b5516e571c";
    /// Node of a folder
    FOLDER_NODE = "b03add6cd211c062a0001f80d694c7c9";
    /// Node of a plane, an axis or a point at the origin
    WORK_NODE = "8035c750d2119542a0001580d694c7c9";
    /// Node at the end of the history
    END_NODE = "803dd811d2115964a0002080d694c7c9";
    /// Says which step made a state
    STEP_MARK = "fd40003e3b46b8a7d7f6e4ae58f42398";
    /// Results by feature
    RESULTS = "24af8a125e4632dfe3f0509dc05b0cca";
    /// An assembly component occurrence in AmDc
    ASSEMBLY_OCCURRENCE = "604d8790d011f8d10008cabc0663dc09";
    /// Occurrence state flags in AmDc
    OCCURRENCE_STATE = "614d8790d011f8d10008cabc0663dc09";
    /// The record above everything in an assembly
    BROWSER_ROOT = "464d8790d011f8d10008cabc0663dc09";
    /// The place of an occurrence in AmGraphics
    PLACEMENT = "a26371cad011b2d30008bfbb21eddc09";
    /// A constraint between two occurrences
    CONSTRAINT = "47f0864ed111c36c00085cbb0feddc09";
    /// All constraints of an assembly
    CONSTRAINTS = "7cbc2d57d111be6c00085cbb0feddc09";
    /// What a constraint takes from one occurrence
    SIDE = "52ce1fb9514f5091de31edb420f04d7f";
    /// The occurrence that a copy of geometry comes from
    CONTEXT = "e5ae5e37d111e6f46000e5b1f1bc87b0";
    /// The parameter of a constraint
    HOLDER = "e1c68e253d4f5330cc0627af509ee444";
    /// A straight line in space
    AXIS = "896cf08ed1113c0460007cb801f31bb0";
    /// A plane
    PLANE = "42df52ced011d0d20008ccbc0663dc09";
}

/// Marks of the first state with a body, in stored order without [`STEP_MARK`]
pub const MARKS: [Id; 6] = [
    Id::hex("6fe59b80da464a066ead298d9cad495e"),
    Id::hex("f1ecca80c344b146bcf59a809f8bf51b"),
    Id::hex("1846b0e9774789d5022617ae1753978d"),
    Id::hex("5caf700e18487ff6a74a4d82cf3fbce5"),
    Id::hex("5ae165e0c048b7bd72aa4c9639b009d3"),
    Id::hex("9a4847914346a80ee4702fae95fa9f32"),
];
