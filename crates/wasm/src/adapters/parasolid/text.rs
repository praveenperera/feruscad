//! The text form: how numbers, letters and lines are written

use crate::adapters::parasolid::records::{Records, Schema, Value, header};

/// Characters in a line, without its end
const WIDTH: usize = 80;

/// A whole `.x_t` file
pub(crate) fn encode(records: &Records, schema: Schema) -> String {
    let mut stream = String::from("T");
    for text in [schema.modeller(), schema.name()] {
        stream.push_str(&format!("{} {text}", text.len()));
    }
    // no user fields
    stream.push_str("0 ");
    let mut values = records.0.as_slice();
    while let Some((&value, rest)) = values.split_first() {
        // the newer text encoding can keep long blank spans inside 80 columns
        if schema == Schema::V13006 && values.starts_with(&[Value::Character(b' '); 9]) {
            stream.push_str("\\9");
            values = &values[9..];
            continue;
        }
        write(&mut stream, value, schema);
        values = rest;
    }
    // the end mark
    stream.push_str("1 0 ");
    lines(header(schema, "text"), &stream)
}

/// A number has one space behind it, and a letter or a `?` has none
fn write(out: &mut String, value: Value, schema: Schema) {
    let number = match value {
        Value::Kind(kind) => (kind as u16).to_string(),
        Value::Length(n) | Value::Int(n) => n.to_string(),
        Value::Pointer(to) => to.number().to_string(),
        Value::Byte(n) => n.to_string(),
        Value::Short(n) => n.to_string(),
        Value::Logical(b) => return out.push(if b { 'T' } else { 'F' }),
        Value::Character(c) => {
            if schema == Schema::V13006 && c == b'\\' {
                out.push('\\');
            }
            return out.push(char::from(c));
        }
        Value::Mark(mark) => return out.push(char::from(mark.letter())),
        Value::Unset => return out.push('?'),
        // both are the shortest digits that give the same number again
        Value::Real(x) => {
            let (plain, short) = (format!("{x}"), format!("{x:e}"));
            if short.len() < plain.len() {
                short
            } else {
                plain
            }
        }
    };
    out.push_str(&number);
    out.push(' ');
}

fn lines(mut out: String, stream: &str) -> String {
    let mut rest = stream;
    // readers drop spaces at the end of a line, so none that counts may be there
    while rest.len() > WIDTH {
        let line = rest[..WIDTH].trim_end_matches(' ').len();
        // older text has no space escape, so keep a long run with the next character
        let line = if line == 0 {
            rest.find(|c| c != ' ').map_or(rest.len(), |i| i + 1)
        } else {
            line
        };
        out.push_str(&rest[..line]);
        out.push('\n');
        rest = &rest[line..];
    }
    out.push_str(rest);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::parasolid::records::{Index, Mark};

    #[test]
    fn numbers_have_one_space_behind_them_and_marks_have_none() {
        let mut r = Records::default();
        r.int(16).unset().pointer(Index::new(7).unwrap());
        r.mark(Mark::Forward).real(-0.0).real(1e-8).real(1000.0);
        r.real(0.03);
        let mut out = String::new();
        r.0.iter().for_each(|&v| write(&mut out, v, Schema::V13006));
        assert_eq!(out, "16 ?7 +0 1e-8 1e3 0.03 ");
    }

    #[test]
    fn no_line_ends_with_a_space_that_counts() {
        let numbers: String = (0..500).map(|n| format!("{n} ")).collect();
        let file = lines(String::new(), &numbers);
        let lines: Vec<&str> = file.lines().collect();
        assert!(lines.len() > 20);
        assert!(lines[..lines.len() - 1].iter().all(|l| !l.ends_with(' ')));
        assert!(lines.iter().all(|l| l.len() <= WIDTH));
        assert_eq!(lines.concat(), numbers);
    }
}
