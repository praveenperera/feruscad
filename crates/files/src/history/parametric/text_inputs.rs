//! Texts, fonts and drawing files as inputs, what is drawn and measured from them, and parts that a
//! choice switches between

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use feruscad_kernel::{
    self as k, Affine2, Drawing, Font, FontError, Solid, TextAlign, TextError, TextOptions,
    Tolerance,
};
use feruscad_units::{Dimension, Quantity};
use thiserror::Error;

use super::super::frame::FrameError;
use super::super::rebuild::Step;
use super::super::shapes::surfaces::{MAX_SURFACE_DEPTH, SurfaceSolid};
use super::super::sketch::Sized;
use super::super::{
    Boolean, Edit, ModelError, ParametricModel, PlannedDirection, PlannedDrillHead, PlannedPart,
    PlannedPlane, PlannedSection, PlannedSketch, RebuildError,
};
use super::{Formula, FormulaError, FormulaExpr, Key, Parameters, Worked};
use crate::{ImportError, SvgScale, read_svg};

/// How far a stored measure may be from the one that is worked out again, in its own unit
const RESTORED: f64 = 1e-6;

/// Why a text, a font or a drawing does not work as an input, or makes no drawing
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ContentError {
    /// A text of one line cannot hold this character
    #[error("character {place}, U+{code:04X}, does not show in one line of text")]
    Hidden {
        /// Its place, from 1
        place: usize,
        /// Its Unicode number
        code: u32,
    },
    /// Nothing but blanks
    #[error("the text has only blanks")]
    Blank,
    /// Too few or too many characters
    #[error("the text has {found} characters, and {least} to {most} fit")]
    Length {
        /// How many there are
        found: usize,
        /// The fewest
        least: usize,
        /// The most
        most: usize,
    },
    /// The first limit is above the last one
    #[error("the limits of the text leave no length")]
    NoLength,
    /// The bytes are no font that the engine reads
    #[error("no font: {0}")]
    Font(FontError),
    /// The bytes are no drawing that the engine reads
    #[error("no drawing: {0}")]
    File(ImportError),
    /// The input holds something else
    #[error("expected {0}")]
    Kind(ContentKind),
    /// The font cannot set the text at this size
    #[error("{0}")]
    Text(TextError),
    /// The outlines cannot be moved or combined
    #[error("{0}")]
    Shape(k::ShapeError),
    /// The sketch has no outline with its sizes of now
    #[error("{0}")]
    Sketch(String),
    /// Drawings inside of drawings
    #[error("the drawing nests more than {MAX_SURFACE_DEPTH} steps")]
    Nesting,
    /// Only a drawing has bounds
    #[error("it is no drawing")]
    NoDrawing,
    /// It stands in an equation, and it has no size
    #[error("it has no size that an equation could use")]
    NoSize,
    /// Its value follows from a drawing or a font
    #[error("it follows from a drawing or a font. Edit those instead")]
    Derived,
    /// The stored value is not the one that the drawing gives
    #[error("the stored value {stored} does not match {found}")]
    Stale {
        /// In the file
        stored: String,
        /// Worked out again
        found: String,
    },
}

impl From<TextError> for ContentError {
    fn from(own: TextError) -> Self {
        Self::Text(own)
    }
}

impl From<k::ShapeError> for ContentError {
    fn from(own: k::ShapeError) -> Self {
        Self::Shape(own)
    }
}

/// What an input holds that is no number
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    /// One line of text
    Text,
    /// A TrueType or OpenType font
    Font,
    /// A drawing file
    Drawing,
}

impl fmt::Display for ContentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text => "a text",
            Self::Font => "a font",
            Self::Drawing => "a drawing file",
        })
    }
}

/// One line of characters that show, with limits for their number
#[derive(Clone, Debug, PartialEq)]
pub struct TextInput {
    text: String,
    limits: RangeInclusive<usize>,
}

impl TextInput {
    /// Checks the characters and their number
    pub fn new(
        text: impl Into<String>,
        limits: RangeInclusive<usize>,
    ) -> Result<Self, ContentError> {
        let text = text.into();
        let (least, most) = (*limits.start(), *limits.end());
        if least > most {
            return Err(ContentError::NoLength);
        }
        if let Some((place, own)) = (1..).zip(text.chars()).find(|(_, own)| is_hidden(*own)) {
            let code = u32::from(own);
            return Err(ContentError::Hidden { place, code });
        }
        let is_blank = |own: char| own.is_whitespace() || own == '\u{2800}';
        if least > 0 && !text.is_empty() && text.chars().all(is_blank) {
            return Err(ContentError::Blank);
        }
        let found = text.chars().count();
        if !limits.contains(&found) {
            return Err(ContentError::Length { found, least, most });
        }
        Ok(Self { text, limits })
    }

    /// The characters
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// How many characters it takes
    pub fn limits(&self) -> &RangeInclusive<usize> {
        &self.limits
    }
}

/// Controls, joiners, marks for the direction of text, tags and private characters
fn is_hidden(own: char) -> bool {
    own.is_control()
        || matches!(
            own,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{e000}'..='\u{f8ff}'
                | '\u{fdd0}'..='\u{fdef}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{ffff}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{10ffff}'
        )
}

/// A font that the engine has read
#[derive(Clone, Debug)]
pub struct FontInput(Arc<Font>);

