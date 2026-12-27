use super::{
    bytes::{Id, Writer},
    class,
    records::{Arena, CM, Drawn, LIST, Ref, record_head, refs},
};

/// Name of the only style and of the only view
const DEFAULT: &str = "FerusCAD default";
/// Identifier of the style, assigned by FerusCAD
const STYLE: Id = Id::hex("66657275736361642d7374796c652d31");
/// Red, green, blue and opacity of the light that a surface gives back: all around, straight, shining and its own
const COLORS: [[f32; 4]; 4] = [
    [0.7, 0.72, 0.75, 1.0],
    [0.7, 0.72, 0.75, 1.0],
    [0.2, 0.2, 0.2, 1.0],
    [0.0, 0.0, 0.0, 1.0],
];
const SHININESS: f32 = 16.0;

/// `PmApp`: one style that is the default of the part. It names no material
pub fn app() -> Drawn {
    let mut arena = Arena::default();
    let [default, style] =
        [class::DEFAULT_STYLE, class::RENDERING_STYLE].map(|class| arena.reserve(class));
    let mut w = record_head(default);
    w.u32(0)
        .u32(style.stored())
        .put(&[0; 28])
        .u8(1)
        .u32(0)
        .put(&[0; 8]);
    arena.set(default, w);
    let mut w = record_head(style);
    w.u8(0).u16(0).u16(0).u16(0).u16(0).u32(1).u32(0).u32(0);
    w.text(DEFAULT).text("").u16(0);
    // its label, and three names in a library of materials absent from the file
    w.text(DEFAULT).text("").text("").text("");
    w.u16(0).u16(0).put(&STYLE.0);
    for value in COLORS.into_iter().flatten().chain([SHININESS]) {
        w.put(&value.to_le_bytes());
    }
    arena.set(style, w);
    arena.finish()
}

/// `FWxDesignView`: one view that hides nothing
pub fn views() -> Drawn {
    let mut arena = Arena::default();
    let [views, view] = [class::VIEWS, class::VIEW].map(|class| arena.reserve(class));
    let mut w = record_head(views);
    refs(&mut w, LIST, &[view]);
    w.text(DEFAULT);
    arena.set(views, w);
    let mut w = record_head(view);
    w.text(DEFAULT);
    refs(&mut w, LIST, &[]);
    arena.set(view, w);
    arena.finish()
}
/// Highest byte of the flags of a drawn face. The low half has other values too, which nobody has explained
pub const FACE: u32 = 0x4500_0000;
/// The same of a drawn edge
pub const EDGE: u32 = 0x5100_0000;
/// `PmGRx`: each face and each edge with the box around it and the number that leads to it in the solid
pub fn graphics(kernel: &super::kernel::Kernel) -> Drawn {
    let mut arena = Arena::default();
    // an empty collection says that the face has the default style. This class has no head at all
    let styles = arena.reserve(class::STYLE_COLLECTION);
    let mut w = Writer::default();
    refs(&mut w, LIST, &[]);
    arena.set(styles, w);
    for (index, bounds) in kernel.faces.iter().chain(&kernel.edges).enumerate() {
        let (flags, styles) = if index < kernel.faces.len() {
            (FACE, styles)
        } else {
            (EDGE, Ref::NULL)
        };
        let number = index as i32 + 2;
        let at = arena.reserve(class::GRAPHICS_FACE);
        let mut w = record_head(at);
        w.u32(flags).u32(styles.stored()).u32(0).u32(0).u32(0);
        refs(&mut w, LIST, &[]);
        w.u8(0);
        for value in bounds.iter().flatten() {
            w.f64(value / CM);
        }
        w.i32(number).u32(0).u32(0);
        arena.set(at, w);
    }
    arena.finish()
}
