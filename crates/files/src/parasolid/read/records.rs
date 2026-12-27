//! Decode each record once, before resolving references

use super::{
    ParasolidReadError as Error, Result,
    input::{Input, Layout},
};
use crate::parasolid::records::UNSET;
use feruscad_kernel::{Affine, ORIGIN, Placement, V3, v3};
use std::collections::{BTreeMap, HashMap};

pub(super) type Records = BTreeMap<u32, Record>;

pub(super) struct Knots {
    pub degree: usize,
    pub controls: usize,
    pub distinct: usize,
    pub mult: u32,
    pub values: u32,
    pub periodic: bool,
}

pub(super) enum Record {
    Body {
        solid: bool,
        region: u32,
        edge: u32,
    },
    Assembly(u32),
    Instance {
        part: u32,
        transform: u32,
        parent: u32,
        next: u32,
    },
    Transform(Placement),
    Region {
        owner: u32,
        next: u32,
        shell: u32,
        solid: bool,
    },
    Shell {
        region: u32,
        next: u32,
        face: u32,
    },
    Face {
        next: u32,
        first: u32,
        shell: u32,
        surface: u32,
        forward: bool,
    },
    Loop {
        fin: u32,
        face: u32,
        next: u32,
    },
    Tip {
        outline: u32,
        vertex: u32,
        next: u32,
    },
    Fin {
        outline: u32,
        next: u32,
        vertex: u32,
        other: u32,
        edge: u32,
        forward: bool,
    },
    Edge {
        fin: u32,
        next: u32,
        curve: u32,
        owner: u32,
    },
    Vertex(u32),
    Point(V3),
    Geometry {
        forward: bool,
        kind: Geometry,
    },
    Curve {
        axis: Knots,
        net: u32,
        dim: usize,
    },
    Patch {
        axes: [Knots; 2],
        net: u32,
        dim: usize,
    },
    Controls(Vec<f64>),
    Reals(Vec<f64>),
    KnotValues(Vec<f64>),
    Counts(Vec<u16>),
    Text(String),
    Definition(i32),
    Attribute {
        definition: u32,
        owner: u32,
        value: Option<u32>,
    },
    List(Vec<u32>),
    Other,
}

pub(super) enum Geometry {
    Line(V3, V3),
    Ellipse {
        center: V3,
        normal: V3,
        x: V3,
        major: f64,
        minor: f64,
    },
    Plane(V3, V3),
    Cylinder(V3, V3, f64),
    Cone(V3, V3, f64, f64),
    Sphere(V3, f64),
    Torus(V3, V3, f64, f64),
    Sweep(u32, V3),
    Trim(u32),
    Spline(u32),
    Unsupported,
}

pub(super) fn parse(bytes: &[u8]) -> Result<(String, Records)> {
    let (mut s, schema) = Input::open(bytes)?;
    let mut records = Records::new();
    let mut extensions = HashMap::new();
    let mut remaining = 2_000_000usize;
    loop {
        let k = s.short()?;
        if k == 1 {
            if s.pointer()? != 0 || !s.done() || !records.contains_key(&1) {
                return Err(s.bad());
            }
            return Ok((schema, records));
        }
        let extended = match s.layout {
            Layout::Embedded => *match extensions.entry(k) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(s.description(k)?),
            },
            Layout::Modern => true,
            _ => false,
        };
        let n = if matches!(k, 40 | 41 | 45 | 74 | 79..=84 | 98 | 127 | 128 | 176 | 204) {
            s.count()?
        } else {
            0
        };
        remaining = remaining.checked_sub(n).ok_or(Error::Limit)?;
        if records.len() >= 200_000 {
            return Err(Error::Limit);
        }
        let id = s.pointer()?;
        if id == 0 || records.contains_key(&id) {
            return Err(s.bad());
        }
        records.insert(id, s.record(k, extended, n)?);
    }
}

