[CmdletBinding(DefaultParameterSetName = 'Native')]
param(
    [Parameter(Mandatory)][ValidateSet('inventor', 'solidworks')][string]$App,
    [Parameter(Mandatory, ParameterSetName = 'Native')]
    [Parameter(Mandatory, ParameterSetName = 'Mock')][string]$Pack,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(ParameterSetName = 'Native')][string]$Verifier,
    [Parameter(ParameterSetName = 'Native')][string]$FerusCAD = 'feruscad',
    [Parameter(ParameterSetName = 'Native')][ValidateRange(1, 86400)][int]$TimeoutSeconds = 600,
    [Parameter(Mandatory, ParameterSetName = 'Mock')][switch]$Mock,
    [Parameter(Mandatory, ParameterSetName = 'Mock')][object]$MockCad,
    [Parameter(Mandatory, ParameterSetName = 'Worker', DontShow)][switch]$Worker
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$App = $App.ToLowerInvariant()
$inventor = $App -eq 'inventor'
$extension = if ($inventor) { 'ipt' } else { 'SLDPRT' }
$folder = if ($Worker) { (Get-Item -LiteralPath $OutputDirectory).FullName }
else { (New-Item -ItemType Directory -Path $OutputDirectory).FullName }
$inputFile = Join-Path $folder "input.$extension"
$reportFile = Join-Path $folder 'native.json'
$progressFile = Join-Path $folder 'progress.json'
$wrapperError = $null
$skippedProgressWrites = 0
$report = [ordered]@{
    schema         = 2
    app            = $App
    version        = ''
    stage          = 'setup'
    native_app_run = $false
    ok             = $false
    states         = @()
    sha256         = [ordered]@{}
}

function Write-PlateProgress([string]$Stage) {
    $report.stage = $Stage
    $snapshot = [ordered]@{
        stage          = $Stage
        native_app_run = $report.native_app_run
        native_version = $report.version
    } | ConvertTo-Json -Compress
    # keep the previous complete snapshot if the worker is killed during a write
    # retry briefly and ignore transient antivirus or indexer locks so progress logging cannot fail a healthy run
    $encoding = [Text.UTF8Encoding]::new($false)
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        try {
            [IO.File]::WriteAllText("$progressFile.tmp", $snapshot, $encoding)
            if ([IO.File]::Exists($progressFile)) {
                [IO.File]::Replace("$progressFile.tmp", $progressFile, [System.Management.Automation.Language.NullString]::Value)
            }
            else { [IO.File]::Move("$progressFile.tmp", $progressFile) }
            return
        }
        catch [IO.IOException], [UnauthorizedAccessException] {
            if ($attempt -lt 3) {
                Start-Sleep -Milliseconds 25
                continue
            }
            $script:skippedProgressWrites++
            Write-Verbose "Skipped progress update for ${Stage}: $($_.Exception.Message)"
        }
    }
}

function Read-PlateProgress {
    # fall back to the temp snapshot if File.Replace failed after removing progress.json
    foreach ($candidate in @($progressFile, "$progressFile.tmp")) {
        if (![IO.File]::Exists($candidate)) { continue }
        try {
            $parsed = [IO.File]::ReadAllText($candidate) | ConvertFrom-Json
            if ($parsed -and $parsed.PSObject.Properties['stage']) {
                return $parsed
            }
        }
        catch {
            Write-Verbose "Skipped unreadable progress file ${candidate}: $($_.Exception.Message)"
        }
    }
    return $null
}

function Clear-PlateProgressFile([string]$Path) {
    try {
        [IO.File]::Delete($Path)
    }
    catch [IO.IOException], [UnauthorizedAccessException] {
        Write-Verbose "Skipped progress cleanup for ${Path}: $($_.Exception.Message)"
    }
}

function Get-PlateHash([string]$FileName) {
    if (!(Get-Item -LiteralPath $FileName).Length) { throw "Empty file $FileName" }
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $FileName).Hash.ToLowerInvariant()
}

