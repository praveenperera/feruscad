# Which functions stay away from the heap and the system

[Bloodlust](https://github.com/praveenperera/bloodlust) reads what the compiler makes of a function, follows every call in it, and tells whether the
function can ask for memory or use the clock, files, the network, standard streams, the environment or other processes. This package lets
it check five functions that ship.

It is optional. No crate of FerusCAD depends on Bloodlust, and no manifest, lock file, allocator or line of the product changes. The contracts are
only put into a temporary copy of the workspace.

## What is checked

| Function | Contract | What a pass says |
| --- | --- | --- |
| `scaled` in [`crates/units/src/unit.rs`](../../crates/units/src/unit.rs) | `effects(), no_alloc(static)` | Uses no service and never asks for memory |
| `scan_number` in [`crates/units/src/text.rs`](../../crates/units/src/text.rs) | `effects(), no_alloc(static)` | The same |
| `volume_near` in [`crates/kernel/src/exact.rs`](../../crates/kernel/src/exact.rs) | `effects(), no_alloc(static)` | The same |
| `projected` in [`crates/check/src/motion_certificate/exact.rs`](../../crates/check/src/motion_certificate/exact.rs) | `effects(), no_alloc(static)` | The same |
| `orientation` in the same file | `effects()` | Uses no service. **It can ask for memory**, as its whole numbers have as many digits as they need |

This is the code that ships and no model of it. It holds for all inputs, also on the paths of a panic, in the development build of Rust 1.101.0 for
64-bit Linux.

### Why `side_of_line` is not in the list

`side_of_line` in the kernel first takes the sign from floating-point numbers. When rounding could change that sign, it computes the sign again
without rounding, and those sums are lists of numbers on the heap. That is how it gets the right answer, so a contract without the heap would be
wrong. It stays as it is, and has no contract.

### What is not proven

- **Nothing about speed.** Nothing was measured
- **Nothing about results.** A function can keep its contract and compute the wrong number. The other suites are about that
- Nothing about `orientation` and the heap. The checker gives no upper limit for it
- Not that a function never panics, always ends, or gives the same result everywhere. What the machinery of a panic itself does is left out
- Nothing about another compiler, system or set of features, or about the optimized build
- Nothing about any other function, also not about the callers of these five

Bloodlust itself, its list of what the standard library does, and the promises that inline assembly makes to the compiler are taken for granted.

### Limits above zero need a run-time check

The checker alone decides `effects()` and `no_alloc(static)`, which means no request at all. A limit above zero, as in `budget(allocations = 4)`, is
different. The checker passes it even if the function can go over it, and only a guard at run time stops that. The guard needs an allocator that counts, in place of
the `MiMalloc` that FerusCAD uses, and a call on every thread. So there is no such limit here, neither on the functions nor among the controls.

## How to run it

You need Linux on x86-64 and Rust 1.101.0. From the root of the repository:

```sh
rustup toolchain install 1.101.0 --profile minimal --component rustc-dev,llvm-tools
RUSTC_BOOTSTRAP=bloodlust_driver cargo +1.101.0 install bloodlust-checker --version 0.3.1 --all-features --locked
cargo run --manifest-path proofs/bloodlust/Cargo.toml -- check
```

The second line installs the command `cargo-bloodlust`. The last one finds it on the `PATH`, and refuses any version but 0.3.1.

| Option | Use |
| --- | --- |
| `--checker <path>`, or `BLOODLUST_CHECKER` | A `cargo-bloodlust` in another place |
| `--bloodlust-repo <path>`, or `BLOODLUST_REPO` | Builds the checker from a clone. The release is taken from its history, so it does not matter what is checked out, and nothing in the clone changes |
| `--wrap <program>` | Hands every command of Cargo and the checker to this program, for example one that limits memory. Can be given several times, the outermost first |
| `--jobs <n>` | Most compilers at once, 2 by default |
| `--timeout <seconds>` | Limit for one run of the checker, 600 by default |
| `--out <folder>` | Keeps the files of the checker, which are thrown away otherwise |

If a program for `--wrap` lets only a few builds run at once, build this package first and then start the binary itself. Otherwise `cargo run` would hold a place that its
own commands wait for.

The tests need neither the checker nor a network once the dependencies are there:

```sh
cargo test --manifest-path proofs/bloodlust/Cargo.toml
```

## What a run does

1. It copies the working tree into a temporary folder, with changes that are not committed yet
2. It finds each function by its whole signature in the parsed source and puts the contract above it. If a function is gone, is there twice, has
   another signature or already has a contract, the run stops. Whoever changed the function then has to look at the contract
3. It adds the attribute, `bloodlust` 0.3.1 without its default features, to the three manifests of the copy. The versions of all packages that come
   with it are in [`pins.toml`](pins.toml). The run stops if any dependency of FerusCAD gets another version, checksum or feature
4. It lets the checker list the contracts, and compares the list with [`src/expected.rs`](src/expected.rs)
5. It lets the checker judge them, and reads its JSON file. A pass is not enough. The file also has to say that there is no service, nothing that could
   not be followed, and for the first four functions zero requests on every path. A field that this program does not know is an error
6. It does the same with the controls, and removes the folder. A run that is killed or interrupted cannot do that, and leaves `feruscad-bloodlust-*` in the temporary folder

It ends with an error if anything is not as expected.

### The controls

A checker that passes everything proves nothing. So each run also checks [17 small functions](controls/src/lib.rs) whose verdicts are known. In the copy they are a crate of
their own, so no crate that ships gets any of them.

| Control | Has to come out as |
| --- | --- |
| `clock`, `delayed`: read the clock, also in a helper behind a closure | `BL101` clock |
| `stdout`, `dropped`: print, also only when a value is dropped | `BL101` stdio |
| `boxed`, `grown`, `reserved`: `Box::new`, `Vec::push`, `Vec::with_capacity` | `BL102` |
| `copied_twice`: two copies where one is allowed | `BL104` |
| `unchecked_loop`: goes on when its budget of steps is empty | `BL105` |
| `pointer`, `dynamic`: call through a pointer or a trait object | `BL201`, not decided, which is no pass |
| `length`, `digits`: arithmetic, reading a text | Pass, zero requests |
| `identity<T>`, `Length::mm`: a generic function and a method, also without a copy | Pass, zero requests |
| `copied_once`, `checked_loop`: keep the limits that two of the faults break | Pass, zero requests |

A fault that passes, a fault that is found for another reason, and a clean control that fails all make the run fail. The checker writes `BL104` and `BL105`
into the field `bound_findings` and the others into `findings`. Both are read, and the `verdict` has to follow from them.

## Results

From 27 December 2026, with Bloodlust 0.3.1 (rules version 7) and Rust 1.101.0 on 64-bit Linux. All results were as expected, and the same with the
published checker as with one built from its repository. A run took four to five minutes.

| Function | Services | Heap requests | Verdict |
| --- | --- | --- | --- |
| `scaled` | None | 0 | Pass |
| `scan_number` | None | 0 | Pass |
| `volume_near` | None | 0 | Pass |
| `projected` | None | 0 | Pass |
| `orientation` | None | Can ask for memory, no upper limit | Pass, as its contract allows that |

Nothing in the five functions was left undecided about services. For `orientation` the checker cannot count the requests, because it does not look into the inline
assembly that `num-bigint` divides with.

All 11 planted faults failed with the expected code, and all 6 clean controls passed. The copy had the same versions and features of all
dependencies, and no temporary folder was left.
