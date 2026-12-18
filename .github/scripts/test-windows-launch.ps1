$ErrorActionPreference = 'Stop'
$executable = (Resolve-Path 'target/x86_64-pc-windows-msvc/release/dofunities.exe').Path
$bytes = [System.IO.File]::ReadAllBytes($executable)
$peOffset = [BitConverter]::ToInt32($bytes, 0x3c)
$subsystem = [BitConverter]::ToUInt16($bytes, $peOffset + 24 + 68)
if ($subsystem -ne 2) { throw "L'exécutable n'utilise pas le sous-système graphique Windows." }

$start = [System.Diagnostics.ProcessStartInfo]::new()
$start.FileName = $executable
$start.Arguments = '--help'
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$process = [System.Diagnostics.Process]::Start($start)
$output = $process.StandardOutput.ReadToEnd()
$errorOutput = $process.StandardError.ReadToEnd()
$process.WaitForExit()
if ($process.ExitCode -ne 0 -or $output -notmatch 'Usage :') {
    throw "L'aide en ligne de commande a échoué : $errorOutput"
}
