//! Functions whose verdicts are known in advance
//!
//! The first half breaks a contract on purpose, and the second half keeps the same kinds of contract. No contract here sets a positive heap
//! limit, as only a run-time guard enforces one

use bloodlust::{Steps, StepsExhausted, contract};
use std::time::Instant;

/// Reads the clock
#[contract(effects())]
pub fn clock() -> Instant {
    Instant::now()
}

fn sample(offset: u64) -> (u64, Instant) {
    (offset, Instant::now())
}

/// Reads the clock in a helper that a closure calls
#[contract(effects())]
pub fn delayed(active: bool, offset: u64) -> Option<(u64, Instant)> {
    active.then(|| sample(offset))
}

/// Writes to standard output
#[contract(effects())]
pub fn stdout() {
    println!("sample");
}

struct Trace;

impl Drop for Trace {
    fn drop(&mut self) {
        eprintln!("end");
    }
}

/// Writes to standard error, but only when the guard drops
#[contract(effects())]
pub fn dropped() {
    let _guard = Trace;
}

/// Allocates a box
#[contract(effects(), no_alloc(static))]
pub fn boxed(x: u64) -> Box<u64> {
    Box::new(x)
}

fn append<T>(out: &mut Vec<T>, item: T) {
    out.push(item);
}

/// Can grow the vector of its caller
#[contract(effects(), no_alloc(static))]
pub fn grown(out: &mut Vec<u64>, value: u64) {
    append(out, value);
}

fn reserve<T>(n: usize) -> Vec<T> {
    Vec::with_capacity(n)
}

/// Reserves a vector
#[contract(effects(), no_alloc(static))]
pub fn reserved() -> Vec<u64> {
    reserve(2)
}

/// Copies twice where one copy is allowed
#[contract(effects(), budget(copies = 1))]
pub fn copied_twice(input: &[u8], first: &mut [u8], second: &mut [u8]) {
    first.copy_from_slice(input);
    second.copy_from_slice(input);
}

/// Goes on when the budget of steps is empty
#[contract(effects(), steps)]
pub fn unchecked_loop(input: &mut &[u8], steps: &mut Steps<'_>) {
    while input.first() == Some(&b' ') {
        let _ = steps.tick();
        *input = &input[1..];
    }
}

/// Calls code that nobody can name
#[contract(effects(), no_alloc(static))]
pub fn pointer(f: fn() -> u64) -> u64 {
    f()
}

/// Calls code through a table of methods
#[contract(effects(), no_alloc(static))]
pub fn dynamic(f: &dyn Fn() -> u64) -> u64 {
    f()
}

/// The length of a vector in a plane
#[contract(effects(), no_alloc(static))]
pub fn length(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

/// The digits at the start of a text
#[contract(effects(), no_alloc(static))]
pub fn digits(text: &str) -> &str {
    let end = text
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(text.len());
    &text[..end]
}

/// Hands any value back
#[contract(effects(), no_alloc(static), no_copy)]
pub fn identity<T>(value: T) -> T {
    value
}

/// A length in mm
pub struct Length(pub f64);

impl Length {
    /// Reads the length
    #[contract(effects(), no_alloc(static), no_copy)]
    pub fn mm(&self) -> f64 {
        self.0
    }
}

/// Copies once where one copy is allowed
#[contract(effects(), no_alloc(static), budget(copies = 1))]
pub fn copied_once(input: &[u8], out: &mut [u8]) {
    out.copy_from_slice(input);
}

/// Pays one step for each space
#[contract(effects(), no_alloc(static), steps)]
pub fn checked_loop(input: &mut &[u8], steps: &mut Steps<'_>) -> Result<(), StepsExhausted> {
    while input.first() == Some(&b' ') {
        steps.tick()?;
        *input = &input[1..];
    }
    Ok(())
}
