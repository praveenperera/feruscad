//! Physical records and the free-format data within them.
use super::*;
use IgesReadError::{Limit, Syntax};
use std::cell::Cell;

pub(super) struct Entry {
    pub id: usize,
    pub kind: usize,
    pub form: usize,
    pub matrix: usize,
    pub color: i32,
    pub label: String,
    pub status: usize,
    pub used: Cell<bool>,
    pub data: Vec<String>,
}
impl Entry {
    pub fn field(&self, i: usize) -> Result<&str> {
        self.data.get(i).map(String::as_str).ok_or(Syntax)
    }
    pub fn n(&self, i: usize) -> Result<usize> {
        integer(self.field(i)?)
    }
    pub fn count(&self, i: usize) -> Result<usize> {
        let n = self.n(i)?;
        if n > 100_000 { Err(Limit) } else { Ok(n) }
    }
    pub fn flag(&self, i: usize) -> Result<bool> {
        match self.n(i)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Syntax),
        }
    }
    pub fn real(&self, i: usize) -> Result<f64> {
        real(self.field(i)?)
    }
    pub fn xyz(&self, i: usize) -> Result<V3> {
        Ok(v3(self.real(i)?, self.real(i + 1)?, self.real(i + 2)?))
    }
}
fn integer(s: &str) -> Result<usize> {
    s.trim().parse().map_err(|_| Syntax)
}
fn real(s: &str) -> Result<f64> {
    let x: f64 = s.replace(['d', 'D'], "E").parse().map_err(|_| Syntax)?;
    if x.abs() <= 1e100 { Ok(x) } else { Err(Syntax) }
}
fn fields(mut s: &str, sep: char, end: char, left: &mut usize) -> Result<Vec<String>> {
    let mut out = Vec::new();
    loop {
        *left = left.checked_sub(1).ok_or(Limit)?;
        s = s.trim_start();
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        if s.as_bytes()
            .get(n)
            .is_some_and(|b| b.eq_ignore_ascii_case(&b'H'))
        {
            let size = integer(&s[..n])?;
            if size > 4096 {
                return Err(Limit);
            }
            s = &s[n + 1..];
            out.push(s.get(..size).ok_or(Syntax)?.to_owned());
            s = s[size..].trim_start();
        } else {
            let i = s.find([sep, end]).ok_or(Syntax)?;
            if i > 4096 {
                return Err(Limit);
            }
            out.push(s[..i].trim().to_owned());
            s = &s[i..];
        }
        if let Some(rest) = s.strip_prefix(end) {
            return if rest.trim().is_empty() {
                Ok(out)
            } else {
                Err(Syntax)
            };
        }
        s = s.strip_prefix(sep).ok_or(Syntax)?;
    }
}
fn delimiter(s: &str, default: char) -> Result<char> {
    if let Some(t) = s.trim_start().strip_prefix("1H") {
        t.chars().next().ok_or(Syntax)
    } else {
        Ok(default)
    }
}
fn global(s: &str, left: &mut usize) -> Result<(char, char, IgesReadReport)> {
    let s = s.trim_start();
    let sep = delimiter(s, ',')?;
    let tail = if s.starts_with("1H") { &s[3..] } else { s };
    let end = delimiter(tail.trim_start().strip_prefix(sep).ok_or(Syntax)?, ';')?;
    if sep == end || ![sep, end].iter().all(char::is_ascii_punctuation) {
        return Err(Syntax);
    }
    let g = fields(s, sep, end, left)?;
    if g.len() < 19 {
        return Err(Syntax);
    }
    let unit_name = g[14].to_ascii_uppercase();
    let unit_mm = match integer(&g[13])? {
        1 => 25.4,
        2 => 1.,
        4 => 304.8,
        5 => 1609344.,
        6 => 1000.,
        7 => 1e6,
        8 => 0.0254,
        9 => 0.001,
        10 => 10.,
        11 => 0.0000254,
        3 => match unit_name.as_str() {
            "MM" => 1.,
            "IN" | "INCH" => 25.4,
            "CM" => 10.,
            "M" => 1000.,
            _ => return Err(IgesReadError::Units),
        },
        _ => return Err(IgesReadError::Units),
    };
    let scale = real(&g[12])?;
    let resolution = real(&g[18])?;
    if !(1e-12..=1e12).contains(&scale) || resolution < 0. {
        return Err(Syntax);
    }
    Ok((
        sep,
        end,
        IgesReadReport {
            unit_name,
            unit_mm,
            scale,
            resolution_mm: resolution * unit_mm / scale,
            ..Default::default()
        },
    ))
}
pub(super) struct File {
    pub entries: Vec<Entry>,
    pub budget: Cell<usize>,
}
impl File {
    pub fn spend(&self, n: usize) -> Result<()> {
        self.budget
            .set(self.budget.get().checked_sub(n).ok_or(Limit)?);
        Ok(())
    }
    pub fn get(&self, id: usize) -> Result<&Entry> {
        self.spend(1)?;
        let e = self
            .entries
            .get(id / 2)
            .filter(|e| e.id == id)
            .ok_or(Syntax)?;
        e.used.set(true);
        Ok(e)
    }
    pub fn expect(&self, id: usize, kind: usize) -> Result<&Entry> {
        let e = self.get(id)?;
        if e.kind != kind {
            return Err(Syntax);
        }
        Ok(e)
    }
    pub fn parse(bytes: &[u8]) -> Result<(Self, IgesReadReport)> {
        if bytes.len() > crate::MOST_BYTES {
            return Err(Limit);
        }
        if !bytes.is_ascii() {
            return Err(Syntax);
        }
        let mut sections: [Vec<&str>; 5] = Default::default();
        let mut at = 0;
        for line in std::str::from_utf8(bytes).map_err(|_| Syntax)?.lines() {
            if line.len() != 80 || line.bytes().any(|b| b.is_ascii_control()) {
                return Err(Syntax);
            }
            let i = b"SGDPT"
                .iter()
                .position(|&b| b == line.as_bytes()[72])
                .ok_or(Syntax)?;
            if i < at || integer(&line[73..])? != sections[i].len() + 1 {
                return Err(Syntax);
            }
            at = i;
            if sections[i].len() >= [4096, 4096, 200_000, 800_000, 1][i] {
                return Err(Limit);
            }
            sections[i].push(&line[..72]);
        }
        let [start, g, d, p, t] = sections;
        if start.is_empty() || g.is_empty() || t.len() != 1 || d.len() % 2 != 0 {
            return Err(Syntax);
        }
        for (i, n) in [start.len(), g.len(), d.len(), p.len()]
            .into_iter()
            .enumerate()
        {
            let j = i * 8;
            if t[0].as_bytes()[j] != b"SGDP"[i] || integer(&t[0][j + 1..j + 8])? != n {
                return Err(Syntax);
            }
        }
        let mut left = 2_000_000;
        let (sep, end, mut report) = global(&g.concat(), &mut left)?;
        let mut entries = Vec::new();
        let mut claimed = 0;
        for (i, &[a, b]) in d.as_chunks::<2>().0.iter().enumerate() {
            let id = i * 2 + 1;
            let number = |s: &str| {
                if s.trim().is_empty() {
                    Ok(0)
                } else {
                    integer(s)
                }
            };
            let kind = integer(&a[..8])?;
            let first = integer(&a[8..16])?.checked_sub(1).ok_or(Syntax)?;
            let rows = integer(&b[24..32])?;
            if rows == 0 || rows > p.len() || first > p.len() - rows || kind != integer(&b[..8])? {
                return Err(Syntax);
            }
            let mut s = String::new();
            for line in &p[first..first + rows] {
                if integer(&line[64..])? != id {
                    return Err(Syntax);
                }
                s.push_str(&line[..64]);
            }
            claimed += rows;
            let data = fields(&s, sep, end, &mut left)?;
            if integer(&data[0])? != kind {
                return Err(Syntax);
            }
            let mut label = b[56..64].trim().to_owned();
            let sub = number(&b[64..])?;
            if sub != 0 {
                label.push_str(&format!("({sub})"))
            }
            let color = b[16..24].trim();
            let e = Entry {
                id,
                kind,
                label,
                data,
                form: number(&b[32..40])?,
                matrix: number(&a[48..56])?,
                status: number(&a[64..])?,
                color: if color.is_empty() {
                    0
                } else {
                    color.parse().map_err(|_| Syntax)?
                },
                used: Cell::new(false),
            };
            *report.entities.entry(kind).or_default() += 1;
            entries.push(e);
        }
        if claimed != p.len() {
            return Err(Syntax);
        }
        Ok((
            Self {
                entries,
                budget: Cell::new(3_000_000),
            },
            report,
        ))
    }
}
