# PowerShell 7. Compare owned release binaries without calling a provider.
param([Parameter(Mandatory)][string[]]$Executable)
$ErrorActionPreference = 'Stop'
function Read-ProfileLine($Reader) {
    $line = $Reader.ReadLineAsync()
    if (!$line.Wait(5000) -or $null -eq $line.Result) { throw 'Assistant output unavailable' }
    $line.Result
}
foreach ($round in 0..10) {
    foreach ($offset in 0..($Executable.Count - 1)) {
        $index = ($round + $offset) % $Executable.Count
        $p = [Diagnostics.Process]::new()
        $p.StartInfo.FileName = (Resolve-Path -LiteralPath $Executable[$index]).Path
        $p.StartInfo.Arguments = 'assistant --private'
        $p.StartInfo.UseShellExecute = $false
        $p.StartInfo.RedirectStandardInput = $true
        $p.StartInfo.RedirectStandardOutput = $true
        $p.StartInfo.RedirectStandardError = $true
        $p.StartInfo.CreateNoWindow = $true
        $stdin = $null
        try {
            $timer = [Diagnostics.Stopwatch]::StartNew()
            [void]$p.Start()
            $stdin = $p.StandardInput
            if ((Read-ProfileLine $p.StandardOutput) -notlike 'J.A.R.V.I.S. Type a message*') { throw 'Unexpected greeting' }
            "binary=$index round=$round ready_ms=$($timer.ElapsedMilliseconds)"
            if ($round -eq 10) {
                foreach ($batch in 1..5) {
                    foreach ($i in 1..100) {
                        $stdin.WriteLine('/status')
                        $reply = Read-ProfileLine $p.StandardError
                        if ($reply -like 'Native ChatGPT:*') { $reply = Read-ProfileLine $p.StandardError }
                        if ($reply -notlike 'No task*') { throw 'Unexpected task state' }
                    }
                    $p.Refresh()
                    "binary=$index batch=$batch ws=$($p.WorkingSet64) private=$($p.PrivateMemorySize64) threads=$($p.Threads.Count) handles=$($p.HandleCount)"
                }
            }
            $stdin.WriteLine('/exit')
            if (!$p.WaitForExit(5000) -or $p.ExitCode) { throw 'Assistant shutdown failed' }
        } finally {
            if ($stdin) { $stdin.Close() }
            $p.Dispose()
        }
    }
}
