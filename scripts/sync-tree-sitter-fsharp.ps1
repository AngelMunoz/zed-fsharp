# Sync Zed query files and grammar pins from MangelMaxime/tree-sitter-fsharp.
# Usage:
#   ./scripts/sync-tree-sitter-fsharp.ps1 [-Tag v0.3.0]
#   ./scripts/sync-tree-sitter-fsharp.ps1 -Check [-Tag v0.3.0]
# Never commits or pushes.
[CmdletBinding()]
param(
    [string]$Tag,
    [switch]$Check
)

$ErrorActionPreference = 'Stop'
$Upstream = 'https://github.com/MangelMaxime/tree-sitter-fsharp.git'
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$ExtensionToml = Join-Path $RepoRoot 'extension.toml'

function Invoke-GitCapture {
    param([string[]]$GitArgs)
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { $out = & git @GitArgs 2>&1 } finally { $ErrorActionPreference = $prev }
    if ($LASTEXITCODE -ne 0) { throw "git $($GitArgs -join ' ') failed (exit $LASTEXITCODE): $out" }
    return @($out | ForEach-Object { "$_" })
}

function Get-FileSha256([string]$Path) {
    # Normalize CRLF->LF so a Windows autocrlf checkout compares equal to upstream LF blobs.
    if (-not (Test-Path -LiteralPath $Path)) { return $null }
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $norm = New-Object System.Collections.Generic.List[byte]
    for ($i = 0; $i -lt $bytes.Length; $i++) {
        if ($bytes[$i] -eq 13 -and ($i + 1) -lt $bytes.Length -and $bytes[$i + 1] -eq 10) { continue }
        $norm.Add($bytes[$i])
    }
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try { return ([System.BitConverter]::ToString($sha.ComputeHash($norm.ToArray()))).Replace('-', '') }
    finally { $sha.Dispose() }
}

# --- Resolve tag ---
if ([string]::IsNullOrWhiteSpace($Tag)) {
    $lines = Invoke-GitCapture @('ls-remote', '--tags', '--refs', $Upstream)
    $tags = @()
    foreach ($line in $lines) {
        if ($line -match 'refs/tags/(v.+)$') { $tags += $Matches[1] }
    }
    if ($tags.Count -eq 0) { throw "No v* tags found at $Upstream" }
    $Tag = $tags | Sort-Object {
        $v = $_.TrimStart('v')
        try { [version]$v } catch { [version]'0.0' }
    } | Select-Object -Last 1
    Write-Host "Resolved latest tag: $Tag"
}

# --- Resolve tag -> commit SHA (prefer peeled annotated tag) ---
$remote = Invoke-GitCapture @('ls-remote', $Upstream, "refs/tags/$Tag", "refs/tags/$Tag^{}")
$sha = $null
foreach ($line in $remote) {
    if ($line.TrimEnd().EndsWith('^{}') -and $line -match '^([0-9a-f]{40})\s+') { $sha = $Matches[1] }
}
if (-not $sha) {
    foreach ($line in $remote) {
        if ($line -match '^([0-9a-f]{40})\s+') { $sha = $Matches[1] }
    }
}
if (-not $sha) { throw "Could not resolve tag '$Tag' at $Upstream" }
Write-Host "Tag $Tag -> commit $sha"

