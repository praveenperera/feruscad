//! Unwrap the saved partition only. Delta records describe earlier states

use super::super::kernel::SECTION;
use super::storage::{Allowance, length, take};
use crate::Refusal;
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::{ParasolidModel, ParasolidReadError, read_parasolid};
use feruscad_kernel::check_budget;
use std::collections::HashMap;

fn section(input: &mut &[u8], allowance: &mut Allowance) -> Result<Vec<u8>> {
    let size = length(input)?;
    let mut frames = take(input, size)?
        .strip_prefix(&SECTION)
        .ok_or_eyre("invalid partition marker")?;
    let mut bytes = vec![];
    loop {
        let size = length(&mut frames)?;
        let packed = length(&mut frames)?;
        if size == 0 && packed == 0 {
            break;
        }
        let before = bytes.len();
        allowance.inflate(take(&mut frames, packed)?, true, &mut bytes)?;
        ensure!(bytes.len() - before == size, "wrong partition frame length");
    }
    ensure!(frames.is_empty(), "trailing partition frame");
    Ok(bytes)
}

fn framed(mut bytes: &[u8]) -> bool {
    // the low length bytes can also form a valid zlib header
    length(&mut bytes).is_ok_and(|size| (SECTION.len() + 8..=bytes.len()).contains(&size))
        && bytes.starts_with(&SECTION)
}

fn compressed(bytes: &[u8]) -> bool {
    matches!(bytes, [method, flag, ..] if method & 15 == 8 && method >> 4 <= 7
        && u16::from_be_bytes([*method, *flag]).is_multiple_of(31))
}

pub(super) fn read(bytes: &[u8], allowance: &mut Allowance) -> Result<ParasolidModel> {
    let mut data = bytes;
    let mut inflated = Vec::new();
    if !framed(data) && compressed(data) {
        allowance.inflate(data, true, &mut inflated)?;
        data = &inflated;
    }
    let current;
    if framed(data) {
        current = section(&mut data, allowance)?;
        if !data.is_empty() {
            let delta = section(&mut data, allowance)?;
            ensure!(
                delta
                    .get(6..)
                    .is_some_and(|s| s.starts_with(b": TRANSMIT FILE (deltas) "))
                    && delta.ends_with(&[0, 1, 0, 1])
                    && data.is_empty(),
                "unexpected rollback data"
            );
        }
        data = &current;
    }
    let neutral;
    if data.starts_with(b"PS\0\0")
        && data[4..]
            .get(2..)
            .is_some_and(|d| d.starts_with(b": TRANSMIT FILE (partition) "))
    {
        neutral = transmission(&data[4..])?;
        data = &neutral;
    }
    check_budget()?;
    let model = read_parasolid(data).map_err(|error| match error {
        ParasolidReadError::Limit => eyre::eyre!(Refusal::LimitExceeded),
        other => eyre::eyre!(other),
    })?;
    check_budget()?;
    Ok(model)
}

fn short(data: &mut &[u8]) -> Result<u16> {
    Ok(u16::from_be_bytes(take(data, 2)?.try_into()?))
}

fn transmission(mut data: &[u8]) -> Result<Vec<u8>> {
    let n = short(&mut data)?;
    let version = take(&mut data, n.into())?
        .strip_prefix(b": TRANSMIT FILE (partition) created by modeller version ")
        .ok_or_eyre("unknown partition header")?;
    let mut title = b": TRANSMIT FILE created by modeller version ".to_vec();
    title.extend(version);
    let mut out = b"PS\0\0".to_vec();
    out.extend(u16::try_from(title.len())?.to_be_bytes());
    out.extend(title);
    let start = data;
    let n = u32::from_be_bytes(take(&mut data, 4)?.try_into()?) as usize;
    let schema = std::str::from_utf8(take(&mut data, n)?)?;
    let embedded = schema.ends_with("_32001_13006");
    if embedded {
        short(&mut data)?;
    }
    ensure!(
        take(&mut data, 4)? == [0; 4],
        "unsupported partition user fields"
    );
    out.extend(&start[..start.len() - data.len()]);
    if !data.starts_with(&[0, 101]) {
        out.extend(data);
    } else {
        ensure!(
            embedded || schema == "SCH_1300000_13006",
            "unsupported partition world {schema}"
        );
        world(&data[2..], &mut out, embedded)?;
    }
    Ok(out)
}

