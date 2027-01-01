//! The names in a stream of solids after its steps got other lasting numbers

use eyre::{OptionExt, Result, bail, ensure};

use super::super::kernel::{Stream, Token, name, values};
use super::super::segment::Segment;
use super::super::tables::Context;
use super::layout::{Design, New};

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

/// Scope records identify history transitions by state numbers. Two components
/// can have identical transitions, especially for Moves that create no faces.
#[derive(Default)]
pub(super) struct Histories {
    offset: u32,
}

impl Histories {
    pub(super) fn join(
        &mut self,
        stream: &mut Stream,
        segment: &mut Segment,
        context: u64,
        steps: &[u64],
    ) -> Result<()> {
        let start = stream.active();
        let Some((head, rest)) = stream.entities[start..].split_first_mut() else {
            bail!("empty component history");
        };
        if !name(head).ends_with("history_stream") {
            return Ok(());
        }
        let at = head.len() - values(head).len();
        let [Token::Int(newest), Token::Int(current), ..] = &mut head[at..] else {
            bail!("missing history state counters");
        };
        let mut states = std::collections::BTreeMap::new();
        for entry in rest.iter_mut().take_while(|e| name(e) == "delta_state") {
            let at = entry.len() - values(entry).len();
            let Some(Token::Int(number)) = entry.get_mut(at) else {
                bail!("missing history state number");
            };
            let local = u32::try_from(*number)?;
            ensure!(local > 0, "a history state needs a positive number");
            let joined = local
                .checked_add(self.offset)
                .ok_or_eyre("too many history states")?;
            ensure!(
                states.insert(local, joined).is_none(),
                "duplicate state in a component"
            );
            *number = i64::from(joined);
        }
        let shift = |n: u32| {
            states
                .get(&n)
                .copied()
                .ok_or_eyre("missing component state")
        };
        *newest = i64::from(shift(u32::try_from(*newest)?)?);
        *current = i64::from(shift(u32::try_from(*current)?)?);
        self.offset = *states
            .values()
            .next_back()
            .ok_or_eyre("empty state table")?;
        let design = Design::of(segment)?;
        let mut changes = Vec::new();
        for &step in steps {
            let scope = design.read(step)?;
            let previous = scope.word("previous")?;
            let state = scope.word("state")?;
            if (previous, state) == (u32::MAX, u32::MAX) {
                continue;
            }
            let fields = [
                ("previous", New::Word(shift(previous)?)),
                ("state", New::Word(shift(state)?)),
            ];
            changes.push((step, scope.with(&fields)?));
        }
        for (step, (body, paired)) in changes {
            let record = segment.get_mut(step)?;
            record.body = body;
            record.paired = paired;
        }
        super::change(segment, context, |table: &mut Context| {
            table.set_last_state(u64::try_from(*current)?)
        })
    }
}
