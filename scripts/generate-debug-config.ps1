<#
.SYNOPSIS
    Generates .zed/debug.json entries for every executable project in a solution.

.DESCRIPTION
    Finds the solution under -Root via `dotnet sln <Root> list`, queries each
    project with MSBuild, and emits one netcoredbg launch entry per Exe/WinExe
    project. Library and test projects are excluded.

.EXAMPLE
    pwsh scripts/generate-debug-config.ps1
    pwsh scripts/generate-debug-config.ps1 -Root C:\src\MyApp -Force
#>
[CmdletBinding()]
param(
    [string]$Root = (Get-Location).Path,
    [string]$Output,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$Root = (Resolve-Path -LiteralPath $Root).Path
if (-not $Output) {
    $Output = Join-Path $Root '.zed\debug.json'
} elseif (-not [System.IO.Path]::IsPathRooted($Output)) {
    $Output = Join-Path $Root $Output
}

if ((Test-Path -LiteralPath $Output) -and -not $Force) {
    throw "Refusing to overwrite existing file: $Output (use -Force to overwrite)"
}

function Get-RelativePath {
    param([string]$Base, [string]$Path)
    $baseUri = [System.Uri]::new(([System.IO.Path]::GetFullPath($Base).TrimEnd('\', '/') + '\'))
    $pathUri = [System.Uri]::new([System.IO.Path]::GetFullPath($Path))
    return [System.Uri]::UnescapeDataString($baseUri.MakeRelativeUri($pathUri).ToString())
}

function Test-IsTestProject {
    param([string]$ProjectPath)
    $fileName = [System.IO.Path]::GetFileName($ProjectPath)
    if ($fileName.ToLowerInvariant().Contains('.test')) { return $true }
    foreach ($segment in ($ProjectPath -split '[\\/]')) {
        if ($segment -ieq 'test' -or $segment -ieq 'tests') { return $true }
    }
    return $false
}

# Find projects via the solution. -Root may be a directory, a solution
# directory, or a solution file accepted by `dotnet sln`.
$slnOutput = & dotnet sln $Root list 2>&1
if ($LASTEXITCODE -ne 0) {
    throw "Failed to list projects with 'dotnet sln $Root list': $($slnOutput -join [Environment]::NewLine)"
}

$projects = @()
$pastHeader = $false
foreach ($line in $slnOutput) {
    $text = "$line".Trim()
    if (-not $pastHeader) {
        if ($text -match '^-+$') { $pastHeader = $true }
        continue
    }
    if ($text) { $projects += $text }
}
if (-not $pastHeader -or $projects.Count -eq 0) {
    throw "No projects found by 'dotnet sln $Root list'."
}

# Directory that listed (relative) project paths are resolved against.
$slnBase = if (Test-Path -LiteralPath $Root -PathType Leaf) { Split-Path $Root -Parent } else { $Root }

$entries = @()
$skipped = @()
foreach ($project in $projects) {
    $projectPath = if ([System.IO.Path]::IsPathRooted($project)) {
        $project
    } else {
        Join-Path $slnBase $project
    }

    if (Test-IsTestProject $projectPath) {
        $skipped += "$projectPath (test project)"
        continue
    }

    $raw = & dotnet msbuild $projectPath '-getProperty:OutputType,TargetPath,AssemblyName,TargetFramework' 2>&1
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "Skipping $projectPath : dotnet msbuild failed: $($raw -join ' ')"
        $skipped += "$projectPath (msbuild failed)"
        continue
    }

    try {
        $props = ("$($raw -join [Environment]::NewLine)" | ConvertFrom-Json).Properties
    } catch {
        Write-Warning "Skipping $projectPath : could not parse MSBuild JSON output: $_"
        $skipped += "$projectPath (unparseable msbuild output)"
        continue
    }

    $outputType = "$($props.OutputType)".Trim()
    if ($outputType -ine 'Exe' -and $outputType -ine 'WinExe') {
        $skipped += "$projectPath (OutputType '$outputType')"
        continue
    }

    $targetPath = "$($props.TargetPath)".Trim()
    if (-not $targetPath) {
        Write-Warning "Skipping $projectPath : MSBuild reported no TargetPath"
        $skipped += "$projectPath (no TargetPath)"
        continue
    }

    # Label by project name, not AssemblyName: several heads (Windows/Linux/
    # Mac) commonly share one AssemblyName and must stay distinguishable.
    $label = [System.IO.Path]::GetFileNameWithoutExtension($projectPath)

    $relativeProgram = Get-RelativePath -Base $Root -Path $targetPath
    $entries += [ordered]@{
        label       = $label
        adapter     = 'netcoredbg'
        request     = 'launch'
        program     = "`$ZED_WORKTREE_ROOT/$relativeProgram"
        cwd         = '$ZED_WORKTREE_ROOT'
        args        = @()
        env         = [pscustomobject]@{}
        stopAtEntry = $false
    }
}

$outputDir = Split-Path $Output -Parent
if ($outputDir -and -not (Test-Path -LiteralPath $outputDir)) {
    New-Item -ItemType Directory -Force -Path $outputDir | Out-Null
}

# Re-check at write time in case the file appeared while querying MSBuild.
if ((Test-Path -LiteralPath $Output) -and -not $Force) {
    throw "Refusing to overwrite existing file: $Output (use -Force to overwrite)"
}

$json = ConvertTo-Json -InputObject @($entries) -Depth 10
if ($entries.Count -eq 0) { $json = '[]' }
Set-Content -LiteralPath $Output -Value $json -Encoding UTF8

Write-Host "Wrote $($entries.Count) debug entr$(if ($entries.Count -eq 1) { 'y' } else { 'ies' }) to $Output"
foreach ($entry in $entries) { Write-Host "  - $($entry.label): $($entry.program)" }
if ($skipped.Count -gt 0) {
    Write-Host "Skipped $($skipped.Count) project(s):"
    foreach ($item in $skipped) { Write-Host "  - $item" }
}
