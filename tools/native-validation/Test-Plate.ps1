# offline PowerShell COM boundary tests
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Results)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = (New-Item -ItemType Directory -Path $Results).FullName

# PowerShell classes cannot declare the named, writable indexer exposed by COM
if (!('PlateEquations' -as [type])) {
    Add-Type -TypeDefinition @'
public sealed class PlateEquations {
    public string[] Lines;
    public int Writes;
    public string Fault;
    public int Status;
    [System.Runtime.CompilerServices.IndexerName("Equation")]
    public string this[int index] {
        get { return Lines[index]; }
        set { Lines[index] = value; Writes++; }
    }
    public int GetCount() { return Lines.Length; }
    public int EvaluateAll() { return Fault == "evaluation" ? 0 : -1; }
    public double Value(int index) {
        Status = Fault == "equation" ? -1 : index;
        if (index == 4) return Millimetres(0) / 2;
        if (index == 5) return Millimetres(3);
        return Millimetres(index);
    }
    private double Millimetres(int index) {
        return int.Parse(Lines[index].Split('=')[1].TrimEnd('m'));
    }
}
'@
}

class InventorMock {
    [bool]$SilentOperation = $false
    [object]$SoftwareVersion = @{ DisplayVersion = 'mock' }
    [object]$Documents = $this
    [object]$ComponentDefinition = $this
    [object]$SurfaceBodies = $this
    [object]$Features = $this
    [object]$Parameters = $this
    [object]$ApplicationAddIns = $this
    [object]$TransientObjects = $this
    [int]$Count = 1
    [int]$Updates
    [int]$Opens
    [int]$Closes
    [int]$FailAt
    [bool]$BlockProgress
    [hashtable]$Values = @{}

    InventorMock([int]$failAt) {
        $this.FailAt = $failAt
        $initial = @{ width = 60; depth = 40; thickness = 10; fillet = 3; half = 30; rounding = 3 }
        foreach ($key in $initial.Keys) {
            $this.Values[$key] = @{ Expression = "$($initial[$key]) mm"; Value = $initial[$key] / 10 }
        }
    }
    [object]Open([string]$file, [bool]$visible) {
        $this.Opens++
        if (!$this.SilentOperation -or ![IO.File]::Exists($file)) { throw 'Bad Inventor open' }
        if ($this.BlockProgress -and $this.Opens -eq 1) {
            $null = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetDirectoryName($file)) 'progress.json.tmp'))
        }
        return $this
    }
    [bool]Rebuild2([bool]$accept) { return !$accept }
    [bool]Update2([bool]$accept) {
        $this.Updates++
        foreach ($value in $this.Values.Values) { $value.Value = [double]($value.Expression.Split(' ')[0]) / 10 }
        $this.Values.half.Value = $this.Values.width.Value / 2
        $this.Values.rounding.Value = $this.Values.fillet.Value
        return !$accept
    }
    [object]Item([object]$key) {
        if ($key -eq 1) {
            $health = if ($this.Updates -eq $this.FailAt) { 11780 } else { 11778 }
            return @{ IsSolid = $true; HealthStatus = $health; Name = 'BlindCut' }
        }
        return $this.Values[$key]
    }
    [void]Close([bool]$skipSave) { $this.Closes++ }
    [void]SaveAs([string]$file, [bool]$copy) {
        if (!$copy) { throw 'Original modified' }
        [IO.File]::WriteAllText($file, "saved $($this.Updates)")
    }
    [object]ItemById([string]$id) { return $this }
    [object]CreateTranslationContext() { return @{ Type = 0 } }
    [object]CreateNameValueMap() { return @{} }
    [object]CreateDataMedium() { return @{ FileName = '' } }
    [bool]HasSaveCopyAsOptions($model, $context, $options) { return $false }
    [void]SaveCopyAs($model, $context, $options, $medium) {
        [IO.File]::WriteAllText($medium.FileName, "step $($this.Updates)")
    }
}

