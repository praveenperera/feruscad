# Install FerusCAD

FerusCAD installs self-contained binaries with their licenses into one folder and runs offline with no runtime dependencies.

| System | Architecture |
| --- | --- |
| Linux (any distro, glibc or musl) | `x86_64`, `arm64` |
| macOS 11 or newer | Apple Silicon (`arm64`), Intel (`x86_64`) |
| Windows 10 or newer | `x86_64` |

Choose any install method below. All of them provide the `feruscad` command:

| Method | Command | Requires |
| --- | --- | --- |
| Installer script | `curl ... \| bash` or `irm ... \| iex` | Nothing else |
| [Cargo](#with-cargo) | `cargo binstall feruscad-cli` or `cargo install --locked feruscad-cli` | Rust |
| [npm](#with-npm) | `npm i -g feruscad` or `npx feruscad` | Node 18 or newer |
| [Build from source](#build-from-source) | `cargo install --locked --git ...` | Rust and Git |

Prebuilt installers, Cargo, and npm install the latest published release on [GitHub Releases](https://github.com/praveenperera/feruscad/releases), crates.io, and npm. To run unreleased features from `master` (such as CAD conversion and editable commercial CAD export before the next release) or build for another target, [build from source](#build-from-source).

If you only need to convert an existing CAD file without installing anything, open [feruscad.com/convert](https://feruscad.com/convert/). Conversion runs locally in your browser with zero uploads ([convert.md](convert.md)).

## Linux and macOS

```sh
curl -fsSL https://github.com/praveenperera/feruscad/releases/latest/download/install.sh | bash
```

This installs the latest published release into `~/.feruscad`. You can read the [install script](../release/install.sh) before running it. It detects your system, downloads the archive, verifies its SHA-256 checksum, and runs `feruscad --version` before replacing any files. If any step fails, it exits without touching an existing install. It does not require root and refuses to run under `sudo`.

At the end, the script prints the `export PATH=...` line to add to your shell startup file (`~/.profile`, `~/.zshrc`, or `~/.bashrc`).

Pass `--version` or `--to` to pin a published release or pick another directory:

```sh
curl -fsSL https://github.com/praveenperera/feruscad/releases/latest/download/install.sh | bash -s -- --version 0.2.0 --to ~/tools/cad
```

The target folder must be new, empty, or contain an earlier FerusCAD install.

## Windows

Run this in PowerShell:

```powershell
irm https://github.com/praveenperera/feruscad/releases/latest/download/install.ps1 | iex
```

The [PowerShell script](../release/install.ps1) installs into `%USERPROFILE%\.feruscad` with the same checksum and smoke-test checks, then prints the command to add that folder to your user `Path`. Pass `-Version` or `-To` to pin a release or choose another directory:

```powershell
& ([scriptblock]::Create((irm https://github.com/praveenperera/feruscad/releases/latest/download/install.ps1))) -Version 0.2.0 -To C:\tools\cad
```

## With Cargo

```sh
cargo binstall feruscad-cli          # downloads the prebuilt release binary
cargo install --locked feruscad-cli  # compiles from crates.io source
```

`cargo binstall` uses [cargo-binstall](https://github.com/cargo-bins/cargo-binstall) to fetch the prebuilt release archive without compiling on Linux (`x86_64`, `arm64`), macOS (`arm64`, `x86_64`), and Windows (`x86_64`). `cargo install` compiles from source on any platform Rust supports. Building `feruscad-lang` can use up to 6 GB of RAM; pass `-j 2` on memory-constrained machines. The separate crates `feruscad-check` and `feruscad-view` install the standalone checker and viewer binaries.

## With npm

```sh
npm i -g feruscad
npx feruscad --version  # or run without a global install
```

npm installs the platform binary through an optional dependency (such as `@feruscad/linux-x64`), so do not pass `--omit=optional`. No postinstall scripts run, so `--ignore-scripts`, `pnpm`, and `bun` work as well.

## Build from source

To build unreleased changes from `master` (or compile for an unsupported target), install stable Rust via [rustup](https://rustup.rs):

```sh
cargo install --locked --git https://github.com/praveenperera/feruscad feruscad-cli
```

Or build from a local checkout as described in [README.md](../README.md#build). Pass `-j 2` if RAM is tight.

Two builds from source can have the same version number, so `feruscad --version` adds the first 12 letters of the commit that was checked out, as in
`feruscad 0.4.0 (95b64c57f67a)`. It does not say whether the checkout had uncommitted changes. Published releases, and builds from source without Git,
print the version number alone.

## Try it

Run the built-in demo to build a parametric tube clamp, verify it, export 3MF/STL/STEP files, and open the offline 3D viewer:

```sh
feruscad demo --to demo
```

Or initialize a folder for your printer and export the starter box:

```sh
feruscad init --printer bambu-p1s
feruscad check starter.fcad width=80mm
feruscad export starter.fcad width=80mm --out box
```

Inspect `box/pictures/overview.png`, open `box/viewer.html` in a browser, and open `box/starter.3mf` in OrcaSlicer. Continue with [start.md](start.md) or [quick.md](quick.md).

## Manual download

Each [GitHub release](https://github.com/praveenperera/feruscad/releases) includes one archive per platform plus `SHA256SUMS`. Put both in one folder, verify the checksum, and extract the archive:

- Linux: `sha256sum --check --ignore-missing SHA256SUMS`
- macOS: `shasum -a 256 --check --ignore-missing SHA256SUMS`

Release archives bundle four binaries: `feruscad`, `feruscad-check`, `feruscad-compare`, and `feruscad-view`. The installer scripts install all four; Cargo (`feruscad-cli`) and npm install `feruscad`.

The binaries are unsigned. Browser downloads add a quarantine mark on macOS and Windows. After verifying the checksum, remove it with `xattr -dr com.apple.quarantine FOLDER` on macOS, or run `Unblock-File` on the `.zip` archive on Windows before extracting. The installer scripts, Cargo, and npm do not add quarantine marks.

Note that `SHA256SUMS` is hosted beside the archive, so it checks download integrity rather than publisher identity.

## Update and remove

Re-run the installer script to update to the latest release; any files you placed in the folder yourself stay untouched. To uninstall, delete the install folder and remove it from your shell `PATH` (or Windows user `Path`).

With Cargo, re-run `cargo binstall feruscad-cli` or `cargo install --locked feruscad-cli` to update, and `cargo uninstall feruscad-cli` to remove. With npm, run `npm i -g feruscad@latest` to update and `npm rm -g feruscad` to remove.

On Windows, an export may leave an empty `feruscad-*.lock` file in the temp directory. You can delete it when no export is running.