impl FontInput {
    /// Reads the tables of the font
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Result<Self, ContentError> {
        let font = Font::parse(bytes).map_err(ContentError::Font)?;
        Ok(Self(Arc::new(font)))
    }

    /// The file of the font
    pub fn bytes(&self) -> &[u8] {
        self.0.bytes()
    }
}

impl PartialEq for FontInput {
    fn eq(&self, other: &Self) -> bool {
        self.bytes() == other.bytes()
    }
}

/// An SVG file whose outlines make one drawing at the scale of the file
#[derive(Clone, Debug)]
pub struct DrawingInput {
    bytes: Arc<[u8]>,
    drawing: Arc<Drawing>,
}

impl DrawingInput {
    /// Reads all outlines of an SVG file as one drawing
    pub fn svg(bytes: impl Into<Arc<[u8]>>) -> Result<Self, ContentError> {
        let bytes = bytes.into();
        let drawing = read_svg(&bytes, SvgScale::FromFile).and_then(|file| file.drawing());
        let drawing = Arc::new(drawing.map_err(ContentError::File)?);
        Ok(Self { bytes, drawing })
    }

    /// The file
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Its outlines
    pub fn drawing(&self) -> &Drawing {
        &self.drawing
    }
}

impl PartialEq for DrawingInput {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

/// An input that is no number and no choice
#[derive(Clone, Debug, PartialEq)]
pub enum ContentInput {
    /// One line of text
    Text(TextInput),
    /// A font
    Font(FontInput),
    /// A drawing file
    Drawing(DrawingInput),
}

impl ContentInput {
    /// What it holds
    pub fn kind(&self) -> ContentKind {
        match self {
            Self::Text(_) => ContentKind::Text,
            Self::Font(_) => ContentKind::Font,
            Self::Drawing(_) => ContentKind::Drawing,
        }
    }

    /// Its length in characters or bytes, which stands for it where only a number fits
    fn length(&self) -> Quantity {
        let length = match self {
            Self::Text(own) => own.text.chars().count(),
            Self::Font(own) => own.bytes().len(),
            Self::Drawing(own) => own.bytes.len(),
        };
        Quantity::number(length as f64)
    }
}

/// The letters of a drawing
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Words {
    /// Those of a text input
    Input(Key),
    /// Always the same
    Fixed(String),
}

/// A flat drawing that follows from inputs and equations
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedDrawing {
    /// Text on one baseline that starts at the origin
    Text {
        /// The input with the font
        font: Key,
        /// The letters
        words: Words,
        /// The height of a line without gaps
        size: Formula,
        /// Which part of the line stands at the origin
        align: TextAlign,
    },
    /// The outlines of a drawing input
    File(Key),
    /// The outline of a sketch, with its holes
    Sketch(Box<PlannedSketch>),
    /// Another one with the middle of its bounds at the origin
    Centered(Box<Self>),
    /// Another one at another place
    Moved {
        /// What moves
        base: Box<Self>,
        /// How far along x and y
        by: Box<[Formula; 2]>,
    },
    /// Two drawings as one
    Combined {
        /// What it starts with
        base: Box<Self>,
        /// What the tool does
        op: Boolean,
        /// The other one
        tool: Box<Self>,
    },
}

impl PlannedDrawing {
    fn children(&self) -> impl Iterator<Item = &Self> {
        let both = match self {
            Self::Text { .. } | Self::File(_) | Self::Sketch(_) => [None, None],
            Self::Centered(base) | Self::Moved { base, .. } => [Some(base), None],
            Self::Combined { base, tool, .. } => [Some(base), Some(tool)],
        };
        both.into_iter().flatten().map(Box::as_ref)
    }

    fn is_deeper_than(&self, most: usize) -> bool {
        match most.checked_sub(1) {
            None => true,
            Some(rest) => self.children().any(|own| own.is_deeper_than(rest)),
        }
    }

    fn collect(&self, found: &mut BTreeSet<Key>) {
        match self {
            Self::Text {
                font, words, size, ..
            } => {
                found.insert(font.clone());
                if let Words::Input(name) = words {
                    found.insert(name.clone());
                }
                found.extend(size.parameters());
            }
            Self::File(name) => {
                found.insert(name.clone());
            }
            Self::Sketch(sketch) => {
                let sizes = sketch.sizes();
                found.extend(sizes.iter().flat_map(|own| own.formula.parameters()));
            }
            Self::Moved { by, .. } => found.extend(by.iter().flat_map(Formula::parameters)),
            Self::Centered(_) | Self::Combined { .. } => {}
        }
        for own in self.children() {
            own.collect(found);
        }
    }

    fn rename(&mut self, from: &Key, to: &Key) {
        let follow = |name: &mut Key| {
            if name == from {
                *name = to.clone();
            }
        };
        match self {
            Self::Text {
                font, words, size, ..
            } => {
                follow(font);
                if let Words::Input(name) = words {
                    follow(name);
                }
                *size = size.renamed(from, to);
            }
            Self::File(name) => follow(name),
            Self::Sketch(sketch) => {
                for own in sketch.formulas_mut() {
                    *own = own.renamed(from, to);
                }
            }
            Self::Centered(base) => base.rename(from, to),
            Self::Moved { base, by } => {
                base.rename(from, to);
                **by = by.each_ref().map(|own| own.renamed(from, to));
            }
            Self::Combined { base, tool, .. } => {
                base.rename(from, to);
                tool.rename(from, to);
            }
        }
    }

