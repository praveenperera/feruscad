# FerusCAD performance checks

Compare two Linux release binaries from the same machine. Use a fresh directory for each run.
The suite needs Bash 5, GNU time, GNU coreutils, cmp (diffutils), awk, sed, jq, taskset and lscpu.
Profiling also needs GNU gprofng. The scripts do not fetch fixtures or run a slicer.

## Run

Build the two binaries with identical settings. Keep separate copies before rebuilding.
For the first study the release build used these settings to limit compiler memory.
Set `CARGO_CAP` to the host Cargo wrapper. Use a separate wrapper for measurements.

```sh
"$CARGO_CAP" env CUDA_VISIBLE_DEVICES="" RUST_TEST_THREADS=2 CARGO_BUILD_JOBS=2 \
  CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo build --locked --release --offline -p feruscad-cli \
  --config 'profile.release.package.cadmpeg-codec-f3d.codegen-units=64' \
  --config 'profile.release.package.cadmpeg-codec-f3d.debug=false'
```

Run at the repository root. Set `A` and `B` to the saved binaries, `CORPUS` to the
local cadmpeg corpus directory and `MEM_CAP` to a command that runs its arguments
in a 6 GiB cgroup with swap disabled. Choose two available physical cores.
For a noise check use the same binary twice.

```sh
mkdir -p _scratch/p3-perf
out=_scratch/p3-perf/comparison
"$MEM_CAP" taskset -c 6,7 tools/perf/run.sh "$A" "$B" "$out" "$CORPUS" 10
"$MEM_CAP" taskset -c 6,7 tools/perf/profile.sh "$A" "$B" "$out"
```

The suite checks the hashes of four local files in [fixtures.sh](fixtures.sh).
The cadmpeg corpus at revision `2b8884d9cf373f605963547cbb2cd374ba763e42` contains
the NIST CTC01 Inventor and FTC08 SOLIDWORKS reference files, the CC0 SOLIDWORKS
bracket by Timothy Zalusky and the CC0 Fusion torus. Keep all samples and generated
files local. A missing or different fixture stops the comparison.

## What the suite measures

- Each model runs with default values and one changed input. The CLI rebuilds the design
  in a fresh process. The plate has one part. The other models include the cost of
  rebuilding and checking all parts after the edit. The CLI reports build and verification
  times separately. This does not measure a persistent editor session.
- For the plate with a separate reference part, a comment must preserve the design digest.
  A taller reference part must change the digest and leave the plate unchanged.
  A new corner radius must change the plate. A radius of 4 mm must fail with
  `corner clearance` and no verified report. Each command evaluates the checks again.
- Both wheel test cases run in declaration order. Independent checks inside each case
  use one or two Rayon workers. The pool order reverses between sides. The complete
  test reports must match across worker counts. Outside Forge, set `PERF_MAX_WORKERS=4`
  only on a host with room for four workers and allow four cores in the affinity mask.
- The reference creates a 160,000-triangle STL and 3MF from 40,000 closed tetrahedra,
  plus a STEP file from the NIST IPT. Timed conversions include loading, writing and
  readback. A separate SOLIDWORKS case must refuse the unsupported partition schema.

## Read the results

Each case starts with a checked warmup for each binary. The final argument is the
number of measured pairs. The housing edit uses three times that count, with an
additional reference/reference control after every third pair. Order alternates
AB and BA. Each process gets the same relative paths. Storage can be warm.
The wall clock spans the foreground command, including GNU time and CLI startup.
Bash supplies wall time in microseconds. GNU time reports user and system CPU to
10 ms and peak RSS in KiB. A zero CPU reading can reflect that resolution.

The runner checks status, report contents, byte counts, readback and file SHA-256.
Only the three timing fields in check JSON are set to zero before byte comparison.
A mismatch stops the suite. Inspect the case and the last reply in A or B.
Keep the incomplete directory as evidence and repeat with a fresh directory.

- `inputs.sha256`, `binaries.sha256` and `host.txt` identify the workload and machine.
- `runs.jsonl` includes both warmups (pair zero) and timed runs, in execution order.
- `summary.json` includes medians, ranges, nearest-rank p95, maximum RSS and
  individual paired time ratios. A ratio above one favors B. Compare the median
  paired ratio with the control and inspect both run orders before claiming a gain.
- `profiles/` holds separate timer samples and mimalloc statistics. The housing
  profile runs the short-stroke test with the same 7 mm input on the evaluator thread.
  Check sample counts before interpreting a short command. Inclusive times overlap.
  Allocator page statistics do not count individual allocation requests.
