//! Body colors and overrides on the original faces of a shell

use std::collections::HashMap;

use feruscad_kernel::{Color, FaceNumber, Painted, Tolerance, TrimmedBody, TrimmedError};

use super::book::{Book, Id};
use super::drawing::MOST_STEPS;
use super::links::{BODIES, SURFACES};
use super::scan::Value;
use crate::error::ImportError;

/// Most styles between a shape and its color
const MOST_DEEP: usize = 16;

/// A line style says nothing about the fill, even if the line has its own color
#[derive(Clone, Copy)]
enum Style {
    Lines,
    Unreadable,
    Fill(Color),
}

impl Style {
    fn color(self) -> Option<Color> {
        match self {
            Self::Fill(color) => Some(color),
            _ => None,
        }
    }

    /// The last readable fill wins across assignments on one item
    fn followed_by(self, next: Self) -> Self {
        match (self, next) {
            (_, Self::Fill(_)) | (Self::Lines, _) => next,
            _ => self,
        }
    }
}

type Styles = HashMap<Id, Style>;

#[derive(Default)]
pub(super) struct Colors {
    bodies: HashMap<Id, Color>,
    styled: Styles,
}

#[derive(Default)]
pub(super) struct FacePaint {
    base: Option<Color>,
    overrides: HashMap<FaceNumber, Color>,
    unreadable: usize,
}

impl Colors {
    pub(super) fn body(&self, id: Id) -> FacePaint {
        FacePaint {
            base: self.bodies.get(&id).copied(),
            ..FacePaint::default()
        }
    }

    pub(super) fn face(&self, id: Id, face: FaceNumber, paint: &mut FacePaint) {
        match self.styled.get(&id) {
            Some(&Style::Fill(color)) if Some(color) != paint.base => {
                paint.overrides.insert(face, color);
            }
            Some(Style::Unreadable) => paint.unreadable += 1,
            _ => {}
        }
    }
}

impl FacePaint {
    /// Only a fully styled body can inherit a color from its faces. Count all shells,
    /// including voids, before deciding what an unstyled triangle should show
    fn infer_base(&mut self, body: &TrimmedBody) {
        if self.base.is_some() || self.overrides.len() != body.faces.len() {
            return;
        }
        let mut counts = HashMap::new();
        let mut most = 0;
        for face in body.faces.ids() {
            let color = self.overrides[&face];
            let count = counts.entry(color).or_insert(0);
            *count += 1;
            if *count > most {
                most = *count;
                self.base = Some(color);
            }
        }
        self.overrides.retain(|_, color| Some(*color) != self.base);
    }

    pub(super) fn apply(
        mut self,
        body: &TrimmedBody,
        tolerance: Tolerance,
    ) -> Result<(Painted, usize), TrimmedError> {
        self.infer_base(body);
        let painted = if self.overrides.is_empty() {
            let mut plain = body.to_solid(tolerance)?.painted();
            if let Some(base) = self.base {
                plain = plain.with_color(base);
            }
            plain
        } else {
            body.to_painted(tolerance, self.base, |face| self.overrides.remove(&face))?
        };
        // a face that produced no triangles still has a style to account for
        Ok((painted, self.unreadable + self.overrides.len()))
    }
}

impl Book<'_> {
    /// Explicit body, shell and model colors, and the styles of individual faces
    pub(super) fn colors(&self) -> Colors {
        let mut styled = Styles::new();
        let mut known = Styles::new();
        for &id in ["STYLED_ITEM", "OVER_RIDING_STYLED_ITEM"]
            .iter()
            .flat_map(|word| self.all(word))
        {
            if let Ok((item, style)) = self.styled(id, &mut known) {
                let prior = styled.entry(item).or_insert(Style::Lines);
                *prior = prior.followed_by(style);
            }
        }
        if styled.is_empty() {
            return Colors::default();
        }
        let fill = |id| styled.get(&id).copied().and_then(Style::color);
        let mut bodies = HashMap::new();
        for &body in BODIES.iter().flat_map(|word| self.all(word)) {
            let of_shell = || {
                let mut shell = self.record(body).ok()?.id(1).ok()?;
                for _ in 0..MOST_STEPS {
                    if let Some(color) = fill(shell) {
                        return Some(color);
                    }
                    let r = self.record(shell).ok()?;
                    if r.word() != "ORIENTED_CLOSED_SHELL" {
                        break;
                    }
                    shell = r.id(2).ok()?;
                }
                None
            };
            if let Some(color) = fill(body).or_else(of_shell) {
                bodies.insert(body, color);
            }
        }
        for &model in self.all(SURFACES) {
            let own = self
                .record(model)
                .and_then(|r| r.ids(1))
                .unwrap_or_default();
            for shell in own {
                if let Some(color) = fill(shell).or_else(|| fill(model)) {
                    bodies.entry(shell).or_insert(color);
                }
            }
        }
        Colors { bodies, styled }
    }

    fn styled(&self, id: Id, known: &mut Styles) -> Result<(Id, Style), ImportError> {
        let r = self.record(id)?;
        let item = r.id(2)?;
        let styles = r.ids(1).unwrap_or_default();
        let style = styles
            .into_iter()
            .map(|id| self.style_in(id, 0, known))
            .reduce(Style::followed_by)
            .unwrap_or(Style::Unreadable);
        Ok((item, style))
    }

    fn style_in(&self, id: Id, depth: usize, known: &mut Styles) -> Style {
        if let Some(&style) = known.get(&id) {
            return style;
        }
        if depth > MOST_DEEP {
            return Style::Unreadable;
        }
        // a style that leads to itself has no color from there
        known.insert(id, Style::Unreadable);
        let style = self.style_at(id, depth, known).unwrap_or(Style::Unreadable);
        known.insert(id, style);
        style
    }

    fn style_at(&self, id: Id, depth: usize, known: &mut Styles) -> Option<Style> {
        let r = self.record(id).ok()?;
        match r.word() {
            "CURVE_STYLE" => return Some(Style::Lines),
            "COLOUR_RGB" => {
                let [red, green, blue] = [1, 2, 3].map(|i| r.real(i).ok());
                return Color::from_shares([red?, green?, blue?])
                    .ok()
                    .map(Style::Fill);
            }
            "DRAUGHTING_PRE_DEFINED_COLOUR" => {
                let [red, green, blue] = match r.text(0) {
                    "red" => [255, 0, 0],
                    "green" => [0, 255, 0],
                    "blue" => [0, 0, 255],
                    "yellow" => [255, 255, 0],
                    "magenta" => [255, 0, 255],
                    "cyan" => [0, 255, 255],
                    "black" => [0, 0, 0],
                    "white" => [255, 255, 255],
                    _ => return None,
                };
                return Some(Style::Fill(Color { red, green, blue }));
            }
            _ => {}
        }
        let links = r.values().iter().flat_map(|v| match v {
            Value::List(row) => row.as_slice(),
            v => std::slice::from_ref(v),
        });
        let mut found = None;
        for link in links {
            if let Value::Link(number) = link {
                let next = r.resolved(*number).map_or(Style::Unreadable, |child| {
                    self.style_in(child, depth + 1, known)
                });
                if matches!(next, Style::Fill(_)) {
                    return Some(next);
                }
                found = Some(found.unwrap_or(Style::Lines).followed_by(next));
            }
        }
        found
    }
}
