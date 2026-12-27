#Requires -Version 7.0
# Stage a verified Windows desktop build. Keep one path for Chrome and taskbar pins.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
$source = Get-Item -LiteralPath $Executable
if ($source.PSIsContainer -or $source.Name -ne 'jarvis.exe' -or ($source.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Select the built jarvis.exe.'
}
$common = git -C $PSScriptRoot rev-parse --path-format=absolute --git-common-dir
if ($LASTEXITCODE -ne 0 -or !(Split-Path -IsAbsolute $common)) { throw 'Cannot locate the shared build directory.' }
$build = Join-Path (Split-Path -Parent $common) 'target'
$dir = Join-Path $build 'desktop-live'
$live = Join-Path $dir 'jarvis.exe'
$relay = Join-Path $dir 'jarvis.relay.exe'
foreach ($item in $build, $dir, $live, $relay) {
    if ((Test-Path -LiteralPath $item) -and ((Get-Item -LiteralPath $item -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Cannot update a linked desktop installation.'
    }
}
[void][IO.Directory]::CreateDirectory($dir)
$lock = [IO.File]::Open((Join-Path $dir 'stage.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
$next = Join-Path $dir ([IO.Path]::GetRandomFileName())
try {
    if (Get-Process -Name jarvis -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero -and $_.Path -eq $live }) {
        throw 'Quit the current J.A.R.V.I.S. window before updating. Keep Chrome open.'
    }
    $digest = (Get-FileHash -LiteralPath $source.FullName).Hash
    [IO.File]::Copy($source.FullName, $next)
    if ((Get-FileHash -LiteralPath $next).Hash -ne $digest) { throw 'Build changed during staging.' }
    for ($attempt = 1; $attempt -le 5; $attempt++) {
        try {
            [IO.File]::Move($next, $live, $true)
            break
        } catch [IO.IOException], [UnauthorizedAccessException] {
            if (!(Test-Path -LiteralPath $live -PathType Leaf)) { throw }
            # Give transient file locks a chance to clear before retiring an image.
            if ($attempt -lt 5) { Start-Sleep -Milliseconds 150; continue }
            # A running Chrome relay keeps its image mapped across GUI restarts.
            # Rust checks the original relay PID and creation time on reconnect.
            [IO.File]::Move($live, $relay, $true)
            try { [IO.File]::Move($next, $live) }
            catch {
                [IO.File]::Move($relay, $live)
                throw
            }
        }
    }
    if ((Get-FileHash -LiteralPath $live).Hash -ne $digest) { throw 'Installed image mismatch.' }
    Write-Output $live
} finally {
    if (Test-Path -LiteralPath $next -PathType Leaf) { Remove-Item -LiteralPath $next }
    $lock.Dispose()
}
