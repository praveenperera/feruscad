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
    /// A unit made of base units
    UNIT = "fd79a7f8d2118f09c0005a9a2378d04f";
    /// Base unit of lengths
    LENGTH = "bc204162d2119b0b60006ab760fec3b0";
    /// Base unit that a length is typed in
    METRE = "f579a7f8d2118f09c0005a9a2378d04f";
    /// Name of something in the browser
    LABEL = "2ba4482bd2115864600074b79b49ebb0";
    /// The end of the history
    END = "24fd418fd211ac6e00082aab32a3dc09";
    /// Points at an entity of a kernel body
    KERNEL_LINK = "21750fccd1112780e38619962259017a";
    /// A kernel stream
    KERNEL = "5c5945f6d5113313100060a6bba647b5";
    /// The states that a kernel stream can go back to
    HISTORY = "d5088bf77546a3443532fa8e4d94abf5";
    /// One of those states
    STATE = "570478099846fad4d34fc9be9d74492c";
    /// Identity of a body over the whole history
    BODY = "474d8790d011f8d10008cabc0663dc09";
    /// Names of faces, edges and corners by number
    NAME_TABLE = "4220e9ccd111c5710008a7ba32a3dc09";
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
    /// Results by feature
    RESULTS = "24af8a125e4632dfe3f0509dc05b0cca";
    /// A straight line in space
    AXIS = "896cf08ed1113c0460007cb801f31bb0";
    /// A plane
    PLANE = "42df52ced011d0d20008ccbc0663dc09";
}