    fn made(&self, name: &Key, known: &Parameters) -> Result<Drawing, FormulaError> {
        let failed = |why: ContentError| content_error(name, why);
        let mm = |own| known.as_kind(own, Dimension::LENGTH);
        match self {
            Self::Text {
                font,
                words,
                size,
                align,
            } => {
                let letters = match words {
                    Words::Input(input) => known.drawn.text(input)?,
                    Words::Fixed(letters) => letters,
                };
                let options = TextOptions {
                    size: mm(size)?,
                    align: *align,
                    ..TextOptions::default()
                };
                let made = known.drawn.font(font)?.draw(letters, &options);
                made.map_err(|own| failed(own.into()))
            }
            Self::File(input) => Ok(known.drawn.file(input)?.clone()),
            Self::Sketch(sketch) => {
                let solved = sketch.solved(known);
                let solved = solved.map_err(|own| failed(ContentError::Sketch(own.to_string())))?;
                Ok(solved.drawing)
            }
            Self::Centered(base) => {
                let centered = base.made(name, known)?.centered(k::v2(0., 0.));
                centered.map_err(|own| failed(own.into()))
            }
            Self::Moved { base, by } => {
                let shift = Affine2::shift(mm(&by[0])?, mm(&by[1])?);
                let moved = base.made(name, known)?.moved(shift);
                moved.map_err(|own| failed(own.into()))
            }
            Self::Combined { base, op, tool } => {
                let (base, tool) = (base.made(name, known)?, tool.made(name, known)?);
                let made = match op {
                    Boolean::Join => base.join(&tool),
                    Boolean::Cut => base.cut(&tool),
                    Boolean::Common => base.common(&tool),
                };
                made.map_err(|own| failed(own.into()))
            }
        }
    }
}

/// A length that the bounds of a drawing have
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawnBound {
    /// From the left to the right edge
    Width,
    /// From the lower to the upper edge
    Height,
    /// The x of the left edge
    Left,
    /// The y of the lower edge
    Bottom,
    /// The x of the right edge
    Right,
    /// The y of the upper edge
    Top,
}

impl DrawnBound {
    fn of(self, drawing: &Drawing) -> f64 {
        let own = drawing.bounds();
        match self {
            Self::Width => own.width(),
            Self::Height => own.height(),
            Self::Left => own.low().x,
            Self::Bottom => own.low().y,
            Self::Right => own.high().x,
            Self::Top => own.high().y,
        }
    }
}

/// How a parameter follows from a drawing or a font
#[derive(Clone, Debug, PartialEq)]
pub enum DrawnRule {
    /// The drawing itself. An equation reads it as its area
    Drawing(PlannedDrawing),
    /// A length of the bounds of a named drawing
    Bound {
        /// The parameter with the drawing
        drawing: Key,
        /// Which length
        bound: DrawnBound,
    },
    /// The size of a font at which flat capitals have this height
    CapitalSize {
        /// The input with the font
        font: Key,
        /// The height of the capitals
        height: Formula,
    },
}

impl DrawnRule {
    /// The inputs and parameters that it reads
    pub fn needs(&self) -> BTreeSet<Key> {
        let mut found = BTreeSet::new();
        match self {
            Self::Drawing(plan) => plan.collect(&mut found),
            Self::Bound { drawing, .. } => {
                found.insert(drawing.clone());
            }
            Self::CapitalSize { font, height } => {
                found.insert(font.clone());
                found.extend(height.parameters());
            }
        }
        found
    }

    fn renamed(&self, from: &Key, to: &Key) -> Self {
        let named = |name: &Key| if name == from { to } else { name }.clone();
        match self {
            Self::Drawing(plan) => {
                let mut plan = plan.clone();
                plan.rename(from, to);
                Self::Drawing(plan)
            }
            Self::Bound { drawing, bound } => Self::Bound {
                drawing: named(drawing),
                bound: *bound,
            },
            Self::CapitalSize { font, height } => Self::CapitalSize {
                font: named(font),
                height: height.renamed(from, to),
            },
        }
    }

