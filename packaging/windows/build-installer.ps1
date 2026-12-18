$ErrorActionPreference = 'Stop'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Version Cargo invalide.' }
$makensis = "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
if (-not (Test-Path $makensis)) { throw "NSIS est introuvable : $makensis" }
& $makensis "/DVERSION=$version" "/DBINARY=$pwd\target\x86_64-pc-windows-msvc\release\dofunities.exe" "/DOUTPUT=$pwd\dofunities-windows-x86_64-setup.exe" packaging/windows/installer.nsi
if ($LASTEXITCODE -ne 0) { throw "La création de l'installateur a échoué." }
