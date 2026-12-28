//! Puts a contract on a function that is found by its signature
//!
//! The source is parsed, so a comment, a string or a function of the same name elsewhere is never mistaken for it. What was not found
//! exactly once is an error, and nothing is guessed

use std::ops::Range;

use syn::spanned::Spanned;
use syn::{File, Item, ItemFn, Signature, Visibility};
use thiserror::Error;
use toml_edit::{Array, DocumentMut, InlineTable, Item as Entry, Value};

use crate::VERSION;

/// The library with the attribute
pub const LIBRARY: &str = "bloodlust";

/// A function at the top of a file, and the attribute that it gets
#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    /// The signature as in the source, without `pub` and the body
    pub signature: &'static str,
    /// The whole attribute
    pub attribute: &'static str,
}

/// Why a source or a manifest was left as it is
#[derive(Debug, Error)]
pub enum AnnotateError {
    /// The source or the signature is no Rust
    #[error("cannot be parsed as Rust: {0}")]
    Rust(#[from] syn::Error),
    /// The manifest is no TOML
    #[error("cannot be parsed as TOML: {0}")]
    Toml(#[from] toml_edit::TomlError),
    /// No function has the name
    #[error("no function `{0}` at the top of the file")]
    Missing(String),
    /// Several functions have the name, for example behind a `cfg`
    #[error("{count} functions `{name}` at the top of the file")]
    Repeated {
        /// Name of the function
        name: String,
        /// How many there are
        count: usize,
    },
    /// The function takes or returns something else than when the contract was written
    #[error("the signature is `{found}`, but the contract was written for `{expected}`")]
    Changed {
        /// The signature that was reviewed
        expected: &'static str,
        /// The signature in the source
        found: String,
    },
    /// The function already has a contract
    #[error("`{0}` already has a contract")]
    Annotated(String),
    /// The package already depends on the library
    #[error("the manifest already names `{LIBRARY}`")]
    AlreadyDepends,
    /// The package has no table of dependencies
    #[error("the manifest has no `[dependencies]`")]
    NoDependencies,
}

fn is_contract(attribute: &syn::Attribute) -> bool {
    let path = attribute.path();
    path.segments
        .last()
        .is_some_and(|last| last.ident == "contract")
}

fn function<'a>(file: &'a File, name: &str) -> Result<&'a ItemFn, AnnotateError> {
    let found: Vec<&ItemFn> = file
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Fn(f) if f.sig.ident == name => Some(f),
            _ => None,
        })
        .collect();
    match found[..] {
        [] => Err(AnnotateError::Missing(name.into())),
        [one] => Ok(one),
        _ => Err(AnnotateError::Repeated {
            name: name.into(),
            count: found.len(),
        }),
    }
}

/// The signature without the comma that rustfmt puts behind the last parameter when each has a line of its own
fn unwrapped(signature: &Signature) -> Signature {
    let mut signature = signature.clone();
    signature.inputs.pop_punct();
    signature
}

fn place(source: &str, file: &File, anchor: &Anchor) -> Result<usize, AnnotateError> {
    let expected: Signature = syn::parse_str(anchor.signature)?;
    let name = expected.ident.to_string();
    let f = function(file, &name)?;
    if unwrapped(&f.sig) != unwrapped(&expected) {
        let Range { start, end } = f.sig.span().byte_range();
        return Err(AnnotateError::Changed {
            expected: anchor.signature,
            found: source[start..end].into(),
        });
    }
    if f.attrs.iter().any(is_contract) {
        return Err(AnnotateError::Annotated(name));
    }
    let first = match &f.vis {
        Visibility::Inherited => f.sig.span(),
        vis => vis.span(),
    };
    Ok(first.byte_range().start)
}

/// Puts each attribute on a line of its own above its function, and changes nothing else
pub fn source(source: &str, anchors: &[Anchor]) -> Result<String, AnnotateError> {
    let file = syn::parse_file(source)?;
    let mut places = anchors
        .iter()
        .map(|a| Ok((place(source, &file, a)?, a.attribute)))
        .collect::<Result<Vec<_>, AnnotateError>>()?;
    // from the end, so that the places before stay right
    places.sort_unstable_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut out = source.to_owned();
    for (at, attribute) in places {
        out.insert_str(at, &format!("{attribute}\n"));
    }
    Ok(out)
}

/// Adds the pinned library to the dependencies of a manifest, and changes nothing else
pub fn manifest(manifest: &str, features: &[&str]) -> Result<String, AnnotateError> {
    let mut document: DocumentMut = manifest.parse()?;
    let dependencies = document
        .get_mut("dependencies")
        .and_then(Entry::as_table_mut)
        .ok_or(AnnotateError::NoDependencies)?;
    if dependencies.contains_key(LIBRARY) {
        return Err(AnnotateError::AlreadyDepends);
    }
    let mut library = InlineTable::new();
    library.insert("version", format!("={VERSION}").into());
    library.insert("default-features", false.into());
    library.insert(
        "features",
        Value::Array(features.iter().copied().collect::<Array>()),
    );
    dependencies.insert(LIBRARY, Entry::Value(library.into()));
    Ok(document.to_string())
}
