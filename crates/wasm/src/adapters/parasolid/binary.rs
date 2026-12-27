//! The neutral binary form: the high byte first and IEEE numbers, on every machine

use crate::adapters::parasolid::records::{Index, Records, Schema, UNSET, Value, header};

/// Pointers from here on take two halves
const HALF: u32 = 32_767;

/// A whole `.x_b` file
pub(crate) fn encode(records: &Records, schema: Schema) -> Vec<u8> {
    let mut out = header(schema, "binary").into_bytes();
    out.extend(b"PS\0\0");
    // the first length has two bytes and the second has four
    out.extend(short_length(schema.modeller()).to_be_bytes());
    out.extend(schema.modeller().as_bytes());
    out.extend(u32::from(short_length(schema.name())).to_be_bytes());
    out.extend(schema.name().as_bytes());
    // no user fields
    out.extend(0_u32.to_be_bytes());
    for &value in &records.0 {
        write(&mut out, value);
    }
    // the end mark
    out.extend(1_u16.to_be_bytes());
    pointer(&mut out, Index::NONE);
    out
}

/// The length of one of the two fixed names in [`Schema`]
fn short_length(name: &str) -> u16 {
    u16::try_from(name.len()).expect("both names are short")
}

fn write(out: &mut Vec<u8>, value: Value) {
    match value {
        Value::Kind(kind) => out.extend((kind as u16).to_be_bytes()),
        Value::Length(n) | Value::Int(n) => out.extend(n.to_be_bytes()),
        Value::Pointer(to) => pointer(out, to),
        Value::Byte(n) | Value::Character(n) => out.push(n),
        Value::Short(n) => out.extend(n.to_be_bytes()),
        Value::Logical(b) => out.push(u8::from(b)),
        Value::Mark(mark) => out.push(mark.letter()),
        Value::Real(x) => out.extend(x.to_be_bytes()),
        Value::Unset => out.extend(UNSET.to_be_bytes()),
    }
}

/// One more than the number, or below zero one more than its rest with the quotient behind it
fn pointer(out: &mut Vec<u8>, to: Index) {
    let half = |n: u32| i16::try_from(n).expect("an index is never above the highest");
    let n = to.number();
    if n < HALF {
        out.extend(half(n + 1).to_be_bytes());
    } else {
        out.extend((-half(n % HALF + 1)).to_be_bytes());
        out.extend(half(n / HALF).to_be_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_splits_in_two_when_it_no_longer_fits() {
        for (n, bytes) in [
            (0, vec![0, 1]),
            (1, vec![0, 2]),
            (32_766, vec![0x7f, 0xff]),
            // -1 and 1
            (32_767, vec![0xff, 0xff, 0, 1]),
            // -(1 + 5) and 2
            (2 * 32_767 + 5, vec![0xff, 0xfa, 0, 2]),
            // -32767 and 32767
            (Index::HIGHEST, vec![0x80, 0x01, 0x7f, 0xff]),
        ] {
            let mut out = Vec::new();
            pointer(&mut out, Index::new(n as usize).unwrap());
            assert_eq!(out, bytes, "{n}");
        }
        assert_eq!(Index::new(Index::HIGHEST as usize + 1), None);
    }
}
