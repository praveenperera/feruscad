# Validate the editable plate

Use an extracted native test pack, a new output directory and a current FerusCAD CLI with
`inspect`, `convert`, `measure --features` and `check`. Keep the source folder with the pack.
Run the commands here from `tools/native-validation`. Go 1.22 or later builds the runner
with no extra modules. On Windows, use `go build -o native-validation.exe .`.

```sh
go build -o native-validation .
```

Use `-cli /path/to/feruscad` if the correct CLI is outside PATH. Only the CAD host needs
the installed CAD app. You can verify a returned folder on a separate host.

## Fusion

1. Start Fusion and sign in. In Scripts and Add-Ins, add the local **PlateValidation**
   add-in folder, including the manifest and `plan.json`. Run the add-in and leave Fusion idle.
2. In a terminal under the same user account, run the command below. Use the path to the
   existing `fusion-mac` pack. Keep the output directory separate from the pack.

```sh
./native-validation -mode fusion -pack /path/to/fusion-mac -dir fusion-run > fusion-check.json
```

The runner copies `plate.f3d` to the new directory. The add-in takes the request from
`~/.feruscad-plate-request` on a Fusion custom event. It imports the archive into a new
document, checks the timeline, parameters and solid, runs Compute All and checks feature health.
It exports each local F3D archive, closes the document, imports the saved archive, recomputes
and exports STEP. The next edit uses that reopened design. No cloud save is required.

The CLI waits up to ten minutes for `native.json`, then checks the files. Use `-timeout 20m`
for a slower host. A timeout ends the wait. If Fusion already took the request, let it finish
and use the returned-folder command below. Stop the add-in after the run.

Only one CLI request can hold the lock. A busy request leaves the new output path free.
Ctrl+C and SIGTERM remove the pending request and lock. After a hard kill (SIGKILL),
stop the add-in and confirm that no runner is active. Remove any remaining
`~/.feruscad-plate-request` and `~/.feruscad-plate-request.lock/request` files,
then remove the empty `~/.feruscad-plate-request.lock` directory. Restart the add-in
and use a fresh output path.

## Inventor and SOLIDWORKS

Use Windows PowerShell 5.1 with the installed desktop app, its license and STEP translator.
Close other part documents before the run. Use a new directory for each command.
The script reads `plate.ipt` or `plate.SLDPRT` from `thavish-inventor-solidworks`.
Keep the script and the adjacent `PlateValidation` folder together.

```powershell
.\Validate-Plate.ps1 -App inventor -Pack C:\packs\thavish-inventor-solidworks -OutputDirectory C:\runs\inventor
.\Validate-Plate.ps1 -App solidworks -Pack C:\packs\thavish-inventor-solidworks -OutputDirectory C:\runs\solidworks
```

Each command starts a PowerShell process for COM, edits a copy, rebuilds, saves a new part,
closes it and reopens it before the next rebuild and STEP export. Use the pack's millimetre
units. Missing variables, incorrect values, rebuild failures or empty exports stop the run.

* Inventor runs with SilentOperation enabled. After Rebuild2 and Update2 every feature
  must report kUpToDateHealth. The STEP translator exports the reopened part.
* SOLIDWORKS uses the Default configuration and turns off UserControl and feature error
  dialogs during automation. EvaluateAll returns −1 for both success and failure. The
  script checks this return value, individual equation status and values, ForceRebuild3
  and the What's Wrong count. Feature names and codes are recorded when available.
  Use a version with IModelDocExtension.SaveAs3. It saves a silent copy of the active
  part. Both optional objects are null because part and STEP copies need neither PDF
  export data nor advanced reference options. Open and save warnings fail the test.

