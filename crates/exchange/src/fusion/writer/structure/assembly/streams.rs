//! The names in a stream of solids after its steps got other lasting numbers

use eyre::{Result, bail, ensure};

use super::super::kernel::{Stream, Token, values};

/// The family of the attributes that name faces and bodies by the steps that made them
const TAG: &[u8] = b"generic_tag_attrib_def";

/// How many values an attribute has before its family
const HEAD: usize = 5;

/// Raises the lasting number of every step that a face or a body names
pub fn renumber(stream: &mut Stream, by: u64) -> Result<()> {
    let by = i64::try_from(by)?;
    for entity in &mut stream.entities {
        let start = entity.len() - values(entity).len() + HEAD;
        if let Some(
            [
                Token::Text(_, family),
                _,
                _,
                _,
                _,
                Token::Int(count),
                names @ ..,
            ],
        ) = entity.get_mut(start..)
            && family == TAG
        {
            let count = *count;
            let mut left = names;
            for _ in 0..count {
                left = raise(left, by)?;
            }
            ensure!(left.is_empty(), "values follow the names of a face");
        }
    }
    Ok(())
}

/// Raises the numbers of the first name, and gives the values behind it
///
/// A face states the steps after its token. The token of a body is the number of its step, and no
/// steps follow
fn raise(values: &mut [Token], by: i64) -> Result<&mut [Token]> {
    let [
        Token::Int(long),
        Token::Text(_, token),
        _,
        Token::Int(count),
        rest @ ..,
    ] = values
    else {
        bail!("{values:?} is no name of a face or body");
    };
    let count = usize::try_from(*count)?;
    ensure!(rest.len() > count, "the name of a face ends too early");
    if count == 0 {
        let step: i64 = std::str::from_utf8(token)?.parse()?;
        *token = (step + by).to_string().into_bytes();
        *long = i64::try_from(token.len())?;
    }
    let (steps, rest) = rest.split_at_mut(count);
    for step in steps {
        let Token::Int(step) = step else {
            bail!("{step:?} is no step");
        };
        *step += by;
    }
    Ok(&mut rest[1..])
}
