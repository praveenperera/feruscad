[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('inventor', 'solidworks')][string]$App,
    [Parameter(Mandatory)][string]$Pack,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Verifier,
    [string]$FerusCAD = 'feruscad'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$App = $App.ToLowerInvariant()
$inventor = $App -eq 'inventor'
$extension = if ($inventor) { 'ipt' } else { 'SLDPRT' }
$folder = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
$report = [ordered]@{
    schema         = 1
    app            = $App
    version        = ''
    native_app_run = $false
    ok             = $false
    states         = @()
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
    # export the entire active part, silent and as a copy
    $Model.ClearSelection2($true)
    $ok = $Model.Extension.SaveAs($FileName, 0, 3, $null, [ref]$errors, [ref]$warnings)
    if (!$ok -or $errors -or $warnings) {
        throw "SaveAs errors $errors, warnings $warnings"
    }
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
        if (!$Model.Rebuild2($false)) { throw 'Rebuild2 failed' }
        if ($part.SurfaceBodies.Count -ne 1 -or !$part.SurfaceBodies.Item(1).IsSolid) {
            throw 'Expected one Inventor solid'
        }
    }
    else {
        $equations = $Model.GetEquationMgr()
        if ($Edit) {
            foreach ($change in $State.edit.PSObject.Properties) {
                $i = Find-Equation $equations $change.Name
                $equations.Equation($i) = '"{0}" = {1}mm' -f $change.Name, $change.Value
            }
        }
        $null = $equations.EvaluateAll()
        if (!$Model.ForceRebuild3($false)) { throw 'ForceRebuild3 failed' }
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
        }
        if ([double]::IsNaN($mm) -or [math]::Abs($mm - $expected[$key]) -gt 1e-6) {
            throw "$key is $mm mm, expected $($expected[$key])"
        }
        $values[$key] = $mm
    }
    return $values
}

$stage = 'setup'
$doc = $null
try {
    $plan = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'PlateValidation/plan.json') -Raw | ConvertFrom-Json
    $inputFile = Join-Path $folder "input.$extension"
    Copy-Item -LiteralPath (Join-Path $Pack "plate.$extension") -Destination $inputFile
    $stage = 'start'
    $progID = if ($inventor) { 'Inventor.Application' } else { 'SldWorks.Application' }
    $cad = New-Object -ComObject $progID
    $report.native_app_run = $true
    $cad.Visible = $true
    $report.version = if ($inventor) { $cad.SoftwareVersion.DisplayVersion } else { $cad.RevisionNumber() }
    $stage = 'open'
    try {
        $doc = Open-Plate $inputFile
        foreach ($state in $plan) {
            $name = $state.name
            $stage = "$name edit"
            $null = Invoke-PlateRebuild -Model $doc -State $state -Edit $true
            $stage = "$name save"
            $saved = Join-Path $folder "$name.$extension"
            if ($inventor) { $doc.SaveAs($saved, $true) }
            else { Save-SolidWorksCopy $doc $saved }
            if (!(Get-Item -LiteralPath $saved).Length) { throw 'Empty saved file' }
            Close-Plate $doc
            $doc = $null
            $stage = "$name reopen"
            $doc = Open-Plate $saved
            $actual = Invoke-PlateRebuild -Model $doc -State $state -Edit $false
            $stage = "$name STEP"
            $step = Join-Path $folder "$name.step"
            if ($inventor) { Export-InventorStep $doc $step }
            else { Save-SolidWorksCopy $doc $step }
            if (!(Get-Item -LiteralPath $step).Length) { throw 'Empty STEP file' }
            $report.states += [ordered]@{ name = $name; reopened_mm = $actual }
        }
    }
    finally {
        if ($doc) { Close-Plate $doc }
    }
    $report.ok = $true
}
catch {
    $report.error = "$stage - $($_.Exception.Message)"
}

$json = $report | ConvertTo-Json -Depth 6
[IO.File]::WriteAllText((Join-Path $folder 'native.json'), $json, [Text.UTF8Encoding]::new($false))
if (!$report.ok) { $json; exit 1 }
if ($Verifier) {
    $result = & $Verifier -mode native -app $App -pack $Pack -dir $folder -cli $FerusCAD
    $code = $LASTEXITCODE
    [IO.File]::WriteAllLines((Join-Path $folder 'verification.json'), [string[]]$result, [Text.UTF8Encoding]::new($false))
    $result
    exit $code
}
$json