// schema 32001 predates two body links and the region mesh link.
// insert null links at record boundaries, preserving every original id
fn world(mut data: &[u8], out: &mut Vec<u8>, embedded: bool) -> Result<()> {
    let (size, mark) = if embedded {
        description(&mut data, 18)?;
        (43, 25)
    } else {
        (27, 19)
    };
    let world = take(&mut data, size)?;
    ensure!(
        world[..6] == [0, 2, 0, 1, 0, 1] && world[mark..mark + 4] == world[mark + 4..mark + 8],
        "invalid partition world"
    );
    let mut bodies = HashMap::new();
    let mut seen = [false; 99];
    loop {
        check_budget()?;
        let kind = short(&mut data)? as usize;
        if kind == 1 {
            ensure!(data == [0, 1], "bad partition terminator");
            break;
        }
        ensure!(
            kind < seen.len(),
            "unsupported partition record {kind} with {} bytes left",
            data.len()
        );
        out.extend((kind as u16).to_be_bytes());
        if embedded && !std::mem::replace(&mut seen[kind], true) {
            let count = match kind {
                12 => 34,
                19 => 8,
                70 => 11,
                74 => 4,
                _ => 255,
            };
            let fields = description(&mut data, count)?;
            let added = match kind {
                12 => 2,
                19 => 1,
                _ => 0,
            };
            out.push(count + added);
            out.extend(std::iter::repeat_n(b'C', added as usize));
            out.extend(fields);
        }
        let n = if matches!(kind, 74 | 79..=84 | 98) {
            let size = take(&mut data, 4)?;
            out.extend(size);
            let n = u32::from_be_bytes(size.try_into()?) as usize;
            ensure!(n <= 1_000_000, Refusal::LimitExceeded);
            n
        } else {
            0
        };
        // this layout has two-byte record references
        let size = match kind {
            12 if !embedded => 59,
            12 => 85,
            13 => 22,
            14 => 37,
            15 => 14,
            16 => 30,
            17 => 21,
            18 => 26,
            19 if !embedded => 17,
            19 => 19,
            29 => 38,
            30 => 65,
            31 | 51 | 53 => 97,
            32 | 52 | 54 => 105,
            50 => 89,
            70 if !embedded => 37,
            70 => 30,
            74 if !embedded => 8 + 2 * n,
            74 => 12 + 2 * n,
            79 | 84 => 2 + n,
            80 => 34 + n,
            81 => 18 + 2 * n,
            82 => 2 + 4 * n,
            83 => 2 + 8 * n,
            98 => 2 + 2 * n,
            _ => bail!(
                "unsupported partition record {kind} with {} bytes left",
                data.len()
            ),
        };
        let record = take(&mut data, size)?;
        ensure!(record[0] < 128, "long partition reference");
        if kind == 12 {
            let id = short(&mut &record[..])?;
            let mut links = &record[if embedded { 40 } else { 36 }..];
            let next = short(&mut links)?;
            let previous = short(&mut links)?;
            ensure!(
                take(&mut links, 3)? == [1, 0, 2],
                "unsupported body state or owner"
            );
            ensure!(bodies.len() < 16384, Refusal::LimitExceeded);
            ensure!(
                bodies.insert(id, (previous, next)).is_none(),
                "duplicate body"
            );
        }
        match kind {
            12 if embedded => {
                out.extend(&record[..22]);
                out.extend([0, 1]);
                out.extend(&record[22..61]);
                out.extend([0, 1]);
                out.extend(&record[61..]);
            }
            19 if embedded => {
                out.extend(&record[..16]);
                out.extend([0, 1]);
                out.extend(&record[16..]);
            }
            _ => out.extend(record),
        }
    }
    // the neutral reader needs a root list instead of the world's linked bodies
    let mut id = short(&mut &world[6..])?;
    let mut previous = 1;
    let mut roots = Vec::new();
    while id != 1 {
        let (back, next) = bodies
            .remove(&id)
            .ok_or_eyre("broken or cyclic body chain")?;
        ensure!(previous == back, "invalid previous body");
        roots.push(id);
        previous = id;
        id = next;
    }
    ensure!(
        bodies.is_empty() && !roots.is_empty(),
        "empty or disconnected partition"
    );
    out.extend([0, 74]);
    if embedded && !seen[74] {
        out.extend([4, b'C', b'C', b'C', b'C', b'Z']);
    }
    let count = u32::try_from(roots.len())?.to_be_bytes();
    out.extend(count);
    out.extend([0, 2]);
    out.extend(count);
    if embedded {
        out.extend([0; 4]);
    }
    out.extend([0, 1]);
    out.extend(roots.into_iter().flat_map(u16::to_be_bytes));
    out.extend([0, 1, 0, 1]);
    Ok(())
}

fn description<'a>(data: &mut &'a [u8], count: u8) -> Result<&'a [u8]> {
    ensure!(take(data, 1)? == [count], "unknown partition field count");
    if count == 255 {
        return Ok(&[]);
    }
    let start = *data;
    let mut fields = 0;
    loop {
        match take(data, 1)?[0] {
            b'D' => continue,
            b'C' => (),
            b'A' | b'I' => {
                let n = take(data, 1)?[0];
                take(data, n.into())?;
                let class = short(data)?;
                ensure!(short(data)? == 1, "unknown field cardinality");
                if class == 0 {
                    let n = take(data, 1)?[0];
                    take(data, n.into())?;
                }
            }
            b'Z' if fields == count => break,
            _ => bail!("invalid field description"),
        }
        fields += 1;
        ensure!(fields <= count, "too many partition fields");
    }
    Ok(&start[..start.len() - data.len()])
}