On normal completion or a caught error, the script closes the test document and restores
the prior app settings. It does not quit the CAD app. A session started by COM may close
when PowerShell exits. The default time limit for the COM process is 600 seconds.
Use `-TimeoutSeconds 1200` for a slower host. A timeout stops only the PowerShell worker
and fails the run. During the run, `progress.json` records the last persisted stage, whether
the app started and its version when available. Progress updates and cleanup
are best-effort under transient file locks, with brief retries and a
`progress_writes_skipped` count in `native.json` if any updates are skipped.
If the worker stops before it publishes `native.json`, the wrapper uses the
last complete progress record (falling back to `progress.json.tmp` if needed)
for the failure report and removes the progress files after reporting. A
blocked CAD dialog can prevent cleanup. Check the app for open
test documents and restore settings or restart the app before retrying.

The script writes `native.json` and prints the app result. If the worker publishes a report
but its process exit code is missing or nonzero, the command fails and prints a wrapper
error with the recorded states and hashes. The original `native.json` stays intact.
Return the whole output directory.
For a local geometry check in the same command, append
`-Verifier .\native-validation.exe -FerusCAD C:\bin\feruscad.exe`. The script then saves
`verification.json` and returns the verifier exit code.

## Check a returned folder

```sh
./native-validation -mode native -app inventor -pack /path/to/thavish-inventor-solidworks -dir inventor-run
./native-validation -mode native -app solidworks -pack /path/to/thavish-inventor-solidworks -dir solidworks-run
./native-validation -mode native -app fusion -pack /path/to/fusion-mac -dir fusion-run
./native-validation -app freecad -pack /path/to/fusion-mac -dir freecad-files
```

For FreeCAD use the Fusion pack source and supply the six saved `.FCStd` and six exported
`.step` files below. Recompute before saving. If the files include hidden intermediate
shapes, use `feruscad inspect --json nominal.FCStd` to identify the final solid and pass
`-select body-3` with its actual ID. That ID must select the final solid in every state.
FreeCAD has file verification only. For native evidence from an external host, include the
original `plate.FCStd` at the root of a copy of the pack and `input.FCStd` in the results.

The shared [plan](PlateValidation/plan.json) uses the pack name `thickness` for the thickness
edit. This sequence restores width before the independent 12 mm test. The manual pack's
combined 72 × 14 mm test uses different dimensions.

| File stem | Width × thickness (mm) | Through X from edge (mm) | Fillet (mm) | Source rule |
|---|---|---|---|---|
| nominal | 60 × 10 | 30 | 3 | pass |
| width | 72 × 10 | 36 | 3 | pass |
| restored | 60 × 10 | 30 | 3 | pass |
| thickness | 60 × 12 | 30 | 3 | pass |
| limit | 60 × 12 | 30 | 4 | refusal required |
| accepted | 60 × 12 | 30 | 3 | pass |

Each stem needs both files, for example `width.ipt` and `width.step`. The R4 files are
evidence of the invalid trial. The verifier checks the original source at R3.5 and requires
the specific “corner clearance” refusal at R4. A native rebuild error cannot satisfy this test.
Use the restored R3 copy for the accepted state.

### Evidence and checks

* The app writes schema 2. The verifier writes schema 1. Exit code zero means the requested checks passed.
  The default mode is `offline`. It ignores native reports and always sets
  `native_app_run` to false. Only `-mode native` and `-mode fusion` consume native evidence.
* The app report has `schema`, `app`, `version`, `native_app_run`, `ok` and an ordered
  `states` array. Each completed state has a `name` and `reopened_mm` with numeric
  `width`, `depth`, `thickness`, `fillet`, `half` and `rounding`. A failure includes
  `error` with the stage. Native verification requires a successful app report for the
  same app, all six states and exactly those six reopened values. Duplicate or unknown
  JSON fields fail verification. The Windows report may include `progress_writes_skipped`
  and its final `stage` must be `complete` when supplied.