    fn value(&self, name: &Key, known: &mut Parameters) -> Result<Quantity, FormulaError> {
        let mm = |own| Quantity::new(own, Dimension::LENGTH);
        Ok(match self {
            Self::Drawing(plan) => {
                let made = plan.made(name, known)?;
                let area = Quantity::new(made.area(), Dimension::AREA);
                known.drawn.made.insert(name.clone(), Arc::new(made));
                area
            }
            Self::Bound { drawing, bound } => {
                let made = known.drawn.made.get(drawing);
                let made = made.ok_or_else(|| content_error(drawing, ContentError::NoDrawing))?;
                mm(bound.of(made))
            }
            Self::CapitalSize { font, height } => {
                let height = known.as_kind(height, Dimension::LENGTH)?;
                let size = known.drawn.font(font)?.size_for_capitals(height);
                mm(size.map_err(|own| content_error(name, own.into()))?)
            }
        })
    }
}

fn content_error(name: &Key, why: ContentError) -> FormulaError {
    FormulaError::Content {
        name: name.clone(),
        why: Box::new(why),
    }
}

/// What the value of a formula follows from besides the parameters in its expression
///
/// Few formulas follow from a drawing, so all the others hold one empty pointer
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Follows(Option<Arc<BTreeSet<Key>>>);

impl Follows {
    fn new(names: BTreeSet<Key>) -> Self {
        Self((!names.is_empty()).then(|| Arc::new(names)))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &Key> {
        self.0.iter().flat_map(|own| own.iter())
    }

    pub(super) fn join(&mut self, other: Self) {
        match (&mut self.0, other.0) {
            (Some(own), Some(other)) => Arc::make_mut(own).extend(other.iter().cloned()),
            (own @ None, other) => *own = other,
            (Some(_), None) => {}
        }
    }

    pub(super) fn renamed(&self, from: &Key, to: &Key) -> Self {
        let named = |name: &Key| if name == from { to } else { name }.clone();
        Self::new(self.names().map(named).collect())
    }
}

/// The inputs without a size, the parameters that follow from them, and the drawings of now
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    inputs: BTreeMap<Key, ContentInput>,
    rules: BTreeMap<Key, DrawnRule>,
    made: BTreeMap<Key, Arc<Drawing>>,
}

impl Drawn {
    pub(super) fn has_input(&self, name: &Key) -> bool {
        self.inputs.contains_key(name)
    }

    pub(super) fn length(&self, name: &Key) -> Option<Quantity> {
        self.inputs.get(name).map(ContentInput::length)
    }

    /// Lengths in place of the inputs, for equations that follow them without reading a number
    pub(super) fn placeholders(&self) -> BTreeMap<Key, Worked> {
        let own = self.inputs.iter();
        own.map(|(name, own)| {
            let length = own.length();
            (name.clone(), Worked::new(length, length.value))
        })
        .collect()
    }

    pub(super) fn check_editable(&self, name: &Key) -> Result<(), FormulaError> {
        if let Some(own) = self.inputs.get(name) {
            return Err(content_error(name, ContentError::Kind(own.kind())));
        }
        if self.rules.contains_key(name) {
            return Err(content_error(name, ContentError::Derived));
        }
        Ok(())
    }

    fn input(&self, name: &Key) -> Result<&ContentInput, FormulaError> {
        let found = self.inputs.get(name);
        found.ok_or_else(|| FormulaError::Unknown { name: name.clone() })
    }

    fn text(&self, name: &Key) -> Result<&str, FormulaError> {
        match self.input(name)? {
            ContentInput::Text(own) => Ok(own.as_str()),
            _ => Err(content_error(name, ContentError::Kind(ContentKind::Text))),
        }
    }

    fn font(&self, name: &Key) -> Result<&Font, FormulaError> {
        match self.input(name)? {
            ContentInput::Font(own) => Ok(&own.0),
            _ => Err(content_error(name, ContentError::Kind(ContentKind::Font))),
        }
    }

    fn file(&self, name: &Key) -> Result<&Drawing, FormulaError> {
        match self.input(name)? {
            ContentInput::Drawing(own) => Ok(own.drawing()),
            _ => Err(content_error(
                name,
                ContentError::Kind(ContentKind::Drawing),
            )),
        }
    }

    pub(super) fn write(&mut self, name: &Key, text: &str) -> Result<(), FormulaError> {
        self.text(name)?;
        if let Some(ContentInput::Text(own)) = self.inputs.get_mut(name) {
            let limits = own.limits.clone();
            *own = TextInput::new(text, limits).map_err(|why| content_error(name, why))?;
        }
        Ok(())
    }

    pub(super) fn load(&mut self, name: &Key, bytes: &Arc<[u8]>) -> Result<(), FormulaError> {
        let next = match self.input(name)? {
            ContentInput::Text(_) => Err(ContentError::Kind(ContentKind::Text)),
            ContentInput::Font(_) => FontInput::new(bytes.clone()).map(ContentInput::Font),
            ContentInput::Drawing(_) => DrawingInput::svg(bytes.clone()).map(ContentInput::Drawing),
        };
        let next = next.map_err(|why| content_error(name, why))?;
        self.inputs.insert(name.clone(), next);
        Ok(())
    }

    pub(super) fn renamed(&self, from: &Key, to: &Key) -> Self {
        let named = |name: &Key| if name == from { to } else { name }.clone();
        let inputs = self.inputs.iter();
        let rules = self.rules.iter();
        let made = self.made.iter();
        Self {
            inputs: inputs
                .map(|(name, own)| (named(name), own.clone()))
                .collect(),
            rules: rules
                .map(|(name, own)| (named(name), own.renamed(from, to)))
                .collect(),
            made: made.map(|(name, own)| (named(name), own.clone())).collect(),
        }
    }

    /// Draws and measures everything again, and puts the results into the equations
    pub(super) fn resolved(&self, formulas: &mut [(Key, Formula)]) -> Result<Self, FormulaError> {
        for (name, formula) in formulas.iter() {
            if self.inputs.contains_key(name) {
                return Err(FormulaError::Twice { name: name.clone() });
            }
            if !self.rules.contains_key(name) {
                self.check_sizes(formula)?;
            }
        }
        let known = Parameters {
            drawn: Self {
                inputs: self.inputs.clone(),
                ..Self::default()
            },
            ..Parameters::default()
        };
        let rows = formulas.iter().enumerate();
        let mut draft = Draft {
            rules: &self.rules,
            rows: rows.map(|(row, (name, _))| (name.clone(), row)).collect(),
            formulas,
            known,
        };
        for name in self.rules.keys() {
            draft.settle(name, &mut Vec::new())?;
        }
        Ok(Self {
            inputs: self.inputs.clone(),
            rules: self.rules.clone(),
            made: draft.known.drawn.made,
        })
    }

