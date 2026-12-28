//! Physical records and the free-format data within them.
use super::*;

use std::cell::Cell;

pub(super) struct Entry {
    pub id: usize,
    pub kind: usize,
    pub form: usize,
    pub matrix: usize,
    pub color: Option<Color>,
    pub line: usize,
    pub label: String,
    pub blanked: bool,
    pub subordinate: bool,
    pub used: Cell<bool>,
    pub data: Vec<String>,
}
impl Entry {
    pub fn syntax(&self) -> IgesReadError {
        IgesReadError::Syntax {
            line: self.line,
            entity: Some(self.id),
        }
    }
    pub fn is_group(&self) -> bool {
        self.kind == 402 && matches!(self.form, 0 | 1 | 7 | 14 | 15)
    }
    pub fn is_occurrence(&self) -> bool {
        matches!(self.kind, 143 | 144 | 184 | 186 | 408 | 430) || self.is_group()
    }
    pub fn is_surface(&self) -> bool {
        matches!(
            self.kind,
            108 | 114 | 118 | 120 | 122 | 128 | 140 | 190 | 192 | 194 | 196 | 198
        )
    }
    pub fn field(&self, i: usize) -> Result<&str> {
        self.data
            .get(i)
            .map(String::as_str)
            .ok_or_else(|| self.syntax())
    }
    pub fn n(&self, i: usize) -> Result<usize> {
        let field = self.field(i)?;
        if field.is_empty() {
            return Ok(0);
        }
        integer(field).map_err(|_| self.syntax())
    }
    pub fn count(&self, i: usize) -> Result<usize> {
        let n = self.n(i)?;
        if n > 100_000 { Err(Limit) } else { Ok(n) }
    }
    pub fn flag(&self, i: usize) -> Result<bool> {
        match self.n(i)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(self.syntax()),
        }
    }
    pub fn real(&self, i: usize) -> Result<f64> {
        real(self.field(i)?).map_err(|_| self.syntax())
    }
    pub fn xyz(&self, i: usize) -> Result<V3> {
        Ok(v3(self.real(i)?, self.real(i + 1)?, self.real(i + 2)?))
    }
}
fn integer(s: &str) -> Result<usize> {
    s.trim().parse().map_err(|_| SYNTAX)
}
fn real(s: &str) -> Result<f64> {
    if s.is_empty() {
        return Ok(0.);
    }
    let x: f64 = s.replace(['d', 'D'], "E").parse().map_err(|_| SYNTAX)?;
    if x.abs() <= 1e100 { Ok(x) } else { Err(SYNTAX) }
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
            out.push(s.get(..size).ok_or(SYNTAX)?.to_owned());
            s = s[size..].trim_start();
        } else {
            let i = s.find([sep, end]).ok_or(SYNTAX)?;
            if i > 4096 {
                return Err(Limit);
            }
            out.push(s[..i].trim().to_owned());
            s = &s[i..];
        }
        // text after the record delimiter is a comment
        if s.starts_with(end) {
            return Ok(out);
        }
        s = s.strip_prefix(sep).ok_or(SYNTAX)?;
    }
}
fn delimiter(s: &str, default: char) -> Result<char> {
    if let Some(t) = s.trim_start().strip_prefix("1H") {
        t.chars().next().ok_or(SYNTAX)
    } else {
        Ok(default)
    }
}
fn global(s: &str, left: &mut usize) -> Result<(char, char, IgesReadReport)> {
    let s = s.trim_start();
    let sep = delimiter(s, ',')?;
    let tail = if s.starts_with("1H") { &s[3..] } else { s };
    let end = delimiter(tail.trim_start().strip_prefix(sep).ok_or(SYNTAX)?, ';')?;
    if sep == end || ![sep, end].iter().all(char::is_ascii_punctuation) {
        return Err(SYNTAX);
    }
    let g = fields(s, sep, end, left)?;
    if g.len() < 19 {
        return Err(SYNTAX);
    }
    let unit_name = g[14].to_ascii_uppercase();
    let flag = if g[13].is_empty() {
        1
    } else {
        integer(&g[13])?
    };
    let unit_mm = match (flag, unit_name.trim()) {
        (1, _) | (3, "IN" | "INCH") => 25.4,
        (2, _) | (3, "MM") => 1.,
        (4, _) | (3, "FT") => 304.8,
        (5, _) | (3, "MI") => 1609344.,
        (6, _) | (3, "M") => 1000.,
        (7, _) | (3, "KM") => 1e6,
        (8, _) | (3, "MIL") => 0.0254,
        (9, _) | (3, "UM") => 0.001,
        (10, _) | (3, "CM") => 10.,
        (11, _) | (3, "UIN") => 0.0000254,
        _ => return Err(IgesReadError::Units),
    };
    let scale = if g[12].is_empty() { 1. } else { real(&g[12])? };
    let resolution = real(&g[18])?;
    if !(1e-12..=1e12).contains(&scale) || resolution < 0. {
        return Err(SYNTAX);
    }
    Ok((
        sep,
        end,
        IgesReadReport {
            unit_name,
            unit_mm,
            scale,
            resolution_mm: resolution * unit_mm / scale,
            entities: BTreeMap::new(),
            losses: Vec::new(),
            group_names: BTreeMap::new(),
        },
    ))
}
pub(super) struct File {
    pub entries: Vec<Entry>,
    budget: Cell<usize>,
    pub triangles: Cell<usize>,
    pub current: Cell<usize>,
    pub occurrence: Cell<Option<usize>>,
    pub arc_tolerance: f64,
}
impl File {
    pub fn spend(&self, n: usize) -> Result<()> {
        self.budget.set(
            self.budget
                .get()
                .checked_sub(n)
                .ok_or(IgesReadError::WorkLimit)?,
        );
        Ok(())
    }
    pub fn get(&self, id: usize) -> Result<&Entry> {
        let e = self.lookup(id)?;
        self.current.set(id);
        self.spend(1)?;
        e.used.set(true);
        Ok(e)
    }
    pub fn lookup(&self, id: usize) -> Result<&Entry> {
        let e = self
            .entries
            .get(id / 2)
            .filter(|e| e.id == id)
            .ok_or(SYNTAX)?;
        Ok(e)
    }
    pub fn expect(&self, id: usize, kind: usize) -> Result<&Entry> {
        let e = self.get(id)?;
        if e.kind != kind {
            return Err(e.syntax());
        }
        Ok(e)
    }
    pub fn parse(bytes: &[u8]) -> Result<(Self, IgesReadReport)> {
        let location = Cell::new((1, None));
        Self::records(bytes, &location).map_err(|err| {
            let (line, entity) = location.get();
            err.located(line, entity)
        })
    }
    fn records(
        bytes: &[u8],
        location: &Cell<(usize, Option<usize>)>,
    ) -> Result<(Self, IgesReadReport)> {
        if bytes.len() > crate::MOST_BYTES {
            return Err(Limit);
        }
        let mut sections: [Vec<&str>; 5] = Default::default();
        let mut at = 0;
        for (number, raw) in bytes.split(|&b| b == b'\n').enumerate() {
            location.set((number + 1, None));
            if at == 4 && raw.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
            let line = std::str::from_utf8(raw).map_err(|_| SYNTAX)?;
            if !line.is_ascii() || line.len() != 80 || line.bytes().any(|b| b.is_ascii_control()) {
                return Err(SYNTAX);
            }
            let i = b"SGDPT"
                .iter()
                .position(|&b| b == line.as_bytes()[72])
                .ok_or(SYNTAX)?;
            if i < at || integer(&line[73..])? != sections[i].len() + 1 {
                return Err(SYNTAX);
            }
            at = i;
            if sections[i].len() >= [4096, 4096, 200_000, 800_000, 1][i] {
                return Err(Limit);
            }
            sections[i].push(&line[..72]);
        }
        let [start, g, d, p, t] = sections;
        if start.is_empty() || g.is_empty() || t.len() != 1 || d.len() % 2 != 0 {
            return Err(SYNTAX);
        }
        for (i, n) in [start.len(), g.len(), d.len(), p.len()]
            .into_iter()
            .enumerate()
        {
            let j = i * 8;
            if t[0].as_bytes()[j] != b"SGDP"[i] || integer(&t[0][j + 1..j + 8])? != n {
                return Err(SYNTAX);
            }
        }
        let mut left = 2_000_000;
        location.set((start.len() + 1, None));
        let (sep, end, mut report) = global(&g.concat(), &mut left)?;
        let mut entries = Vec::new();
        let mut claimed = 0;
        let mut colors = Vec::new();
        let directory = start.len() + g.len();
        for (i, &[a, b]) in d.as_chunks::<2>().0.iter().enumerate() {
            let id = i * 2 + 1;
            location.set((directory + id, Some(id)));
            let number = |s: &str| {
                if s.trim().is_empty() {
                    Ok(0)
                } else {
                    integer(s)
                }
            };
            let kind = integer(&a[..8])?;
            let first = integer(&a[8..16])?.checked_sub(1).ok_or(SYNTAX)?;
            let rows = integer(&b[24..32])?;
            if rows == 0 || rows > p.len() || first > p.len() - rows || kind != integer(&b[..8])? {
                return Err(SYNTAX);
            }
            let line = directory + d.len() + first + 1;
            location.set((line, Some(id)));
            let mut s = String::new();
            for line in &p[first..first + rows] {
                if integer(&line[64..])? != id {
                    return Err(SYNTAX);
                }
                s.push_str(&line[..64]);
            }
            claimed += rows;
            let mut data = fields(&s, sep, end, &mut left)?;
            if integer(&data[0])? != kind {
                return Err(SYNTAX);
            }
            // omitted trailing numeric fields have the same defaults as empty fields
            let required = match kind {
                124 => 13,
                408 => 6,
                _ => 0,
            };
            if data.len() < required {
                data.resize_with(required, String::new);
            }
            location.set((directory + id + 1, Some(id)));
            let mut label = b[56..64].trim().to_owned();
            let sub = number(&b[64..])?;
            if sub != 0 {
                label.push_str(&format!("({sub})"))
            }
            let color = b[16..24].trim();
            colors.push(if color.is_empty() {
                0
            } else {
                color.parse::<i32>().map_err(|_| SYNTAX)?
            });
            let form = number(&b[32..40])?;
            location.set((directory + id, Some(id)));
            let status = integer(&a[64..].replace(' ', "0"))?;
            let e = Entry {
                id,
                kind,
                label,
                data,
                form,
                matrix: number(&a[48..56])?,
                line,
                blanked: status / 1_000_000 == 1,
                subordinate: status / 10_000 % 100 != 0,
                color: None,
                used: Cell::new(false),
            };
            *report.entities.entry(IgesKind(kind)).or_default() += 1;
            entries.push(e);
        }
        if claimed != p.len() {
            return Err(SYNTAX);
        }
        let mut file = Self {
            entries,
            arc_tolerance: report.resolution_mm.clamp(0.0002, 0.05),
            current: Cell::new(0),
            occurrence: Cell::new(None),
            budget: Cell::new(3_000_000),
            triangles: Cell::new(3_000_000),
        };
        for (i, n) in colors.into_iter().enumerate() {
            match file.color(n) {
                Ok(color) => file.entries[i].color = color,
                Err(IgesReadError::Syntax { .. }) => {
                    let e = &file.entries[i];
                    report.losses.push(IgesLoss {
                        occurrence: report.losses.len(),
                        root: IgesEntity(e.id),
                        entity: IgesEntity(e.id),
                        kind: IgesKind(e.kind),
                        issue: IgesIssue::Color,
                    });
                }
                Err(err) => return Err(err),
            }
        }
        Ok((file, report))
    }
}