* The app's `sha256` object maps each file name to its lowercase SHA-256 digest. Keep
  all 13 files with `native.json`, including the unchanged input copy (for example
  `input.f3d`), six saved parts and six STEP exports. Native mode checks every file
  against its digest and compares the input with the original pack. It rejects a saved
  part identical to the input, empty files and identical bytes across different formats
  or dimensions. The restored and accepted states can repeat the earlier geometry.
  Schema 2 identifies the pack by the input digest. It has no Git revision, pack ID or
  geometry summary fields. The hashes detect substitutions against the supplied report.
  They cannot authenticate the host or establish provenance if the report is rewritten.
* The verifier writes JSON to stdout. Check `ok` and `native_app_run` separately.
  Each completed row has `source_corner_clearance`, `saved` and `step`. A failed run
  reports the first error and retains completed rows. The app report alone covers
  rebuilds and parameter values. The verifier checks both saved geometry and exported STEP.
* Each file must pass FerusCAD inspection and STEP conversion with output readback.
  Inspection and conversion must agree on the source inventory. Conversion must include
  one definition and one occurrence with no exclusions except for explicit FreeCAD
  selection. Its byte count must match the output. The measurement must name that file
  and report consistent dimensions, bounds and bore sizes. The verifier reads planes,
  cylinders and circular edges from FerusCAD's normalized STEP. It expects a 40 mm depth,
  Ø6 through bore at (width / 2, 20), Ø4 bottom bore at (12, 20) to 4 mm, and a single
  corner round at maximum X and Y. Each checked surface must belong to one face and
  the closed shell must list every face exactly once. When the oracle reads the
  normalized STEP converted from a saved part, its face count must match
  `analytic.faces`. For an original vendor STEP export, the verifier skips this
  comparison because normalization can merge split cylindrical faces.
  Coordinates are relative to the lower edges.
  SOLIDWORKS starts at (0, 0, 0). The other packs start at (1, 1, 0).
* Length tolerance is 0.000001 mm. The analytic volume is calculated from the same
  matched bounds, radii and heights using the plate formula. This consistency check
  shares the dimensional assumptions and has a tolerance of 0.0001 mm³. Unsupported
  surface layouts fail the check. FerusCAD's mesh volume gives an independent coarse
  check within 2 mm³.
* **Use the OCP oracle for final native sign-off.** It independently checks solid
  validity and bounds and integrates volume within 0.0001 mm³. Append
  `-oracle ../fidelity/oracle.py -python /path/to/python` using the existing
  [OCP oracle](../fidelity/oracle.py) with OCP 7.9.3.1. It reads the STEP converted
  from the saved part and the original exported STEP. A requested oracle must pass.

## Offline tests

Set `PLATE_PACKS` to the folder that contains both extracted packs. Set `PLATE_RESULTS`
to an existing directory to keep the generated files and JSON reports.

```sh
python3 -B -m unittest -v
pwsh -NoProfile -File Test-Plate.ps1 -Results /path/to/new-mock-folder
PLATE_PACKS=/path/to/native-checks FERUSCAD=/path/to/feruscad go test -count=1 -v ./...
go vet ./...
```

The Fusion mock loads each saved copy from disk and checks the event, edits, rebuilds,
exports, hashes and failure reports. PowerShell tests use `-Mock -MockCad` with in-memory
app objects. The SOLIDWORKS mock uses PowerShell's Add-Type to provide a writable
indexed Equation property. Both mocks run all six states and check file hashes.
The tests also cover feature failures, dialog settings, cleanup, blocked
progress writes, undeletable progress cleanup, worker exit codes and a timeout
during reopen (including `.tmp` fallback).
Mock reports always set `native_app_run` to false. Go tests use temporary synthetic
manifests and stand-ins for the CLI and oracle to test all six states without installed
CAD apps. They also check lock contention and signal cleanup on Unix.
The Go integration test exports all six states for each app.
It removes the rule only in a temporary copy to make the R4 fixture and checks the original
source for the refusal. FreeCAD fixtures use fixed saved solids converted from STEP.
Negative tests replace only the saved F3D with a stale bore and only the exported STEP
with a 5 mm blind cut. Without `PLATE_PACKS`, Go skips the export test.