    /// Refuses an equation that reads an input as if it were a number
    pub(super) fn check_sizes(&self, formula: &Formula) -> Result<(), FormulaError> {
        if self.inputs.is_empty() {
            return Ok(());
        }
        let mut read = BTreeSet::new();
        formula.0.collect(&mut read);
        match read.iter().find(|name| self.inputs.contains_key(*name)) {
            Some(name) => Err(content_error(name, ContentError::NoSize)),
            None => Ok(()),
        }
    }
}

struct Draft<'a> {
    rules: &'a BTreeMap<Key, DrawnRule>,
    rows: BTreeMap<Key, usize>,
    formulas: &'a mut [(Key, Formula)],
    known: Parameters,
}

impl Draft<'_> {
    fn settle(&mut self, name: &Key, above: &mut Vec<Key>) -> Result<(), FormulaError> {
        if self.known.values.contains_key(name) || self.known.drawn.has_input(name) {
            return Ok(());
        }
        if let Some(first) = above.iter().position(|own| own == name) {
            let names = above.split_off(first);
            return Err(FormulaError::Circle { names });
        }
        let Some(&row) = self.rows.get(name) else {
            return Err(FormulaError::Unknown { name: name.clone() });
        };
        let rule = self.rules.get(name);
        let needs = rule.map_or_else(|| self.formulas[row].1.parameters(), DrawnRule::needs);
        above.push(name.clone());
        for need in &needs {
            self.settle(need, above)?;
        }
        above.pop();
        if let Some(rule) = rule {
            let value = rule.value(name, &mut self.known)?;
            self.formulas[row].1 = Formula(FormulaExpr::Value(value), Follows::new(needs));
        }
        let worked = self.known.worked(&self.formulas[row].1)?;
        self.known.values.insert(name.clone(), worked);
        Ok(())
    }
}

/// Texts, fonts and drawings
impl Parameters {
    /// Declares an input that is no number
    pub fn with_content(mut self, name: Key, input: ContentInput) -> Result<Self, FormulaError> {
        if self.choices.contains_key(&name)
            || self.values.contains_key(&name)
            || self.drawn.has_input(&name)
        {
            return Err(FormulaError::Twice { name });
        }
        self.drawn.inputs.insert(name, input);
        Ok(self)
    }

    /// Adds a parameter that follows from a drawing or a font
    pub fn with_drawn(mut self, name: Key, rule: DrawnRule) -> Result<Self, FormulaError> {
        rule.check(&name)?;
        self.drawn.rules.insert(name.clone(), rule);
        self.with_equations(vec![(name, Formula::number(0.))])
    }

    /// Takes back inputs and rules whose parameters are there with their stored values, and refuses
    /// a value that no longer follows from its rule
    pub fn restore_drawn(
        self,
        inputs: Vec<(Key, ContentInput)>,
        rules: Vec<(Key, DrawnRule)>,
    ) -> Result<Self, FormulaError> {
        let mut next = inputs
            .into_iter()
            .try_fold(self.clone(), |own, (name, input)| {
                own.with_content(name, input)
            })?;
        for (name, rule) in rules {
            rule.check(&name)?;
            if self.rules.contains_key(&name) || self.bindings.contains_key(&name) {
                return Err(FormulaError::Twice { name });
            }
            if next.drawn.rules.insert(name.clone(), rule).is_some() {
                return Err(FormulaError::Twice { name });
            }
        }
        let next = next.resolved(next.formulas.clone())?;
        for name in next.drawn.rules.keys() {
            let (stored, found) = (self.value(name)?, next.value(name)?);
            if stored.dimension != found.dimension
                || (stored.value - found.value).abs() > RESTORED * found.value.abs().max(1.)
            {
                let why = ContentError::Stale {
                    stored: stored.to_string(),
                    found: found.to_string(),
                };
                return Err(content_error(name, why));
            }
        }
        Ok(next)
    }

    /// The inputs that are no numbers and no choices
    pub fn contents(&self) -> impl Iterator<Item = (&Key, &ContentInput)> {
        self.drawn.inputs.iter()
    }

    /// One of them
    pub fn content(&self, name: &Key) -> Option<&ContentInput> {
        self.drawn.inputs.get(name)
    }

    /// The parameters that follow from drawings and fonts
    pub fn drawn_rules(&self) -> impl Iterator<Item = (&Key, &DrawnRule)> {
        self.drawn.rules.iter()
    }

    /// How a parameter follows from a drawing or a font, if it does
    pub fn drawn_rule(&self, name: &Key) -> Option<&DrawnRule> {
        self.drawn.rules.get(name)
    }

    /// The drawing of a parameter with the inputs of now
    pub fn drawing(&self, name: &Key) -> Option<&Drawing> {
        self.drawn.made.get(name).map(Arc::as_ref)
    }

