//! The two directory rows and the parameter records of each IGES entity

use std::collections::HashMap;
use std::fmt::{Display, Write};

use feruscad_kernel::{Color, V3};

use super::IgesWriteError;

#[derive(Clone, Copy)]
pub(super) struct De(usize);

impl Display for De {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

pub(super) struct Entity {
    kind: usize,
    form: usize,
    status: &'static str,
    pub transform: Option<De>,
    pub color: Option<De>,
    label: String,
    data: String,
    column: usize,
}

impl Entity {
    pub fn new(kind: usize, form: usize) -> Self {
        let status = match kind {
            186 | 124 | 406 => "00000000",
            314 => "00000200",
            116 => "00010400",
            123 => "00010200",
            504 => "00010001",
            _ => "00010000",
        };
        let data = format!("{kind},");
        Self {
            kind,
            form,
            status,
            transform: None,
            color: None,
            label: String::new(),
            column: data.len(),
            data,
        }
    }

    pub fn named(&mut self, name: &str, property: De) {
        self.label.push_str(&name[..8.min(name.len())]);
        self.ints([0, 1]);
        self.add(property);
    }

    pub fn add(&mut self, value: impl Display) {
        // reserve the delimiter with the value, even when it is the final semicolon
        let start = self.data.len();
        write!(self.data, "{value},").unwrap();
        let width = self.data.len() - start;
        if self.column + width > 64 {
            self.data.insert(start, '\n');
            self.column = 0;
        }
        self.column += width;
    }

    pub fn ints(&mut self, values: impl IntoIterator<Item = usize>) {
        for v in values {
            self.add(v);
        }
    }

    pub fn real(&mut self, value: f64) {
        self.add(format_args!("{value:?}").to_string().replace('e', "D"));
    }

    pub fn reals(&mut self, values: impl IntoIterator<Item = f64>) {
        for v in values {
            self.real(v);
        }
    }

    pub fn xyz(&mut self, p: V3) {
        self.reals([p.x, p.y, p.z]);
    }
}

#[derive(Default)]
pub(super) struct File {
    directory: String,
    parameters: String,
    colors: HashMap<Color, De>,
    d: usize,
    p: usize,
    pub extent: f64,
}

impl File {
    pub fn put(&mut self, mut entity: Entity) -> De {
        let id = De(self.d + 1);
        let start = self.p + 1;
        entity.data.pop();
        entity.data.push(';');
        for row in entity.data.lines() {
            self.p += 1;
            writeln!(self.parameters, "{row:<64}{id:>8}P{:07}", self.p).unwrap();
        }
        let kind = entity.kind;
        let matrix = entity.transform.map_or(0, |v| v.0);
        let color = entity.color.map_or(0, |v| -(v.0 as i64));
        writeln!(
            self.directory,
            "{kind:8}{start:8}{:8}{:8}{:8}{:8}{matrix:8}{:8}{}D{:07}",
            0, 0, 0, 0, 0, entity.status, id.0
        )
        .unwrap();
        self.d += 2;
        writeln!(
            self.directory,
            "{kind:8}{:8}{color:8}{:8}{:8}                {:<8}        D{:07}",
            0,
            self.p + 1 - start,
            entity.form,
            entity.label,
            self.d
        )
        .unwrap();
        id
    }

    pub fn name(&mut self, name: &str) -> De {
        let mut property = Entity::new(406, 15);
        property.add(1);
        // PartName is at most 60 bytes, so even 60H...; fits in one record
        property.add(format_args!("{}H{name}", name.len()));
        self.put(property)
    }

    pub fn color(&mut self, rgb: Color) -> De {
        if let Some(&id) = self.colors.get(&rgb) {
            return id;
        }
        let mut e = Entity::new(314, 0);
        e.reals([rgb.red, rgb.green, rgb.blue].map(|c| 100.0 * f64::from(c) / 255.0));
        e.add("");
        let id = self.put(e);
        self.colors.insert(rgb, id);
        id
    }

    pub fn finish(self) -> Result<String, IgesWriteError> {
        if self.d > 9_999_999 || self.p > 9_999_999 {
            return Err(IgesWriteError::TooLarge);
        }
        let mut text = String::with_capacity(self.directory.len() + self.parameters.len() + 6 * 81);
        writeln!(text, "{:<72}S0000001", "FerusCAD IGES 5.3 manifold solids").unwrap();
        let global = [
            ",,8HFerusCAD,9Hmodel.igs,8HFerusCAD,8HFerusCAD,32,38,6,308,15,".to_owned(),
            "8HFerusCAD,1.0,2,2HMM,1,0.01,15H19700101.000000,1.0D-7,".to_owned(),
            format!("{:.16E},,,11,0,15H19700101.000000,;", self.extent.max(1.0)),
        ];
        for (i, row) in global.iter().enumerate() {
            writeln!(text, "{row:<72}G{:07}", i + 1).unwrap();
        }
        text.push_str(&self.directory);
        text.push_str(&self.parameters);
        writeln!(
            text,
            "S{:7}G{:7}D{:7}P{:7}{:40}T0000001",
            1,
            global.len(),
            self.d,
            self.p,
            ""
        )
        .unwrap();
        Ok(text)
    }
}