function Invoke-CadProcess([int]$TimeoutSeconds) {
    # a blocked COM call cannot check a timer in its own thread
    $shell = if ($PSVersionTable.PSEdition -eq 'Desktop') { 'powershell.exe' } else { 'pwsh' }
    $arguments = @('-NoProfile', '-NonInteractive', '-File', ('"{0}"' -f $PSCommandPath),
        '-Worker', '-App', $App, '-OutputDirectory', ('"{0}"' -f $folder))
    $process = Start-Process -FilePath (Join-Path $PSHOME $shell) -ArgumentList $arguments -PassThru -NoNewWindow
    try {
        # Windows PowerShell 5.1 needs the handle before WaitForExit to retain the exit code
        $null = $process.Handle
        if (!$process.WaitForExit($TimeoutSeconds * 1000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "COM timed out after $TimeoutSeconds s. Check the CAD session before retrying."
        }
        if ($null -eq $process.ExitCode) { throw 'PowerShell worker returned no exit code' }
        if ($process.ExitCode -ne 0) { throw "PowerShell worker exited with code $($process.ExitCode)" }
    }
    finally { $process.Dispose() }
}

function Open-Plate([string]$FileName) {
    if ($inventor) {
        return $cad.Documents.Open($FileName, $true)
    }
    $errors = $warnings = 0
    # part document, silent open, Default configuration
    $model = $cad.OpenDoc6($FileName, 1, 1, 'Default', [ref]$errors, [ref]$warnings)
    if (!$model -or $errors -or $warnings) {
        if ($model) { $cad.CloseDoc($model.GetTitle()) }
        throw "OpenDoc6 errors $errors, warnings $warnings"
    }
    return $model
}

function Close-Plate($Model) {
    if ($inventor) { $Model.Close($true) }
    else { $cad.CloseDoc($Model.GetTitle()) }
}

function Save-SolidWorksCopy($Model, [string]$FileName) {
    $errors = $warnings = 0
    if ($cad.ActiveDoc.GetPathName() -ne $Model.GetPathName()) { throw 'Part is not active for SaveAs3' }
    $Model.ClearSelection2($true)
    # silent copy of the full part, no PDF export data or advanced reference options
    $ok = $Model.Extension.SaveAs3($FileName, 0, 3, $null, $null, [ref]$errors, [ref]$warnings)
    if (!$ok -or $errors -or $warnings) {
        throw "SaveAs3 errors $errors, warnings $warnings"
    }
}

function Assert-SolidWorksHealth($Model) {
    $count = $Model.Extension.GetWhatsWrongCount()
    if ($count -eq 0) { return }
    $features = $codes = $warnings = $null
    $details = try {
        if ($Model.Extension.GetWhatsWrong([ref]$features, [ref]$codes, [ref]$warnings)) {
            for ($i = 0; $i -lt $count; $i++) {
                "$($features[$i].Name) code $($codes[$i]) warning $($warnings[$i])"
            }
        }
    }
    catch { $_.Exception.Message }
    throw "SOLIDWORKS reported $count feature problems. $($details -join ', ')"
}

function Export-InventorStep($Model, [string]$FileName) {
    $translator = $cad.ApplicationAddIns.ItemById('{90AF7F40-0C01-11D5-8E83-0010B541CD80}')
    $objects = $cad.TransientObjects
    $context = $objects.CreateTranslationContext()
    $context.Type = 13059 # kFileBrowseIOMechanism
    $options = $objects.CreateNameValueMap()
    $null = $translator.HasSaveCopyAsOptions($Model, $context, $options)
    $medium = $objects.CreateDataMedium()
    $medium.FileName = $FileName
    $translator.SaveCopyAs($Model, $context, $options, $medium)
}

function Find-Equation($Equations, [string]$Name) {
    for ($i = 0; $i -lt $Equations.GetCount(); $i++) {
        $left = ($Equations.Equation($i) -split '=', 2)[0].Trim()
        if ($left -ceq ('"' + $Name + '"')) { return $i }
    }
    throw "Missing global variable $Name"
}

function Invoke-PlateRebuild($Model, $State, [bool]$Edit) {
    $expected = [ordered]@{
        width     = $State.width
        depth     = 40
        thickness = $State.thickness
        fillet    = $State.fillet
        half      = $State.width / 2
        rounding  = $State.fillet
    }
    if ($inventor) {
        $part = $Model.ComponentDefinition
        if ($Edit) {
            foreach ($change in $State.edit.PSObject.Properties) {
                $parameter = $part.Parameters.Item($change.Name)
                $parameter.Expression = "$($change.Value) mm"
            }
        }
        $rebuilt = $Model.Rebuild2($false)
        $updated = $Model.Update2($false)
        if (!$part.Features.Count) { throw 'No Inventor features' }
        for ($i = 1; $i -le $part.Features.Count; $i++) {
            $feature = $part.Features.Item($i)
            # kUpToDateHealth is the only acceptable status for this plate
            if ($feature.HealthStatus -ne 11778) {
                throw "$($feature.Name) HealthStatus $($feature.HealthStatus)"
            }
        }
        if (!$rebuilt -or !$updated) { throw "Rebuild2 $rebuilt, Update2 $updated" }
        if ($part.SurfaceBodies.Count -ne 1 -or !$part.SurfaceBodies.Item(1).IsSolid) {
            throw 'Expected one Inventor solid'
        }
    }
    else {
        $equations = $Model.GetEquationMgr()
        $dialogs = $Model.ShowFeatureErrorDialog
        try {
            $Model.ShowFeatureErrorDialog = $false
            if ($Edit) {
                foreach ($change in $State.edit.PSObject.Properties) {
                    $i = Find-Equation $equations $change.Name
                    $equations.Equation($i) = '"{0}" = {1}mm' -f $change.Name, $change.Value
                }
            }
            # EvaluateAll returns -1 on both success and failure, check each equation below
            $evaluation = $equations.EvaluateAll()
            $rebuilt = $Model.ForceRebuild3($false)
            Assert-SolidWorksHealth $Model
        }
        finally { $Model.ShowFeatureErrorDialog = $dialogs }
        if ($evaluation -ne -1) { throw "Unexpected EvaluateAll result $evaluation" }
        if (!$rebuilt) { throw 'ForceRebuild3 failed' }
        $bodies = $Model.GetBodies2(0, $false)
        if (!$bodies -or @($bodies).Count -ne 1) { throw 'Expected one SOLIDWORKS solid' }
    }
    $values = [ordered]@{}
    foreach ($key in $expected.Keys) {
        if ($inventor) {
            $mm = 10 * $part.Parameters.Item($key).Value
        }
        else {
            $i = Find-Equation $equations $key
            $mm = $equations.Value($i)
            if ($equations.Status -ne $i) { throw "Equation failed for $key" }
        }
        if ([double]::IsNaN($mm) -or [math]::Abs($mm - $expected[$key]) -gt 1e-6) {
            throw "$key is $mm mm, expected $($expected[$key])"
        }
        $values[$key] = $mm
    }
    return $values
}

function Invoke-PlateRun($MockCad) {
    $doc = $null
    try {
        Write-PlateProgress 'setup'
        $plan = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'PlateValidation/plan.json') -Raw | ConvertFrom-Json
        $report.sha256["input.$extension"] = Get-PlateHash $inputFile
        Write-PlateProgress 'start'
        $progID = if ($inventor) { 'Inventor.Application' } else { 'SldWorks.Application' }
        if ($Mock) { $cad = $MockCad }
        else {
            $cad = New-Object -ComObject $progID
            $report.native_app_run = $true
        }
        Write-PlateProgress 'version'
        $report.version = if ($inventor) { $cad.SoftwareVersion.DisplayVersion } else { $cad.RevisionNumber() }
        Write-PlateProgress 'open'
        $setting = if ($inventor) { 'SilentOperation' } else { 'UserControl' }
        $previous = $cad.$setting
        try {
            $cad.$setting = $inventor
            $doc = Open-Plate $inputFile
            foreach ($state in $plan) {
                $name = $state.name
                Write-PlateProgress "$name edit"
                $null = Invoke-PlateRebuild -Model $doc -State $state -Edit $true
                Write-PlateProgress "$name save"
                $saved = Join-Path $folder "$name.$extension"
                if ($inventor) { $doc.SaveAs($saved, $true) }
                else { Save-SolidWorksCopy $doc $saved }
                Write-PlateProgress "$name close"
                Close-Plate $doc
                $doc = $null
                $report.sha256["$name.$extension"] = Get-PlateHash $saved
                Write-PlateProgress "$name reopen"
                $doc = Open-Plate $saved
                $actual = Invoke-PlateRebuild -Model $doc -State $state -Edit $false
                Write-PlateProgress "$name STEP"
                $step = Join-Path $folder "$name.step"
                if ($inventor) { Export-InventorStep $doc $step }
                else { Save-SolidWorksCopy $doc $step }
                $report.sha256["$name.step"] = Get-PlateHash $step
                $report.states += [ordered]@{ name = $name; reopened_mm = $actual }
            }
            Write-PlateProgress 'cleanup'
        }
        finally {
            try { if ($doc) { Close-Plate $doc } }
            finally { $cad.$setting = $previous }
        }
        $report.stage = 'complete'
        $report.ok = $true
    }
    catch {
        $report.error = "$($report.stage) - $($_.Exception.Message)"
    }
}