    /// What an exported file, which holds only numbers, has to say about texts, files and drawings
    pub(crate) fn drawn_notes(&self) -> impl Iterator<Item = String> {
        let inputs = self.contents().map(|(name, input)| {
            let own = match input {
                ContentInput::Text(own) => format!("Text {name} = {:?}", own.as_str()),
                ContentInput::Font(_) | ContentInput::Drawing(_) => format!("The file of {name}"),
            };
            format!("{own} is fixed at export. Change it in FerusCAD and re-export.")
        });
        let rules = self.drawn_rules().map(|(name, _)| {
            format!(
                "p_{name} is the value at export and no longer follows from its drawing or font."
            )
        });
        inputs.chain(rules)
    }

    fn drawing_of(&self, name: &Key) -> Result<&Drawing, FormulaError> {
        let found = self.drawing(name);
        found.ok_or_else(|| content_error(name, ContentError::NoDrawing))
    }
}

impl DrawnRule {
    fn check(&self, name: &Key) -> Result<(), FormulaError> {
        match self {
            Self::Drawing(plan) if plan.is_deeper_than(MAX_SURFACE_DEPTH) => {
                Err(content_error(name, ContentError::Nesting))
            }
            _ => Ok(()),
        }
    }
}

impl ParametricModel {
    /// The model with another text in a text input
    pub fn with_text(&self, name: &Key, text: &str) -> Result<Self, ModelError> {
        self.with_edits(&[Edit::Text(name.clone(), text.into())])
    }

    /// The model with another file in a font or a drawing input
    pub fn with_file(&self, name: &Key, bytes: impl Into<Arc<[u8]>>) -> Result<Self, ModelError> {
        self.with_edits(&[Edit::File(name.clone(), bytes.into())])
    }
}

/// The name of an input or a parameter where geometry reads it. A new name reaches it as it reaches
/// every equation
#[derive(Clone, Debug, PartialEq)]
pub struct Reference(Formula);

impl Reference {
    /// Points at a parameter
    pub fn new(name: &Key) -> Self {
        Self(Formula::of(name))
    }

    /// What it points at
    pub fn name(&self) -> &Key {
        match self.0.view() {
            FormulaExpr::Parameter(name) => name,
            _ => unreachable!("a reference holds one name"),
        }
    }
}

/// What a drawing does to the face that it lies on
#[derive(Clone, Debug, PartialEq)]
pub enum FaceWork {
    /// Stands out this far
    Raised(Formula),
    /// Goes in this deep
    Engraved(Formula),
    /// Goes through the wall
    Pierced,
}

impl FaceWork {
    fn size(&self) -> Option<&Formula> {
        match self {
            Self::Raised(own) | Self::Engraved(own) => Some(own),
            Self::Pierced => None,
        }
    }

    fn size_mut(&mut self) -> Option<&mut Formula> {
        match self {
            Self::Raised(own) | Self::Engraved(own) => Some(own),
            Self::Pierced => None,
        }
    }
}

/// Solids from drawings, and holes that go with them
#[derive(Clone, Debug, PartialEq)]
pub enum DrawnSolid {
    /// Everything between a drawing on a plane and a height over it, which may be below zero
    Extrude {
        /// The parameter with the drawing
        drawing: Reference,
        /// Where it lies
        on: PlannedPlane,
        /// How high
        height: Formula,
    },
    /// A drawing that follows a face of a solid
    OnFace {
        /// The solid
        base: Box<SurfaceSolid>,
        /// The parameter with the drawing
        drawing: Reference,
        /// Where on the face its origin lies
        at: Box<[Formula; 3]>,
        /// Where its y points
        up: PlannedDirection,
        /// What it does there
        work: FaceWork,
    },
    /// A hole with the outline of a sketch, against the side that its plane faces
    Punch {
        /// The solid
        base: Box<SurfaceSolid>,
        /// The outline and its plane
        section: Box<PlannedSection>,
        /// How deep, or all the way through
        depth: Option<Formula>,
    },
    /// A drilled hole that widens at its mouth
    Drill {
        /// The solid
        base: Box<SurfaceSolid>,
        /// The mouth
        at: Box<[Formula; 3]>,
        /// Where the drill goes
        way: PlannedDirection,
        /// The radius of the hole
        radius: Formula,
        /// How deep, or all the way through
        depth: Option<Formula>,
        /// The widening
        head: PlannedDrillHead,
    },
}

impl DrawnSolid {
    pub(in crate::history::parametric) fn base(&self) -> Option<&SurfaceSolid> {
        match self {
            Self::Extrude { .. } => None,
            Self::OnFace { base, .. } | Self::Punch { base, .. } | Self::Drill { base, .. } => {
                Some(base)
            }
        }
    }

