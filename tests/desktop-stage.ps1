#Requires -Version 7.0
# All paths, source images and shell links live inside the disposable repository.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('jarvis-switch-' + [guid]::NewGuid())
$repo = Join-Path $root 'test repo'
$work = Join-Path $root 'work tree'
try {
    git init -q $repo
    if ($LASTEXITCODE) { throw 'Fixture init failed' }
    git -C $repo worktree add -q --orphan -b alternate $work
    if ($LASTEXITCODE) { throw 'Fixture worktree failed' }
    [void][IO.Directory]::CreateDirectory("$work\desktop")
    Copy-Item -LiteralPath "$PSScriptRoot\..\desktop\stage-windows.ps1" -Destination "$work\desktop"
    $stage="$work\desktop\stage-windows.ps1"
    $live="$repo\target\desktop-live\jarvis.exe"
    $a="$repo\jarvis.exe"
    $b="$work\jarvis.exe"
    [IO.File]::WriteAllText($a,'A')
    [IO.File]::WriteAllText($b,'B')
    foreach ($source in $a,$b,$a) {
        $installed = & $stage -Executable $source
        if ([IO.Path]::GetFullPath($installed) -ne $live -or [IO.File]::ReadAllText($live) -ne [IO.File]::ReadAllText($source)) {
            throw 'Unstable path or wrong build'
        }
    }
    $bHash=(Get-FileHash -LiteralPath $b).Hash
    $lnk = & $stage -Executable $b -SaveShortcut 'B test'
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
    if (!$link.Arguments.Contains($bHash) -or !$link.Arguments.Contains($b) -or !$link.Arguments.Contains('-Launch')) {
        throw 'Shortcut lacks the pinned launch arguments'
    }
    [IO.File]::WriteAllText($b,'replaced')
    $rejected=$false
    try { & $stage -Executable $b -ExpectedHash $bHash } catch { $rejected=$_.Exception.Message -like '*changed*' }
    if (!$rejected -or [IO.File]::ReadAllText($live) -ne 'A') {throw 'Changed build accepted or installation altered'}
    $lock=[IO.File]::Open("$repo\target\desktop-live\stage.lock",'Open','ReadWrite','None')
    try {
        $blocked=$false
        try { & $stage -Executable $b } catch { $blocked=$true }
        if (!$blocked -or [IO.File]::ReadAllText($live) -ne 'A') {throw 'Concurrent staging was not blocked'}
    } finally { $lock.Dispose() }
    'PASS: linked worktree, A/B/A, shortcut, stale digest and contention'
} finally {
    if ((Split-Path -Parent $root) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        (Split-Path -Leaf $root) -match '^jarvis-switch-[0-9a-f-]{36}$' -and (Test-Path -LiteralPath $root)) {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