impl Input<'_> {
    fn reals(&mut self, n: usize) -> Result<Vec<f64>> {
        (0..n).map(|_| self.real()).collect()
    }

    fn record(&mut self, k: u16, extended: bool, n: usize) -> Result<Record> {
        use Record::*;
        if matches!(k, 10..=16 | 18 | 19 | 29..=32 | 38 | 50..=54 | 56 | 59 | 67 | 124 | 133 | 134 | 137)
        {
            self.int()?;
            self.pointer()?;
        }
        Ok(match k {
            10 | 12 => {
                self.skip(if k == 10 { 6 } else { 5 } + if extended { 3 } else { 0 })?;
                self.real()?;
                self.real()?;
                self.skip(3)?;
                self.byte()?;
                self.pointer()?;
                let ty = self.byte()?;
                if k == 10 {
                    let first = self.pointer()?;
                    if extended {
                        self.pointer()?;
                    }
                    Assembly(first)
                } else {
                    self.byte()?;
                    // the old shell link covers at most one material region
                    self.skip(if extended { 7 } else { 4 })?;
                    let region = self.pointer()?;
                    let edge = self.pointer()?;
                    self.pointer()?;
                    if extended {
                        self.int()?;
                        self.skip(4)?;
                        self.int()?;
                        self.pointer()?;
                    }
                    Body {
                        solid: ty == 1,
                        region,
                        edge,
                    }
                }
            }
            11 => {
                self.byte()?;
                let instance = Instance {
                    part: self.pointer()?,
                    transform: self.pointer()?,
                    parent: self.pointer()?,
                    next: self.pointer()?,
                };
                self.skip(3)?;
                instance
            }
            13 => {
                // general bodies can leave the old body link empty
                self.pointer()?;
                let next = self.pointer()?;
                let face = self.pointer()?;
                self.skip(2)?;
                let region = self.pointer()?;
                self.pointer()?;
                Shell { region, next, face }
            }
            14 => {
                self.real()?;
                let next = self.pointer()?;
                self.pointer()?;
                let face = Face {
                    next,
                    first: self.pointer()?,
                    shell: self.pointer()?,
                    surface: self.pointer()?,
                    forward: self.sense()?,
                };
                self.skip(5)?;
                face
            }
            15 => Loop {
                fin: self.pointer()?,
                face: self.pointer()?,
                next: self.pointer()?,
            },
            16 => {
                self.real()?;
                let fin = self.pointer()?;
                self.pointer()?;
                let next = self.pointer()?;
                let curve = self.pointer()?;
                self.skip(2)?;
                Edge {
                    fin,
                    next,
                    curve,
                    owner: self.pointer()?,
                }
            }
            17 => {
                self.pointer()?;
                let outline = self.pointer()?;
                let next = self.pointer()?;
                self.pointer()?;
                let vertex = self.pointer()?;
                let other = self.pointer()?;
                let edge = self.pointer()?;
                self.skip(2)?;
                if edge == 0 {
                    if !matches!(self.raw()?, b'?' | b'+') {
                        return Err(self.bad());
                    }
                    Tip {
                        outline,
                        vertex,
                        next,
                    }
                } else {
                    Fin {
                        outline,
                        next,
                        vertex,
                        other,
                        edge,
                        forward: self.sense()?,
                    }
                }
            }
            18 => {
                self.skip(3)?;
                let point = self.pointer()?;
                self.real()?;
                self.pointer()?;
                Vertex(point)
            }
            19 => {
                let owner = self.pointer()?;
                let next = self.pointer()?;
                self.pointer()?;
                let shell = self.pointer()?;
                if extended {
                    self.pointer()?;
                }
                let solid = self.raw()? == b'S';
                if extended {
                    self.pointer()?;
                }
                Region {
                    owner,
                    next,
                    shell,
                    solid,
                }
            }
            29 => {
                self.skip(3)?;
                Point(self.vector()? * 1000.)
            }
            30..=32 | 38 | 50..=54 | 56 | 59 | 67 | 124 | 133 | 134 | 137 => {
                self.skip(4)?;
                Geometry {
                    forward: self.sense()?,
                    kind: self.geometry(k)?,
                }
            }
            40 | 41 => {
                if k == 40 {
                    self.real()?;
                    self.real()?;
                    self.int()?;
                    for _ in 0..4 {
                        self.real()?;
                    }
                } else {
                    self.raw()?;
                    self.raw()?;
                }
                for _ in 0..n {
                    self.vector()?;
                }
                Other
            }
            45 => Controls(self.reals(n)?),
            83 => Reals(self.reals(n)?),
            128 => KnotValues(self.reals(n)?),
            70 => {
                self.int()?;
                if extended {
                    self.byte()?;
                    self.logical()?;
                }
                self.skip(3)?;
                for _ in 0..if extended { 3 } else { 4 } {
                    self.int()?;
                }
                self.skip(2)?;
                if !extended {
                    self.int()?;
                    self.logical()?;
                }
                Other
            }
            74 | 176 => {
                let entries = self.count()?;
                if entries > n {
                    return Err(self.bad());
                }
                if extended {
                    self.int()?;
                }
                self.skip(if k == 176 { 3 } else { 1 })?;
                let parts = (0..entries)
                    .map(|_| self.pointer())
                    .collect::<Result<_>>()?;
                self.skip(n - entries)?;
                List(parts)
            }
            79 | 84 => {
                let text = self.chars(n)?;
                match String::from_utf8(text) {
                    Ok(text) => Text(text),
                    Err(_) => Other,
                }
            }
            80 => {
                self.skip(2)?;
                let typ = self.int()?;
                for _ in 0..8 {
                    self.byte()?;
                }
                if self.layout != Layout::Narrow {
                    self.pointer()?;
                }
                for _ in 0..if extended { 17 } else { 14 } {
                    self.logical()?;
                }
                for _ in 0..n {
                    self.byte()?;
                }
                Definition(typ)
            }
            81 => {
                self.int()?;
                let definition = self.pointer()?;
                let owner = self.pointer()?;
                self.skip(4)?;
                // retain the owner even when a single-valued attribute has no usable field
                let value = if n == 1 {
                    Some(self.pointer()?).filter(|&id| id != 0)
                } else {
                    self.skip(n)?;
                    None
                };
                Attribute {
                    definition,
                    owner,
                    value,
                }
            }
            82 => {
                for _ in 0..n {
                    self.int()?;
                }
                Other
            }
            98 => {
                let text = (0..n).map(|_| self.short()).collect::<Result<Vec<_>>>()?;
                String::from_utf16(&text).map_or(Other, Text)
            }
            100 => {
                self.int()?;
                self.skip(3)?;
                let (a, b, c) = (self.vector()?, self.vector()?, self.vector()?);
                let origin = self.vector()? * 1000.;
                let scale = self.real()?;
                self.int()?;
                let perspective = self.vector()?;
                if scale != 1.
                    || (perspective != ORIGIN && perspective != v3(UNSET, UNSET, UNSET))
                    || (extended && self.pointer()? != 0)
                {
                    return Err(Error::Placement);
                }
                Transform(
                    Placement::new(Affine {
                        x: v3(a.x, b.x, c.x),
                        y: v3(a.y, b.y, c.y),
                        z: v3(a.z, b.z, c.z),
                        origin,
                    })
                    .map_err(|_| Error::Placement)?,
                )
            }
            125 => {
                for _ in 0..4 {
                    self.interval()?;
                }
                self.byte()?;
                for _ in 0..12 {
                    self.raw()?;
                }
                self.skip(4)?;
                Other
            }
            126 => {
                let periodic = [self.logical()?, self.logical()?];
                let degree = [self.short()?, self.short()?];
                let controls = [self.count()?, self.count()?];
                self.byte()?;
                self.byte()?;
                let distinct = [self.count()?, self.count()?];
                let rational = self.logical()?;
                self.logical()?;
                self.logical()?;
                self.byte()?;
                let dim = self.short()? as usize;
                if dim != 3 + usize::from(rational) {
                    return Err(self.bad());
                }
                let net = self.pointer()?;
                let mult = [self.pointer()?, self.pointer()?];
                let values = [self.pointer()?, self.pointer()?];
                let axes = [0, 1].map(|i| Knots {
                    degree: degree[i] as usize,
                    controls: controls[i],
                    distinct: distinct[i],
                    mult: mult[i],
                    values: values[i],
                    periodic: periodic[i],
                });
                Patch { axes, dim, net }
            }
            127 => Counts((0..n).map(|_| self.short()).collect::<Result<_>>()?),
            135 => {
                self.byte()?;
                self.pointer()?;
                Other
            }
            136 => {
                let degree = self.short()? as usize;
                let controls = self.count()?;
                let dim = self.short()? as usize;
                let distinct = self.count()?;
                self.byte()?;
                let periodic = self.logical()?;
                self.logical()?;
                let rational = self.logical()?;
                if !(2..=3).contains(&dim.saturating_sub(usize::from(rational))) {
                    return Err(self.bad());
                }
                self.byte()?;
                let net = self.pointer()?;
                let axis = Knots {
                    degree,
                    controls,
                    distinct,
                    periodic,
                    mult: self.pointer()?,
                    values: self.pointer()?,
                };
                if dim == 3 + usize::from(rational) {
                    Curve { axis, net, dim }
                } else {
                    Other
                }
            }
            141 => {
                self.skip(4)?;
                Other
            }
            163 => {
                self.vector()?;
                self.vector()?;
                self.raw()?;
                self.interval()?;
                self.real()?;
                self.real()?;
                self.real()?;
                Other
            }
            204 => {
                self.byte()?;
                for _ in 0..n {
                    self.real()?;
                }
                Other
            }
            _ => return Err(Error::Unsupported(k)),
        })
    }

    fn geometry(&mut self, k: u16) -> Result<Geometry> {
        use Geometry::*;
        Ok(match k {
            30 => Line(self.vector()? * 1000., self.vector()?),
            31 | 32 => {
                let center = self.vector()? * 1000.;
                let normal = self.vector()?;
                let x = self.vector()?;
                let major = self.real()? * 1000.;
                let minor = if k == 31 { major } else { self.real()? * 1000. };
                Ellipse {
                    center,
                    normal,
                    x,
                    major,
                    minor,
                }
            }
            38 => {
                self.skip(6)?;
                Unsupported
            }
            50..=54 => {
                let p = self.vector()? * 1000.;
                let surface = match k {
                    50 => Plane(p, self.vector()?),
                    51 => Cylinder(p, self.vector()?, self.real()? * 1000.),
                    52 => Cone(
                        p,
                        self.vector()?,
                        self.real()? * 1000.,
                        self.real()? / self.real()?,
                    ),
                    53 => {
                        let r = self.real()? * 1000.;
                        self.vector()?;
                        Sphere(p, r)
                    }
                    _ => Torus(
                        p,
                        self.vector()?,
                        self.real()? * 1000.,
                        self.real()? * 1000.,
                    ),
                };
                self.vector()?;
                surface
            }
            56 => {
                self.raw()?;
                self.skip(3)?;
                for _ in 0..4 {
                    self.real()?;
                }
                self.skip(4)?;
                Unsupported
            }
            59 => {
                self.short()?;
                self.pointer()?;
                Unsupported
            }
            67 => {
                let sweep = Sweep(self.pointer()?, self.vector()?);
                self.real()?;
                sweep
            }
            124 | 134 => {
                let id = self.pointer()?;
                self.pointer()?;
                Spline(id)
            }
            133 => {
                let id = self.pointer()?;
                self.vector()?;
                self.vector()?;
                self.real()?;
                self.real()?;
                Trim(id)
            }
            137 => {
                self.skip(3)?;
                self.real()?;
                Unsupported
            }
            _ => return Err(Error::Unsupported(k)),
        })
    }
}
