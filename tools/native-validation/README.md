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

## Inventor and SOLIDWORKS

Use Windows PowerShell 5.1 with the installed desktop app, its license and STEP translator.
Close other part documents before the run. Use a new directory for each command.
The script reads `plate.ipt` or `plate.SLDPRT` from `thavish-inventor-solidworks`.
Keep the script and the adjacent `PlateValidation` folder together.

```powershell
.\Validate-Plate.ps1 -App inventor -Pack C:\packs\thavish-inventor-solidworks -OutputDirectory C:\runs\inventor
.\Validate-Plate.ps1 -App solidworks -Pack C:\packs\thavish-inventor-solidworks -OutputDirectory C:\runs\solidworks
```

Each command starts COM, edits a copy, rebuilds, saves a new part, closes it and reopens
it before the next rebuild and STEP export. Inventor uses named parameters, Rebuild2 and
the STEP translator. SOLIDWORKS uses global variables in the Default configuration,
EvaluateAll and ForceRebuild3. Use the pack's millimetre units. A missing variable,
incorrect value, rebuild failure, empty export or SOLIDWORKS open/save warning stops the run.

The script writes `native.json` and prints the app result. Return the whole output directory.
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
FreeCAD has file verification only. An external host can supply the native evidence below.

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

* Both JSON reports use schema 1. Exit code zero means the requested checks passed.
  The default mode is `offline`. It ignores native reports and always sets
  `native_app_run` to false. Only `-mode native` and `-mode fusion` consume native evidence.
* The app report has `schema`, `app`, `version`, `native_app_run`, `ok` and an ordered
  `states` array. Each completed state has a `name` and `reopened_mm` with numeric
  `width`, `depth`, `thickness`, `fillet`, `half` and `rounding`. A failure includes
  `error` with the stage. Native verification requires a successful app report for the
  same app, all six states and the correct reopened values.
* The verifier writes JSON to stdout. Check `ok` and `native_app_run` separately.
  Each completed row has `source_corner_clearance`, `saved` and `step`. A failed run
  reports the first error and retains completed rows. The app report alone covers
  rebuilds and parameter values. The verifier checks both saved geometry and exported STEP.
* Each file must pass FerusCAD inspection and STEP conversion with output readback.
  The verifier checks bounds, a through hole and a flat blind floor. It reads planes,
  cylinders and circular edges from FerusCAD's normalized STEP. It expects a 40 mm depth,
  Ø6 through bore at (width / 2, 20), Ø4 bottom bore at (12, 20) to 4 mm, and a single
  corner round at maximum X and Y. Coordinates are relative to the lower edges.
  SOLIDWORKS starts at (0, 0, 0). The other packs start at (1, 1, 0).
* Length tolerance is 0.000001 mm. Analytic volume uses the pack formula with measured
  bounds, radii and heights. The volume tolerance is 0.0001 mm³. FerusCAD's mesh volume
  is a separate coarse check within 2 mm³. The analytic check is specific to this plate.
  Unsupported surface layouts fail the check.
* To add independent solid validity, bounds and volume checks, append
  `-oracle ../fidelity/oracle.py -python /path/to/python` using the existing
  [OCP oracle](../fidelity/oracle.py) with OCP 7.9.3.1. It reads the STEP converted
  from the saved part and the original exported STEP. A requested oracle must pass.

## Offline tests

Set `PLATE_PACKS` to the folder that contains both extracted packs. Set `PLATE_RESULTS`
to an existing directory to keep the generated files and JSON reports.

```sh
python3 -B -m unittest -v
PLATE_PACKS=/path/to/native-checks FERUSCAD=/path/to/feruscad go test -count=1 -v ./...
go vet ./...
```

The Fusion mock loads each saved copy from disk and checks the event, edits, rebuilds,
exports and failure reports. The Go integration test exports all six states for each app.
It removes the rule only in a temporary copy to make the R4 fixture and checks the original
source for the refusal. FreeCAD fixtures use fixed saved solids converted from STEP.
Negative tests replace only the saved F3D with a stale bore and only the exported STEP
with a 5 mm blind cut. Without `PLATE_PACKS`, Go skips the export test.
