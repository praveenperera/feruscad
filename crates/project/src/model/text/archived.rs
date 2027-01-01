//! One description for each type of the model, which both writes it to the archive and reads it

use std::marker::PhantomData;

use feruscad_files::parametric::surface_detail::HeightScale;
use feruscad_files::parametric::{Drive, FitClass, PlannedFilament, PlannedSupports};
use serde::de::DeserializeOwned;

use super::*;

pub(crate) type Written<T> = Result<T, NotPortable>;
pub(crate) type Read<T> = Result<T, ModelReadError>;

/// The form that a type of the model has in the archive
pub(crate) trait Text: Sized {
    /// The type of the model
    type Own;

    fn of(own: &Self::Own, room: Room) -> Written<Self>;
    fn own(self, room: Room) -> Read<Self::Own>;
}

/// How many more tools can stand inside of one another
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room(usize);

impl Room {
    pub(super) const ALL: Self = Self(MAX_TOOL_DEPTH);

    fn less(self) -> Option<Self> {
        self.0.checked_sub(1).map(Self)
    }
}

/// Describes forms by the types of the model that they stand for
///
/// Each case and each field has the name that it has in the model, and the form of its contents.
/// Only what differs is written out:
///
/// - `= (...)` is what a case or a form stands for, as the pattern that takes it apart and the
///   expression that makes it again
/// - `where own = (...)` takes apart what is in a box of that pattern
/// - `raising on by sketch` accepts an offset that an older file keeps with the sketch
/// - `refusing ... => "..."` names what has no form, and why
macro_rules! archived {
    () => {};
    (
        $(#[$meta:meta])*
        enum $Form:ident for $Own:ident $(refusing $refused:pat => $why:literal)? {
            $(
                $Case:ident
                $({ $($(#[$field_meta:meta])* $field:ident: $form:ty),+ $(,)? })?
                $(( $($slot:ident: $slot_form:ty),+ ))?
                $(= ($($own:tt)+))?
                $(where $boxed:ident = ($($contents:tt)+))?
                $(raising $on:ident by $sketch:ident)?
            ),+ $(,)?
        }
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(Debug, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case", deny_unknown_fields)]
        pub(super) enum $Form {
            $($Case $({ $($(#[$field_meta])* $field: $form),+ })? $(($($slot_form),+))?),+
        }

        impl Text for $Form {
            type Own = $Own;

            fn of(own: &$Own, room: Room) -> Written<Self> {
                Ok(match own {
                    $(own_side!([$Own::$Case $({ $($field),+ })? $(($($slot),+))?] $($($own)+)?) => {
                        $(let $($contents)+ = &**$boxed;)?
                        Self::$Case
                            $({ $($field: Text::of($field, room)?),+ })?
                            $(($(Text::of($slot, room)?),+))?
                    })+
                    $($refused => return Err(NotPortable::Text($why.into())),)?
                })
            }

            fn own(self, room: Room) -> Read<$Own> {
                Ok(match self {
                    $(Self::$Case $({ $($field),+ })? $(($($slot),+))? => {
                        $(let ($on, $sketch) = raised($on, $sketch)?;)?
                        $($(let $field = $field.own(room)?;)+)?
                        $($(let $slot = $slot.own(room)?;)+)?
                        $(let $boxed = Box::new($($contents)+);)?
                        own_side!([$Own::$Case $({ $($field),+ })? $(($($slot),+))?] $($($own)+)?)
                    })+
                })
            }
        }

        archived! { $($rest)* }
    };
    (
        $(#[$meta:meta])*
        struct $Form:ident for $Own:ident $(= ($($own:tt)+))? $(raising $on:ident by $sketch:ident)? {
            $($(#[$field_meta:meta])* $field:ident: $form:ty),+ $(,)?
        }
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(Debug, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub(super) struct $Form {
            $($(#[$field_meta])* $field: $form),+
        }

        impl Text for $Form {
            type Own = $Own;

            fn of(own: &$Own, room: Room) -> Written<Self> {
                let own_side!([$Own { $($field),+ }] $($($own)+)?) = own;
                Ok(Self { $($field: Text::of($field, room)?),+ })
            }

            fn own(self, room: Room) -> Read<$Own> {
                let Self { $($field),+ } = self;
                $(let ($on, $sketch) = raised($on, $sketch)?;)?
                $(let $field = $field.own(room)?;)+
                Ok(own_side!([$Own { $($field),+ }] $($($own)+)?))
            }
        }

        archived! { $($rest)* }
    };
}

/// What a form stands for: the same names in the model, unless something else is given
macro_rules! own_side {
    ([$($same:tt)+]) => { $($same)+ };
    ([$($same:tt)+] $($given:tt)+) => { $($given)+ };
}

macro_rules! same {
    ($($own:ty),+ $(,)?) => {$(
        impl Text for $own {
            type Own = Self;

            fn of(own: &Self, _: Room) -> Written<Self> {
                Ok(own.clone())
            }
            fn own(self, _: Room) -> Read<Self> {
                Ok(self)
            }
        }
    )+};
}

same! { bool, u32, usize, String, Drive, FitClass, HeightScale, PlannedFilament, PlannedSupports }

pub(super) fn each<T: Text>(all: &[T::Own], room: Room) -> Written<Vec<T>> {
    all.iter().map(|own| T::of(own, room)).collect()
}

impl<T: Text> Text for Vec<T> {
    type Own = Vec<T::Own>;

    fn of(own: &Self::Own, room: Room) -> Written<Self> {
        each(own, room)
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        self.into_iter().map(|form| form.own(room)).collect()
    }
}

impl<T: Text> Text for Option<T> {
    type Own = Option<T::Own>;

    fn of(own: &Self::Own, room: Room) -> Written<Self> {
        own.as_ref().map(|own| T::of(own, room)).transpose()
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        self.map(|form| form.own(room)).transpose()
    }
}

impl<T: Text> Text for Box<T> {
    type Own = Box<T::Own>;

    fn of(own: &Self::Own, room: Room) -> Written<Self> {
        T::of(own, room).map(Self::new)
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        (*self).own(room).map(Box::new)
    }
}

impl<T: Text> Text for [T; 2] {
    type Own = [T::Own; 2];

    fn of([a, b]: &Self::Own, room: Room) -> Written<Self> {
        Ok([T::of(a, room)?, T::of(b, room)?])
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        let [a, b] = self;
        Ok([a.own(room)?, b.own(room)?])
    }
}

impl<T: Text> Text for [T; 3] {
    type Own = [T::Own; 3];

    fn of([a, b, c]: &Self::Own, room: Room) -> Written<Self> {
        Ok([T::of(a, room)?, T::of(b, room)?, T::of(c, room)?])
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        let [a, b, c] = self;
        Ok([a.own(room)?, b.own(room)?, c.own(room)?])
    }
}

impl<A: Text, B: Text> Text for (A, B) {
    type Own = (A::Own, B::Own);

    fn of((a, b): &Self::Own, room: Room) -> Written<Self> {
        Ok((A::of(a, room)?, B::of(b, room)?))
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        Ok((self.0.own(room)?, self.1.own(room)?))
    }
}

impl<A: Text, B: Text, C: Text> Text for (A, B, C) {
    type Own = (A::Own, B::Own, C::Own);

    fn of((a, b, c): &Self::Own, room: Room) -> Written<Self> {
        Ok((A::of(a, room)?, B::of(b, room)?, C::of(c, room)?))
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        Ok((self.0.own(room)?, self.1.own(room)?, self.2.own(room)?))
    }
}

impl<T: Text> Text for BTreeMap<Name, T> {
    type Own = BTreeMap<Key, T::Own>;

    fn of(own: &Self::Own, room: Room) -> Written<Self> {
        let all = own.iter();
        all.map(|(name, own)| Ok((name.into(), T::of(own, room)?)))
            .collect()
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        let all = self.into_iter();
        all.map(|(name, form)| Ok((name.0, form.own(room)?)))
            .collect()
    }
}

impl Text for Name {
    type Own = Key;

    fn of(own: &Key, _: Room) -> Written<Self> {
        Ok(own.into())
    }
    fn own(self, _: Room) -> Read<Key> {
        Ok(self.0)
    }
}

impl Text for FormulaText {
    type Own = Formula;

    fn of(own: &Formula, _: Room) -> Written<Self> {
        Ok(Self::of(own)?)
    }
    fn own(self, _: Room) -> Read<Formula> {
        Ok(self.formula()?)
    }
}

/// Something that is left out when it has its usual value
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Usual<T>(Option<T>);

impl<T> Usual<T> {
    pub(super) fn is_usual(&self) -> bool {
        self.0.is_none()
    }
}

impl<T> Default for Usual<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Text<Own: Default + PartialEq>> Text for Usual<T> {
    type Own = T::Own;

    fn of(own: &T::Own, room: Room) -> Written<Self> {
        let special = (*own != T::Own::default()).then_some(own);
        Ok(Self(special.map(|own| T::of(own, room)).transpose()?))
    }
    fn own(self, room: Room) -> Read<T::Own> {
        self.0
            .map_or_else(|| Ok(T::Own::default()), |form| form.own(room))
    }
}

/// Tools inside of another one
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Deeper<T>(T);

impl<T: Text> Text for Deeper<T> {
    type Own = T::Own;

    fn of(own: &T::Own, room: Room) -> Written<Self> {
        let room = room.less().ok_or(NotPortable::ToolNesting)?;
        T::of(own, room).map(Self)
    }
    fn own(self, room: Room) -> Read<T::Own> {
        self.0.own(room.less().ok_or(ModelReadError::ToolNesting)?)
    }
}

/// JSON on a single line, which is parsed later
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Unread(Box<RawValue>);

impl PartialEq for Unread {
    fn eq(&self, other: &Self) -> bool {
        self.0.get() == other.0.get()
    }
}

impl Unread {
    pub(super) fn of(value: &impl Serialize) -> Written<Self> {
        let text = to_raw_value(value).map_err(|e| NotPortable::Text(e.to_string()))?;
        Ok(Self(text))
    }
    pub(super) fn read<T: DeserializeOwned>(self) -> Read<T> {
        let text = serde_json::from_str(self.0.get());
        text.map_err(|e| ModelReadError::Text(e.to_string()))
    }
}

/// Contents that are parsed only once there is room for them, so that no nest is too deep for serde
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Later<T>(Unread, PhantomData<T>);

impl<T: Text + Serialize + DeserializeOwned> Text for Later<T> {
    type Own = T::Own;

    fn of(own: &T::Own, room: Room) -> Written<Self> {
        Ok(Self(Unread::of(&T::of(own, room)?)?, PhantomData))
    }
    fn own(self, room: Room) -> Read<T::Own> {
        self.0.read::<T>()?.own(room)
    }
}