    pub(in crate::history::parametric) fn section(&self) -> Option<&PlannedSection> {
        match self {
            Self::Punch { section, .. } => Some(section),
            _ => None,
        }
    }

    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = Vec::new();
        match self {
            Self::Extrude {
                drawing,
                on,
                height,
            } => {
                all.push(&mut drawing.0);
                all.extend(on.formulas_mut());
                all.push(height);
            }
            Self::OnFace {
                base,
                drawing,
                at,
                up,
                work,
            } => {
                all.extend(base.formulas_mut());
                all.push(&mut drawing.0);
                all.extend(at.iter_mut());
                all.extend(up.formulas_mut());
                all.extend(work.size_mut());
            }
            Self::Punch {
                base,
                section,
                depth,
            } => {
                all.extend(base.formulas_mut());
                all.extend(section.on.formulas_mut());
                all.extend(section.sketch.formulas_mut());
                all.extend(depth);
            }
            Self::Drill {
                base,
                at,
                way,
                radius,
                depth,
                head,
            } => {
                all.extend(base.formulas_mut());
                all.extend(at.iter_mut());
                all.extend(way.formulas_mut());
                all.push(radius);
                all.extend(depth);
                all.extend(match head {
                    PlannedDrillHead::Plain => Vec::new(),
                    PlannedDrillHead::Counterbore { radius, depth } => vec![radius, depth],
                    PlannedDrillHead::Countersink { radius, angle } => vec![radius, angle],
                });
            }
        }
        all
    }

    /// The sizes without those of the section, after a look whether its drawing is there
    pub(in crate::history::parametric) fn sizes(
        &self,
        of: &Key,
        parameters: &Parameters,
    ) -> Result<Vec<Sized<'_>>, ModelError> {
        let mut all = Vec::new();
        match self {
            Self::Extrude {
                drawing,
                on,
                height,
            } => {
                drawing.check(of, parameters)?;
                all.extend(on.sizes());
                all.push(Sized::length("height", height));
            }
            Self::OnFace {
                drawing,
                at,
                up,
                work,
                ..
            } => {
                drawing.check(of, parameters)?;
                all.extend(at.iter().map(|own| Sized::length("place", own)));
                all.extend(up.sizes());
                all.extend(work.size().map(|own| Sized::positive("relief", own)));
            }
            Self::Punch { depth, .. } => {
                all.extend(depth.iter().map(|own| Sized::positive("depth", own)));
            }
            Self::Drill {
                at,
                way,
                radius,
                depth,
                head,
                ..
            } => {
                all.extend(at.iter().map(|own| Sized::length("mouth", own)));
                all.extend(way.sizes());
                all.push(Sized::positive("radius", radius));
                all.extend(depth.iter().map(|own| Sized::positive("depth", own)));
                all.extend(head.sizes());
            }
        }
        Ok(all)
    }

    /// Makes it from its solid and its sketch, which are there when it has them
    pub(in crate::history::parametric) fn build(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
        base: Option<Solid>,
        sheet: Option<k::Sheet>,
    ) -> Result<Solid, RebuildError> {
        let failed = |why: String| RebuildError::Operation {
            of: step.to_string(),
            why,
        };
        let refused = |why| RebuildError::Formula {
            of: step.to_string(),
            why,
        };
        let mm = |own: &Formula| {
            let own = parameters.as_kind(own, Dimension::LENGTH);
            own.map_err(refused)
        };
        let point =
            |at: &[Formula; 3]| Ok::<_, RebuildError>(k::v3(mm(&at[0])?, mm(&at[1])?, mm(&at[2])?));
        let framed = |own: FrameError| step.frame(own);
        let base = || base.ok_or_else(|| failed("it has no solid to work on".into()));
        match self {
            Self::Extrude {
                drawing,
                on,
                height,
            } => {
                let made = parameters.drawing_of(drawing.name()).map_err(refused)?;
                let sheet = made.clone().on(on.resolve(parameters).map_err(framed)?);
                let made = sheet.extrude(mm(height)?, Tolerance::STANDARD);
                made.map_err(step.shape())
            }
            Self::OnFace {
                drawing,
                at,
                up,
                work,
                ..
            } => {
                let base = base()?;
                let made = parameters.drawing_of(drawing.name()).map_err(refused)?;
                let up = up.resolve(parameters).map_err(framed)?;
                let skin = base.skin_at(point(at)?, up);
                let skin = skin.map_err(|own| failed(own.to_string()))?;
                let (areas, tolerance) = (made.profiles(), Tolerance::STANDARD);
                let made = match work {
                    FaceWork::Raised(own) => base.raised(areas, &skin, mm(own)?, tolerance),
                    FaceWork::Engraved(own) => base.engraved(areas, &skin, mm(own)?, tolerance),
                    FaceWork::Pierced => base.pierced(areas, &skin, tolerance),
                };
                made.map_err(|own| failed(own.to_string()))
            }
            Self::Punch { depth, .. } => {
                let sheet = sheet.ok_or_else(|| failed("it has no outline".into()))?;
                let options = k::PunchOptions {
                    depth: depth.as_ref().map(mm).transpose()?,
                    ..k::PunchOptions::default()
                };
                base()?.punch(&sheet, &options).map_err(step.shape())
            }
            Self::Drill {
                at,
                way,
                radius,
                depth,
                head,
                ..
            } => {
                let way = way.resolve(parameters).map_err(framed)?;
                let mut drill = k::DrillOptions::through(point(at)?, way, mm(radius)?);
                drill.depth = depth.as_ref().map(mm).transpose()?;
                drill.head = step.drill_head(parameters, head)?;
                let base = base()?;
                let (made, _) = base
                    .drill_traced(&drill)
                    .map_err(|why| RebuildError::Drill {
                        of: step.to_string(),
                        why,
                    })?;
                let named = made.with_new_faces_named(step.name.as_str(), &base);
                step.check_head(&named.map_err(step.lost())?, &drill)?;
                Ok(made)
            }
        }
    }
}

