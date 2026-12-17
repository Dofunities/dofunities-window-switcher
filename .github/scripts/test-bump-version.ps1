$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'bump-version.ps1'
$root = Join-Path ([System.IO.Path]::GetTempPath()) "dofunities-version-$([guid]::NewGuid())"
$previousOffline = $env:CARGO_NET_OFFLINE

try {
    $env:CARGO_NET_OFFLINE = 'true'
    $cases = @(
        @{ Kind = 'patch'; Expected = '2.3.5' }
        @{ Kind = 'minor'; Expected = '2.4.0' }
        @{ Kind = 'major'; Expected = '3.0.0' }
    )
    foreach ($case in $cases) {
        $directory = Join-Path $root $case.Kind
        New-Item -ItemType Directory -Force (Join-Path $directory 'src') | Out-Null
        $manifest = "[package]`nname = `"version-fixture`"`nversion = `"2.3.4`"`nedition = `"2024`"`n`n[package.metadata.fixture]`nversion = `"9.0.0`"`n"
        [System.IO.File]::WriteAllText((Join-Path $directory 'Cargo.toml'), $manifest)
        [System.IO.File]::WriteAllText((Join-Path $directory 'src\main.rs'), 'fn main() {}')
        Push-Location $directory
        try {
            & cargo generate-lockfile --offline
            if ($LASTEXITCODE -ne 0) { throw 'Impossible de créer Cargo.lock.' }
            $actual = & $script -Kind $case.Kind
            if ($actual -cne $case.Expected) {
                throw "Version incorrecte : $actual au lieu de $($case.Expected)."
            }
            $updatedManifest = [System.IO.File]::ReadAllText((Join-Path $directory 'Cargo.toml'))
            if (-not $updatedManifest.Contains('version = "9.0.0"')) {
                throw 'Une autre version du manifeste a été modifiée.'
            }
            & cargo check --locked --offline --quiet
            if ($LASTEXITCODE -ne 0) { throw 'Cargo.lock ne correspond pas au manifeste.' }
            $lock = [System.IO.File]::ReadAllText((Join-Path $directory 'Cargo.lock'))
            if ($lock -notmatch "(?m)^version = `"$([regex]::Escape($case.Expected))`"\r?$") {
                throw 'Cargo.lock ne contient pas la nouvelle version.'
            }
        } finally {
            Pop-Location
        }
    }

    $directory = Join-Path $root 'invalid'
    New-Item -ItemType Directory -Force $directory | Out-Null
    $manifestPath = Join-Path $directory 'Cargo.toml'
    $manifest = "[package]`nversion = `"1.2.3-beta`"`n"
    [System.IO.File]::WriteAllText($manifestPath, $manifest)
    Push-Location $directory
    try {
        $rejected = $false
        try { & $script -Kind patch } catch { $rejected = $true }
        if (-not $rejected -or [System.IO.File]::ReadAllText($manifestPath) -cne $manifest) {
            throw 'La version non stable doit être rejetée sans modifier le manifeste.'
        }
    } finally {
        Pop-Location
    }
} finally {
    $env:CARGO_NET_OFFLINE = $previousOffline
    if (Test-Path -LiteralPath $root) {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
