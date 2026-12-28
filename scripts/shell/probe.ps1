param([string]$Mode, [string]$Shell, [string]$Built)
$ErrorActionPreference = 'Stop'
if ($Mode -eq 'build') {
    # The compiler of Windows PowerShell gives up in a folder with letters that the system's code page does not have. So this runs outside
    # of the cases' folders, once for all probes.
    Add-Type -Path (Join-Path $PSScriptRoot 'probe.cs') -OutputAssembly $Built
    return
}
Add-Type -Path $Built

if ($Mode -eq 'cp949') {
    # Do not let Git Bash turn cmd's /c into a drive name. The API route case tests conversion separately.
    $env:MSYS2_ARG_CONV_EXCL = '*'
    @'
@echo off
chcp 949 >nul || exit /b 1
powershell.exe -NoProfile -NonInteractive -Command "[Console]::OutputEncoding = [Text.Encoding]::GetEncoding(949); [Console]::Write(([string][char]0xd55c + [char]0xae00))"
'@ | Set-Content -Encoding ASCII emit.cmd
    'cmd.exe /d /c emit.cmd' | Set-Content -Encoding ASCII -NoNewline probe.sh
    [Probe]::Bytes($Shell)
} else {
    # Use a native pid, not an MSYS pid. Keep both ancestors waiting until the measurement is over.
    @'
const fs = require('node:fs');
if (process.argv[2] === 'sleep') {
  fs.writeFileSync('pid.tmp', String(process.pid));
  fs.renameSync('pid.tmp', 'ready');
  setTimeout(() => {}, 15000);
} else {
  require('node:child_process').spawn(process.execPath, ['child.cjs', 'sleep'], {stdio: 'inherit'});
}
'@ | Set-Content -Encoding ASCII child.cjs
    $script = @'
trap 'echo INT >> traps; exit 73' INT
trap 'echo TERM >> traps; exit 73' TERM
trap 'echo EXIT >> traps' EXIT
node.exe child.cjs
exit $?
'@
    [IO.File]::WriteAllText((Join-Path $pwd 'probe.sh'), $script.Replace("`r`n", "`n") + "`n")
    [Probe]::End($Shell, $Mode)
}