# --- Fetch upstream to temp dir ---
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("tree-sitter-fsharp-" + [guid]::NewGuid().ToString('N'))
$changed = @()
$diffs = @()
try {
    Invoke-GitCapture @('-c', 'core.autocrlf=false', '-c', 'core.eol=lf', 'clone', '--quiet', '--depth', '1', '--branch', $Tag, $Upstream, $tmp) | Out-Null
    $headLines = @(Invoke-GitCapture @('-C', $tmp, 'rev-parse', 'HEAD'))
    $head = "$($headLines[0])".Trim()
    if ($head -ne $sha) { $sha = $head }

    $mappings = @(
        @{ Src = (Join-Path $tmp 'queries/zed');           Dst = (Join-Path $RepoRoot 'languages/fsharp') },
        @{ Src = (Join-Path $tmp 'queries/zed/signature'); Dst = (Join-Path $RepoRoot 'languages/fsharp-signature') }
    )
    $pairs = @()
    foreach ($m in $mappings) {
        if (-not (Test-Path -LiteralPath $m.Src)) { throw "Missing upstream dir: $($m.Src)" }
        $files = @(Get-ChildItem -LiteralPath $m.Src -Filter '*.scm' -File | Sort-Object Name)
        if ($files.Count -ne 7) { throw "Expected 7 .scm files in $($m.Src), found $($files.Count)" }
        foreach ($f in $files) { $pairs += @{ SrcFile = $f.FullName; DstFile = (Join-Path $m.Dst $f.Name); Name = $f.Name } }
    }
    if ($pairs.Count -ne 14) { throw "Expected 14 query files, found $($pairs.Count)" }

    # Current pins
    $tomlText = Get-Content -LiteralPath $ExtensionToml -Raw
    $pins = @{}
    $section = $null
    foreach ($line in ($tomlText -split "`r?`n")) {
        if ($line -match '^\s*\[grammars\.(fsharp|fsharp_signature)\]\s*$') { $section = $Matches[1] }
        elseif ($line -match '^\s*\[') { $section = $null }
        elseif ($section -and $line -match 'commit\s*=\s*"([^"]+)"') { $pins[$section] = $Matches[1] }
    }
    foreach ($k in @('fsharp', 'fsharp_signature')) {
        if ($pins[$k] -ne $sha) { $diffs += "pin [grammars.$k]: $($pins[$k]) -> $sha" }
    }

    foreach ($p in $pairs) {
        if ((Get-FileSha256 $p.SrcFile) -ne (Get-FileSha256 $p.DstFile)) {
            $rel = $p.DstFile.Substring($RepoRoot.Length).TrimStart('\', '/')
            $diffs += "file differs: $rel"
            if (-not $Check) {
                Copy-Item -LiteralPath $p.SrcFile -Destination $p.DstFile -Force
                $changed += $rel
            }
        }
    }

    if (-not $Check -and ($pins['fsharp'] -ne $sha -or $pins['fsharp_signature'] -ne $sha)) {
        $outLines = @()
        $section = $null
        foreach ($line in ($tomlText -split "`r?`n")) {
            if ($line -match '^\s*\[grammars\.(fsharp|fsharp_signature)\]\s*$') { $section = $Matches[1] }
            elseif ($line -match '^\s*\[') { $section = $null }
            if ($section -and $line -match 'commit\s*=') {
                $line = $line -replace 'commit\s*=\s*"[^"]+"', "commit = `"$sha`""
            }
            $outLines += $line
        }
        $newText = ($outLines -join "`n").TrimEnd("`r", "`n") + "`n"
        [System.IO.File]::WriteAllText($ExtensionToml, $newText, (New-Object System.Text.UTF8Encoding($false)))
        $changed += 'extension.toml'
    }
}
finally {
    if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue }
}

# --- Report ---
if ($Check) {
    if ($diffs.Count -eq 0) {
        Write-Host "CHECK PASS: pins and all 14 query files match $Tag ($sha)"
        exit 0
    } else {
        Write-Host "CHECK FAIL: $($diffs.Count) difference(s) vs $Tag ($sha):"
        $diffs | ForEach-Object { Write-Host "  $_" }
        exit 1
    }
} else {
    if ($changed.Count -eq 0 -and $diffs.Count -eq 0) {
        Write-Host "Already in sync with $Tag ($sha): no changes."
    } else {
        Write-Host "Synced to $Tag ($sha). Changed $($changed.Count) item(s):"
        $changed | ForEach-Object { Write-Host "  $_" }
        if ($diffs.Count) { Write-Host "Diff summary:"; $diffs | ForEach-Object { Write-Host "  $_" } }
    }
    exit 0
}