class SolidWorksMock {
    [bool]$UserControl = $true
    [bool]$ShowFeatureErrorDialog = $true
    [object]$ActiveDoc = $this
    [object]$Extension = $this
    [string]$Fault
    [int]$Opens
    [int]$Closes
    [int]$Rebuilds
    [object]$Equations = (New-Object -TypeName PlateEquations)
    [object]$LastProgress
    [string]RevisionNumber() { return 'mock' }
    [object]OpenDoc6($file, $type, $options, $configuration, $errors, $warnings) {
        if ($this.UserControl -or $options -ne 1 -or ![IO.File]::Exists($file)) { throw 'Bad SOLIDWORKS open' }
        $this.Opens++
        $this.Equations.Lines = [IO.File]::ReadAllLines($file)[1..6]
        $this.Equations.Fault = $this.Fault
        $progress = Join-Path ([IO.Path]::GetDirectoryName($file)) 'progress.json'
        $this.LastProgress = [IO.File]::ReadAllText($progress) | ConvertFrom-Json
        return $this
    }
    [object]GetEquationMgr() { return $this.Equations }
    [bool]ForceRebuild3([bool]$topOnly) {
        if ($this.ShowFeatureErrorDialog) { throw 'Feature dialog enabled' }
        $this.Rebuilds++
        return $true
    }
    [int]GetWhatsWrongCount() {
        if ($this.Fault -eq 'feature' -and $this.Rebuilds -eq 2) { return 1 }
        return 0
    }
    [bool]GetWhatsWrong([ref]$features, [ref]$codes, [ref]$warnings) {
        $features.Value = @(@{ Name = 'Fillet1' })
        $codes.Value = @(17)
        $warnings.Value = @($false)
        return $true
    }
    [object[]]GetBodies2($type, $visible) { return @('solid') }
    [string]GetTitle() { return 'mock' }
    [string]GetPathName() { return 'mock.SLDPRT' }
    [void]ClearSelection2([bool]$all) {}
    [void]CloseDoc($title) { $this.Closes++ }
    [bool]SaveAs3($file, $version, $options, $pdf, $advanced, [ref]$errors, [ref]$warnings) {
        if ($options -ne 3 -or $null -ne $pdf -or $null -ne $advanced) { throw 'Bad copy options' }
        if ($this.Fault -eq 'export' -and $file.EndsWith('.step')) {
            $errors.Value = 8
            return $false
        }
        [IO.File]::WriteAllLines($file, [string[]](@([IO.Path]::GetFileName($file)) + $this.Equations.Lines))
        return $true
    }
}

