//! Fixed result with world bounds and empty feature and sketch lists
use super::{
    bytes::Writer,
    class,
    part::NAMING,
    records::{Arena, CM, Drawn, LIST, MAP, record_head},
};

/// Marks the lists of the first record
const RESULT: u16 = 4;
/// First word of the first record. It has only been seen with this value
const FORM: u32 = 98;

/// Starts one of the lists of the first record
fn list(w: &mut Writer, count: usize, meaning: u32) {
    w.u16(RESULT).u16(0x3000).len(count);
    if count > 0 {
        w.u32(meaning);
    }
}

fn corners(w: &mut Writer, limits: [[f64; 3]; 2]) {
    for value in limits.iter().flatten() {
        w.f64(value / CM + 0.0);
    }
}

pub fn write(limits: [[f64; 3]; 2]) -> Drawn {
    let mut arena = Arena::default();
    let [results, carrier, history] =
        [class::RESULTS, class::KERNEL, class::HISTORY].map(|class| arena.reserve(class));

    let mut w = record_head(results);
    w.u32(FORM);
    list(&mut w, 1, 0x101);
    w.u32(carrier.number());
    list(&mut w, 0, 0);
    w.u32(1).u32(2);
    list(&mut w, 0, 0);
    corners(&mut w, limits);
    list(&mut w, 0, 0x102);
    list(&mut w, 0, 0x103);
    w.u32(0);
    list(&mut w, 0, 0);
    w.u16(MAP).u16(0x3000).u32(0);
    list(&mut w, 1, 0x104);
    w.u32(carrier.number()).u32(0);
    list(&mut w, 0, 0);
    w.u32(0);
    list(&mut w, 0, 0);
    w.u8(1);
    list(&mut w, 0, 0);
    w.u8(1);
    arena.set(results, w);

    let mut w = record_head(carrier);
    w.u32(0).u32(NAMING).u32(0).u8(1).i32(-1).u8(0);
    w.u32(history.stored()).u32(0);
    arena.set(carrier, w);
    let current = arena.reserve(class::STATE);
    let mut w = record_head(history);
    w.u32(0).u32(carrier.stored());
    super::records::refs(&mut w, LIST, &[]);
    w.u16(MAP)
        .u16(0x3000)
        .u32(0)
        .u32(0)
        .u32(0)
        .u32(current.number());
    arena.set(history, w);
    let mut w = Writer::default();
    w.u32(history.stored()).i32(-1);
    super::records::refs(&mut w, LIST, &[]);
    arena.set(current, w);
    arena.finish()
}