try {
    if (!$Worker) {
        Copy-Item -LiteralPath (Join-Path $Pack "plate.$extension") -Destination $inputFile
    }
    if ($Worker -or $Mock) { Invoke-PlateRun $MockCad }
    else { Invoke-CadProcess $TimeoutSeconds }
}
catch {
    $wrapperError = $_.Exception.Message
}

if ([IO.File]::Exists($reportFile)) {
    # only the worker owns the published report, even if the process status is missing
    $json = [IO.File]::ReadAllText($reportFile)
    $report = $json | ConvertFrom-Json
    if ($wrapperError) {
        $report.ok = $false
        $report | Add-Member -Force -NotePropertyName error -NotePropertyValue "wrapper - $wrapperError Worker evidence retained in $reportFile"
        $json = $report | ConvertTo-Json -Depth 6
    }
}
else {
    if (!$Worker -and !$Mock -and !$wrapperError) { $wrapperError = 'PowerShell worker produced no report' }
    if ($wrapperError) {
        $last = Read-PlateProgress
        if ($last) {
            $report.stage = $last.stage
            $report.native_app_run = [bool]$last.native_app_run
            $report.version = $last.native_version
        }
        $report.error = "$($report.stage) - $wrapperError"
    }
    if ($skippedProgressWrites -gt 0) {
        $report.progress_writes_skipped = $skippedProgressWrites
    }
    $json = $report | ConvertTo-Json -Depth 6
    [IO.File]::WriteAllText("$reportFile.tmp", $json, [Text.UTF8Encoding]::new($false))
    [IO.File]::Move("$reportFile.tmp", $reportFile)
}
Clear-PlateProgressFile $progressFile
Clear-PlateProgressFile "$progressFile.tmp"
if ($Worker) { return }
if (!$report.ok) { $json; exit 1 }
if ($Verifier) {
    $result = & $Verifier -mode native -app $App -pack $Pack -dir $folder -cli $FerusCAD
    $code = $LASTEXITCODE
    [IO.File]::WriteAllLines((Join-Path $folder 'verification.json'), [string[]]$result, [Text.UTF8Encoding]::new($false))
    $result
    exit $code
}
$json