function Test-MockRun($Cad, [string]$App, [string]$Case, [string]$Expected, [switch]$AllowProgressRemnants) {
    $folder = Join-Path $root $Case
    $null = & "$PSScriptRoot/Validate-Plate.ps1" -Mock -MockCad $Cad -App $App -Pack $root -OutputDirectory $folder
    $result = Get-Content -Raw -LiteralPath (Join-Path $folder 'native.json') | ConvertFrom-Json
    if ($result.native_app_run -ne $false -or $result.schema -ne 2) { throw "Invalid provenance in $Case" }
    if (!$AllowProgressRemnants -and (Get-ChildItem -LiteralPath $folder -Filter 'progress.json*')) { throw "Stale progress in $Case" }
    if ($AllowProgressRemnants) {
        if (!$result.PSObject.Properties['progress_writes_skipped'] -or $result.progress_writes_skipped -le 0) {
            throw "Expected skipped progress write count in $Case"
        }
    }
    if ($App -eq 'inventor') {
        if ($Cad.SilentOperation -or $Cad.Closes -ne $Cad.Opens) { throw "Inventor cleanup failed in $Case" }
    }
    elseif (!$Cad.UserControl -or !$Cad.ShowFeatureErrorDialog -or $Cad.Closes -ne $Cad.Opens) { throw "SOLIDWORKS cleanup failed in $Case" }
    if ($Expected) {
        if ($result.ok -or !$result.error.Contains($Expected)) { throw "Expected $Expected, got $($result.error)" }
    }
    else {
        if (!$result.ok -or $result.states.Count -ne 6 -or $Cad.Opens -ne 7 -or $Cad.Closes -ne 7 -or
            @($result.sha256.PSObject.Properties).Count -ne 13) { throw "Incomplete run in $Case - $($result | ConvertTo-Json -Depth 6)" }
        if ($App -eq 'solidworks' -and ($Cad.Equations.Writes -ne 5 -or $Cad.Rebuilds -ne 12)) {
            throw 'Expected five SOLIDWORKS equation writes and twelve rebuilds'
        }
        $expectedRows = @('nominal 60 10 3', 'width 72 10 3', 'restored 60 10 3', 'thickness 60 12 3', 'limit 60 12 4', 'accepted 60 12 3')
        $suffix = if ($App -eq 'inventor') { 'ipt' } else { 'SLDPRT' }
        if (!$result.sha256."input.$suffix") { throw "Missing input hash in $Case" }
        for ($i = 0; $i -lt $expectedRows.Count; $i++) {
            $row = $result.states[$i]
            $mm = $row.reopened_mm
            if ("$($row.name) $($mm.width) $($mm.thickness) $($mm.fillet)" -ne $expectedRows[$i] -or
                $mm.half -ne ($mm.width / 2) -or $mm.rounding -ne $mm.fillet -or $mm.depth -ne 40) {
                throw "Incorrect reopened values in $Case at $i"
            }
            if (!$result.sha256."$($row.name).$suffix" -or !$result.sha256."$($row.name).step") {
                throw "Missing output hash in $Case at $i"
            }
        }
    }
    foreach ($entry in $result.sha256.PSObject.Properties) {
        $actual = (Get-FileHash -LiteralPath (Join-Path $folder $entry.Name) -Algorithm SHA256).Hash
        if ($actual.ToLowerInvariant() -cne $entry.Value) { throw "Hash mismatch for $($entry.Name)" }
    }
    "Passed $Case"
}

[IO.File]::WriteAllText((Join-Path $root 'plate.ipt'), 'input')
[IO.File]::WriteAllLines((Join-Path $root 'plate.SLDPRT'), [string[]]@(
        "input",
        '"width" = 60mm', '"depth" = 40mm', '"thickness" = 10mm', '"fillet" = 3mm',
        '"half" = "width" / 2', '"rounding" = "fillet"'))
Test-MockRun -Cad ([InventorMock]::new(0)) -App inventor -Case complete -Expected ''
$blocked = [InventorMock]::new(0)
$blocked.BlockProgress = $true
Test-MockRun -Cad $blocked -App inventor -Case blocked-progress -Expected '' -AllowProgressRemnants
Test-MockRun -Cad ([InventorMock]::new(8)) -App inventor -Case cut -Expected 'thickness reopen - BlindCut HealthStatus 11780'
$complete = [SolidWorksMock]::new()
Test-MockRun -Cad $complete -App solidworks -Case solidworks -Expected ''
foreach ($test in @{
        feature    = 'nominal reopen - SOLIDWORKS reported 1 feature problems. Fillet1 code 17'
        evaluation = 'Unexpected EvaluateAll result 0'
        equation   = 'Equation failed for width'
        export     = 'nominal STEP - SaveAs3 errors 8'
    }.GetEnumerator()) {
    $sw = [SolidWorksMock]::new()
    $sw.Fault = $test.Key
    Test-MockRun -Cad $sw -App solidworks -Case $test.Key -Expected $test.Value
}

