param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('patch', 'minor', 'major')]
    [string] $Kind
)

$ErrorActionPreference = 'Stop'
$manifestPath = Join-Path (Get-Location) 'Cargo.toml'
$manifest = [System.IO.File]::ReadAllText($manifestPath)
$packagePattern = '(?ms)^\[package\]\r?\n(?<body>.*?)(?=^\[|\z)'
$packages = [regex]::Matches($manifest, $packagePattern)
if ($packages.Count -ne 1) {
    throw 'Cargo.toml doit contenir une seule section [package].'
}

$package = $packages[0]
$versionPattern = '(?m)^version[ \t]*=[ \t]*"(?<major>0|[1-9]\d*)\.(?<minor>0|[1-9]\d*)\.(?<patch>0|[1-9]\d*)"(?=[ \t]*\r?$)'
$versions = [regex]::Matches($package.Value, $versionPattern)
if ($versions.Count -ne 1) {
    throw 'La version du package doit être une version stable majeure.mineure.correctif.'
}

$current = $versions[0]
$major = [uint64] $current.Groups['major'].Value
$minor = [uint64] $current.Groups['minor'].Value
$patch = [uint64] $current.Groups['patch'].Value
switch ($Kind) {
    'major' {
        if ($major -eq [uint64]::MaxValue) { throw 'La version majeure est trop grande.' }
        $major++; $minor = 0; $patch = 0
    }
    'minor' {
        if ($minor -eq [uint64]::MaxValue) { throw 'La version mineure est trop grande.' }
        $minor++; $patch = 0
    }
    'patch' {
        if ($patch -eq [uint64]::MaxValue) { throw 'La version de correctif est trop grande.' }
        $patch++
    }
}
$next = "$major.$minor.$patch"
$replacement = $current.Value -replace '"[^"]+"', "`"$next`""
$updatedPackage = $package.Value.Substring(0, $current.Index) + $replacement +
    $package.Value.Substring($current.Index + $current.Length)
$updatedManifest = $manifest.Substring(0, $package.Index) + $updatedPackage +
    $manifest.Substring($package.Index + $package.Length)
[System.IO.File]::WriteAllText($manifestPath, $updatedManifest, [System.Text.UTF8Encoding]::new($false))

& cargo check
if ($LASTEXITCODE -ne 0) {
    throw 'La mise à jour de Cargo.lock a échoué.'
}

Write-Output $next