impl Reference {
    fn check(&self, of: &Key, parameters: &Parameters) -> Result<(), ModelError> {
        let found = parameters.drawing_of(self.name());
        found.map(drop).map_err(|why| ModelError::Formula {
            of: of.to_string(),
            why,
        })
    }
}

/// The definitions of one part that a choice switches between. The part itself is the selected one,
/// and the others wait here
#[derive(Clone, Debug, PartialEq)]
pub(in crate::history::parametric) struct PartArms {
    choice: Reference,
    selected: String,
    others: BTreeMap<String, PlannedPart>,
}

/// Parts with a definition for each label of a choice
impl PlannedPart {
    /// The part that a choice selects. All definitions have the same name, and none has a choice of
    /// its own
    pub fn by_choice(
        choice: &Key,
        selected: &str,
        arms: Vec<(String, Self)>,
    ) -> Result<Self, ModelError> {
        let refused = |why| ModelError::Formula {
            of: choice.to_string(),
            why: FormulaError::Choice(choice.clone(), why),
        };
        let mut others = BTreeMap::new();
        for (label, part) in arms {
            if part.arms.is_some() {
                return Err(refused("a part follows one choice"));
            }
            if others.insert(label, part).is_some() {
                return Err(refused("two parts for one label"));
            }
        }
        let own = others.remove(selected);
        let mut own = own.ok_or_else(|| refused("no part for the selected label"))?;
        if others.values().any(|other| other.name != own.name) {
            return Err(refused("the parts of a choice need one name"));
        }
        own.arms = Some(Box::new(PartArms {
            choice: Reference::new(choice),
            selected: selected.into(),
            others,
        }));
        Ok(own)
    }

    /// The choice that switches the part, and its label of now
    pub fn chosen_by(&self) -> Option<(&Key, &str)> {
        let arms = self.arms.as_ref()?;
        Some((arms.choice.name(), &arms.selected))
    }

    /// The definitions for the other labels
    pub fn other_arms(&self) -> impl Iterator<Item = (&str, &Self)> {
        let all = self.arms.iter().flat_map(|own| &own.others);
        all.map(|(label, part)| (label.as_str(), part))
    }

    /// All parameters that the part needs for any selection
    pub fn all_parameters(&self) -> BTreeSet<Key> {
        let others = self.other_arms().flat_map(|(_, own)| own.parameters());
        self.parameters().into_iter().chain(others).collect()
    }

    pub(in crate::history::parametric) fn is_switched(&self, parameters: &BTreeSet<Key>) -> bool {
        self.chosen_by()
            .is_some_and(|(choice, _)| parameters.contains(choice))
    }

    /// Every step, for a part that another selection makes anew
    pub(in crate::history::parametric) fn all_steps(&self) -> Vec<(&Key, &Key)> {
        let recipes = self.recipes().map(|(name, body)| (name, &body.name));
        let classic = self.bodies().flat_map(|body| {
            let steps = body.then.iter().map(|own| &own.name);
            let steps = std::iter::once(&body.first.name).chain(steps);
            steps.map(|step| (&body.name, step))
        });
        recipes.chain(classic).collect()
    }

    /// The part for the selection of now
    pub(in crate::history::parametric) fn switched(
        mut self,
        parameters: &Parameters,
    ) -> Result<Self, ModelError> {
        let Some(mut arms) = self.arms.take() else {
            return Ok(self);
        };
        let choice = arms.choice.name().clone();
        let wanted = parameters.selected(&choice).unwrap_or_default();
        if wanted != arms.selected {
            let missing = || ModelError::Missing {
                by: self.name.to_string(),
                name: format!("definition for {choice} = {wanted}"),
            };
            let next = arms.others.remove(wanted).ok_or_else(missing)?;
            let label = std::mem::replace(&mut arms.selected, wanted.into());
            arms.others
                .insert(label, std::mem::replace(&mut self, next));
        }
        self.arms = Some(arms);
        Ok(self)
    }

    /// Whether each label has a definition, and each equation of the others its parameters
    pub(in crate::history::parametric) fn check_arms(
        &self,
        parameters: &Parameters,
    ) -> Result<(), ModelError> {
        let Some(arms) = &self.arms else {
            return Ok(());
        };
        let refused = |why| ModelError::Formula {
            of: self.name.to_string(),
            why,
        };
        let choice = arms.choice.name();
        let own = parameters.choices().find(|(name, ..)| *name == choice);
        let Some((_, labels, selected)) = own else {
            return Err(refused(FormulaError::Unknown {
                name: choice.clone(),
            }));
        };
        let has = |label: &String| *label == arms.selected || arms.others.contains_key(label);
        if selected != arms.selected
            || labels.len() != arms.others.len() + 1
            || !labels.iter().all(has)
        {
            let why = "expected one part per variant";
            return Err(refused(FormulaError::Choice(choice.clone(), why)));
        }
        for part in arms.others.values() {
            for formula in part.clone().formulas_mut() {
                let known = |name: &Key| Some(parameters.values.get(name)?.value.dimension);
                formula.dimension(&known).map_err(refused)?;
            }
        }
        Ok(())
    }
}

impl PartArms {
    pub(in crate::history::parametric) fn formulas_mut(
        &mut self,
    ) -> impl Iterator<Item = &mut Formula> {
        let others = self.others.values_mut();
        std::iter::once(&mut self.choice.0).chain(others.flat_map(PlannedPart::formulas_mut))
    }
}