function Get-PlateTestProcess {
    param([string]$FilePath, [string[]]$ArgumentList, [switch]$PassThru, [switch]$NoNewWindow)
    if (!$FilePath -or !$PassThru -or !$NoNewWindow -or $ArgumentList -notcontains '-Worker') {
        throw 'Expected a separate PowerShell worker'
    }
    $destination = $ArgumentList[-1].Trim('"')
    if ($testProcess.Timeout) {
        $progress = [ordered]@{
            stage          = $complete.LastProgress.stage
            native_app_run = $true
            native_version = $complete.LastProgress.native_version
        }
        $progressName = if ($testProcess.ProgressTmpOnly) { 'progress.json.tmp' } else { 'progress.json' }
        [IO.File]::WriteAllText((Join-Path $destination $progressName), ($progress | ConvertTo-Json -Compress))
    }
    else {
        Copy-Item -LiteralPath $workerEvidence -Destination (Join-Path $destination 'native.json')
        if ($testProcess.LockCleanup) {
            $null = [IO.Directory]::CreateDirectory((Join-Path $destination 'progress.json'))
            $null = [IO.Directory]::CreateDirectory((Join-Path $destination 'progress.json.tmp'))
        }
    }
    return $testProcess
}

function Test-Wrapper([string]$Case, $Code, [string]$Expected) {
    $workerEvidence = Join-Path $root 'solidworks/native.json'
    $folder = Join-Path $root $Case
    $testProcess = [pscustomobject]@{
        Cached          = $false
        Waited          = $false
        Killed          = $false
        Disposed        = $false
        Timeout         = $Case -like 'timeout*'
        ProgressTmpOnly = $Case -eq 'timeout-tmp'
        LockCleanup     = $Case -eq 'cleanup-locked'
        ExitCode        = $Code
    }
    $testProcess | Add-Member ScriptProperty Handle {
        $this.Cached = $true
        return 1
    }
    $testProcess | Add-Member ScriptMethod WaitForExit {
        if (!$this.Cached) { throw 'Process handle was not cached before waiting' }
        if ($args.Count -eq 0) {
            if (!$this.Killed) { throw 'Unexpected unbounded wait' }
            return
        }
        $this.Waited = $true
        return !$this.Timeout
    }
    $testProcess | Add-Member ScriptMethod Kill { $this.Killed = $true }
    $testProcess | Add-Member ScriptMethod Dispose { $this.Disposed = $true }
    # scope the process double to this call so the wrapper never starts COM
    Set-Alias -Scope Local -Name Start-Process -Value Get-PlateTestProcess
    $output = & "$PSScriptRoot/Validate-Plate.ps1" -App solidworks -Pack $root -OutputDirectory $folder
    $result = $output | ConvertFrom-Json
    if (!$testProcess.Waited -or !$testProcess.Disposed -or $testProcess.Killed -ne $testProcess.Timeout) {
        throw "Incorrect worker lifecycle in $Case"
    }
    if ($Expected) {
        if ($LASTEXITCODE -ne 1 -or $result.ok -or !$result.error.Contains($Expected)) {
            throw "Expected $Expected, got $output"
        }
    }
    elseif (!$result.ok -or $result.states.Count -ne 6) { throw "Expected a complete worker result, got $output" }
    $saved = Join-Path $folder 'native.json'
    if ($testProcess.Timeout) {
        $failure = [IO.File]::ReadAllText($saved) | ConvertFrom-Json
        if ($failure.ok -or $failure.stage -ne 'accepted reopen' -or $failure.version -ne 'mock' -or
            $failure.native_app_run -ne $true -or !$failure.error.Contains('timed out')) {
            throw 'Worker timeout lost the stage or app identity'
        }
    }
    else {
        if ($result.states.Count -ne 6 -or @($result.sha256.PSObject.Properties).Count -ne 13 -or
            (Get-FileHash -LiteralPath $saved).Hash -ne (Get-FileHash -LiteralPath $workerEvidence).Hash) {
            throw "Wrapper changed worker evidence in $Case"
        }
    }
    "Passed $Case"
}

Test-Wrapper -Case success -Code 0 -Expected ''
Test-Wrapper -Case cleanup-locked -Code 0 -Expected ''
Test-Wrapper -Case missing-code -Code $null -Expected 'no exit code'
Test-Wrapper -Case nonzero-code -Code 8 -Expected 'exited with code 8'
Test-Wrapper -Case timeout -Code $null -Expected 'accepted reopen - COM timed out'
Test-Wrapper -Case timeout-tmp -Code $null -Expected 'accepted reopen - COM timed out'
