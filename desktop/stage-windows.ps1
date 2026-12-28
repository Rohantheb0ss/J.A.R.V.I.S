#Requires -Version 7.0
# Stage a verified Windows desktop build. Keep one path for Chrome and taskbar pins.
[CmdletBinding(DefaultParameterSetName='Stage')]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(ParameterSetName='Shortcut', Mandatory)]
    [ValidatePattern('^[A-Za-z0-9][A-Za-z0-9 _-]{0,39}$')][string]$SaveShortcut,
    [Parameter(ParameterSetName='Stage')][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedHash,
    [Parameter(ParameterSetName='Stage')][switch]$Launch
)
$ErrorActionPreference = 'Stop'

# Shortcut launches have no terminal for errors. Never fall back to the last installed build.
trap {
    if ($Launch -and $ExpectedHash) {
        [void](New-Object -ComObject WScript.Shell).Popup($_.Exception.Message, 0, 'J.A.R.V.I.S. build switch', 48)
        exit 1
    }
    break
}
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
$digest = (Get-FileHash -LiteralPath $source.FullName).Hash
if ($ExpectedHash -and $ExpectedHash -ne $digest) {
    throw 'The selected build changed. Verify the rebuild and refresh its shortcut before switching.'
}
if ($SaveShortcut) {
    if ($source.FullName -eq $live) { throw 'Select a separate build, not the shared launch slot.' }
    $path = Join-Path $dir "JARVIS - $SaveShortcut.lnk"
    if ((Test-Path -LiteralPath $path) -and ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Cannot update a linked shortcut.'
    }
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($path)
    $pwsh = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\pwsh.exe'
    $link.TargetPath = if (Test-Path -LiteralPath $pwsh) { $pwsh } else { Join-Path $PSHOME 'pwsh.exe' }
    $link.Arguments = '-NoProfile -NonInteractive -WindowStyle Hidden -File "{0}" -Executable "{1}" -ExpectedHash {2} -Launch' -f $PSCommandPath, $source.FullName, $digest
    $link.WorkingDirectory = $dir
    $link.IconLocation = $source.FullName + ',0'
    $link.Description = "Open J.A.R.V.I.S. $SaveShortcut from the shared Chrome installation"
    $link.Save()
    return $path
}
$lock = [IO.File]::Open((Join-Path $dir 'stage.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
$next = Join-Path $dir ([IO.Path]::GetRandomFileName())
try {
    if (Get-Process -Name jarvis -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero -and ($Launch -or $_.Path -eq $live) }) {
        throw 'Quit the current J.A.R.V.I.S. window before updating. Keep Chrome open.'
    }
    if (!(Test-Path -LiteralPath $live) -or (Get-FileHash -LiteralPath $live).Hash -ne $digest) {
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
    }
    if ((Get-FileHash -LiteralPath $live).Hash -ne $digest) { throw 'Installed image mismatch.' }
    if ($Launch) {
        $help = & $live gui --help | Out-String
        if ($LASTEXITCODE -ne 0 -or $help -notmatch 'Usage: .* gui') { throw 'The selected build has no desktop interface.' }
        # Explicit owner preview options only. No new gates from future binaries are enabled implicitly.
        $supported = [regex]::Matches($help, '--allow-[a-z-]+').Value
        $options = @('--allow-system-details','--allow-folder-metadata','--allow-ui-inspection',
            '--allow-window-vision','--allow-ui-control','--allow-google','--allow-google-writes',
            '--allow-web','--allow-productivity') | Where-Object { $_ -in $supported }
        $app = Start-Process -FilePath $live -WorkingDirectory $dir -ArgumentList (@('gui') + $options) -WindowStyle Normal -PassThru
        # Hold the staging lock across startup so simultaneous clicks cannot replace the launching image.
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            Start-Sleep -Milliseconds 100
            $app.Refresh()
            if ($app.HasExited) { throw 'J.A.R.V.I.S. stopped during startup.' }
        } while ($app.MainWindowHandle -eq [IntPtr]::Zero -and $timer.Elapsed.TotalSeconds -lt 15)
        if ($app.MainWindowHandle -eq [IntPtr]::Zero) { throw 'Startup is taking longer than expected. Check the app before switching again.' }
    }
    Write-Output $live
} finally {
    if (Test-Path -LiteralPath $next -PathType Leaf) { Remove-Item -LiteralPath $next }
    $lock.Dispose()
}
