# offline PowerShell COM boundary tests
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Results)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = (New-Item -ItemType Directory -Path $Results).FullName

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
    [int]$Closes
    [int]$Rebuilds
    [int]$Status
    [string]RevisionNumber() { return 'mock' }
    [object]OpenDoc6($file, $type, $options, $configuration, $errors, $warnings) {
        if ($this.UserControl -or $options -ne 1 -or ![IO.File]::Exists($file)) { throw 'Bad SOLIDWORKS open' }
        return $this
    }
    [object]GetEquationMgr() { return $this }
    [int]EvaluateAll() {
        if ($this.Fault -eq 'evaluation') { return 0 }
        return -1
    }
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
    [int]GetCount() { return 6 }
    [string]Equation([int]$index) {
        return '"{0}" = 0' -f @('width', 'depth', 'thickness', 'fillet', 'half', 'rounding')[$index]
    }
    [double]Value([int]$index) {
        $this.Status = if ($this.Fault -eq 'equation') { -1 } else { $index }
        return @(60, 40, 10, 3, 30, 3)[$index]
    }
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
        [IO.File]::WriteAllText($file, 'saved part')
        return $true
    }
}

function Test-MockRun($Cad, [string]$App, [string]$Case, [string]$Expected) {
    $folder = Join-Path $root $Case
    $null = & "$PSScriptRoot/Validate-Plate.ps1" -Mock -MockCad $Cad -App $App -Pack $root -OutputDirectory $folder
    $result = Get-Content -Raw -LiteralPath (Join-Path $folder 'native.json') | ConvertFrom-Json
    if ($result.native_app_run -ne $false -or $result.schema -ne 2) { throw "Invalid provenance in $Case" }
    if ($App -eq 'inventor') {
        if ($Cad.SilentOperation -or $Cad.Closes -ne $Cad.Opens) { throw "Inventor cleanup failed in $Case" }
    }
    elseif (!$Cad.UserControl -or !$Cad.ShowFeatureErrorDialog -or $Cad.Closes -ne $Cad.Rebuilds) { throw "SOLIDWORKS cleanup failed in $Case" }
    if ($Expected) {
        if ($result.ok -or !$result.error.Contains($Expected)) { throw "Expected $Expected, got $($result.error)" }
    }
    elseif (!$result.ok -or $result.states.Count -ne 6 -or $result.states[1].reopened_mm.half -ne 36 -or
        @($result.sha256.PSObject.Properties).Count -ne 13) { throw "Incomplete run in $Case - $($result | ConvertTo-Json)" }
    foreach ($entry in $result.sha256.PSObject.Properties) {
        $actual = (Get-FileHash -LiteralPath (Join-Path $folder $entry.Name) -Algorithm SHA256).Hash
        if ($actual.ToLowerInvariant() -cne $entry.Value) { throw "Hash mismatch for $($entry.Name)" }
    }
    "Passed $Case"
}

foreach ($suffix in 'ipt', 'SLDPRT') { [IO.File]::WriteAllText((Join-Path $root "plate.$suffix"), 'input') }
Test-MockRun -Cad ([InventorMock]::new(0)) -App inventor -Case complete -Expected ''
Test-MockRun -Cad ([InventorMock]::new(8)) -App inventor -Case cut -Expected 'thickness reopen - BlindCut HealthStatus 11780'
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
