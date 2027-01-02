//! What the model files say beside the shapes

use std::collections::HashMap;
use std::num::NonZeroU8;
use std::sync::Arc;

use quick_xml::escape::unescape;

use crate::error::ImportError;
use crate::xml::{Element, Walk};

use super::super::fate::{At, Fate, brush, fate};
use super::super::model::Witness;
use super::{Losses, judge, quoted};

/// The filament that somebody painted a whole triangle with
#[derive(Clone, Copy)]
pub(super) struct Brush {
    pub(super) slot: NonZeroU8,
    /// The triangle names a color of its own beside it
    pub(super) has_color: bool,
}

/// What there is about an object beside its shape
#[derive(Default)]
pub(super) struct Found {
    pub(super) losses: Losses,
    /// By the number of the triangle. The last ones may be missing
    pub(super) brushes: Vec<Option<Brush>>,
}

/// An element that is still open, by how many are open around it and itself
struct Open<T> {
    depth: usize,
    of: T,
}

impl<T> Open<T> {
    /// Takes it out once the walk has left it
    fn left(own: &mut Option<Self>, walk: &Walk<'_>) -> Option<T> {
        own.take_if(|o| o.depth > walk.depth()).map(|o| o.of)
    }
}

/// An entry whose text counts
struct Said {
    name: String,
    from: usize,
    is_fine: fn(&str) -> bool,
}

struct OpenObject {
    file: Arc<str>,
    number: usize,
    triangles: usize,
    has_color: bool,
    found: Found,
}

/// Collects what the model files say about everything
pub(super) struct Audit {
    /// The file whose build counts
    start: Arc<str>,
    pub(super) file: Losses,
    /// By file and number. Objects about which there is nothing are missing
    pub(super) objects: HashMap<(Arc<str>, usize), Found>,
    /// One for each item of the build
    pub(super) items: Vec<Losses>,
    object: Option<Open<OpenObject>>,
    item: Option<Open<()>>,
    /// Nothing in it counts
    hidden: Option<Open<()>>,
    said: Option<Open<Said>>,
}

impl Audit {
    pub(super) fn new(start: Arc<str>) -> Self {
        Self {
            start,
            file: Losses::default(),
            objects: HashMap::new(),
            items: Vec::new(),
            object: None,
            item: None,
            hidden: None,
            said: None,
        }
    }

    /// Notes a loss for what is open now
    fn lose(&mut self, text: String) {
        let losses = match (&self.item, &mut self.object) {
            (Some(_), _) => self.items.last_mut(),
            (None, Some(object)) => Some(&mut object.of.found.losses),
            (None, None) => None,
        };
        losses.unwrap_or(&mut self.file).add(text);
    }
}

impl Witness for Audit {
    fn open(
        &mut self,
        file: &Arc<str>,
        walk: &Walk<'_>,
        e: &Element<'_>,
    ) -> Result<(), ImportError> {
        if self.hidden.is_some() {
            return Ok(());
        }
        let depth = walk.depth();
        let [around, name] = walk.innermost();
        match (around, name) {
            ("resources", "object") => {
                let of = OpenObject {
                    file: file.clone(),
                    number: e.index("id")?,
                    triangles: 0,
                    has_color: e.has_any(&["pid"]),
                    found: Found::default(),
                };
                self.object = Some(Open { depth, of });
            }
            ("build", "item") if *file == self.start => {
                self.items.push(Losses::default());
                self.item = Some(Open { depth, of: () });
            }
            ("object", "components") if self.object.as_ref().is_some_and(|o| o.of.has_color) => {
                self.lose("the color of an object made of components, for which OrcaSlicer picks a filament slot itself".into());
            }
            // nobody places what another file builds
            ("model", "build") if *file != self.start => {
                self.hidden = Some(Open { depth, of: () });
                return Ok(());
            }
            _ => {}
        }
        let counts = judge(e, At::Model(around), At::ModelKey(name), |t| self.lose(t))?;
        if !counts {
            self.hidden = Some(Open { depth, of: () });
        } else if name == "metadata" {
            let key = e.text("name")?.unwrap_or_default();
            let key = key.trim();
            match fate(At::Metadata, key) {
                Some(Fate::Checked(is_fine)) => {
                    let of = Said {
                        name: key.to_owned(),
                        from: walk.place(),
                        is_fine,
                    };
                    self.said = Some(Open { depth, of });
                }
                Some(_) => self.hidden = Some(Open { depth, of: () }),
                None => {
                    self.lose(format!("the metadata {}", quoted(key)));
                    self.hidden = Some(Open { depth, of: () });
                }
            }
        } else if name == "triangle"
            && let Some(Open { of: object, .. }) = &mut self.object
        {
            let number = object.triangles;
            object.triangles += 1;
            if let Some(slot) = e.text("paint_color")?.and_then(|text| brush(&text)?) {
                let has_color = e.has_any(&["p1"]);
                let brushes = &mut object.found.brushes;
                brushes.resize(number, None);
                brushes.push(Some(Brush { slot, has_color }));
            }
        }
        Ok(())
    }

    fn close(&mut self, walk: &Walk<'_>) {
        Open::left(&mut self.hidden, walk);
        if let Some(Said {
            name,
            from,
            is_fine,
        }) = Open::left(&mut self.said, walk)
        {
            let text = walk.text_since(from);
            if text.contains('<') || !unescape(text).is_ok_and(|text| is_fine(&text)) {
                self.lose(format!(
                    "the metadata {}: {}",
                    quoted(&name),
                    quoted(text.trim())
                ));
            }
        }
        Open::left(&mut self.item, walk);
        if let Some(object) = Open::left(&mut self.object, walk) {
            let OpenObject {
                file,
                number,
                found,
                ..
            } = object;
            if !found.losses.is_empty() || !found.brushes.is_empty() {
                self.objects.insert((file, number), found);
            }
        }
    }
}
