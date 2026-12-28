#requires -Version 7.2
[CmdletBinding()]
param(
    [string]$Image = 'smooth-toolchain:rust-1.100-mingw-20261228',
    [string]$Task = ('windows-release-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
)
$ErrorActionPreference = 'Stop'
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
if ($repo -ne 'D:\dm-hub\apps\smooth') { throw 'Checkout canônico inesperado.' }
if ((Get-PSDrive D).Free -lt 22GB) {
    throw 'Build requer 2 GiB de margem além da reserva de 20 GiB em D:.'
}
$cache = 'D:\dm-hub\temp\smooth\build-20261228\cache'
New-Item -ItemType Directory -Path $cache -Force | Out-Null
$argsList = @(
    'run', '--network', 'none', '--read-only', '--cap-drop', 'ALL',
    '--security-opt', 'no-new-privileges', '--cpus', '4', '--memory', '10g',
    '--pids-limit', '512', '--workdir', '/src',
    '--mount', "type=bind,source=$repo,target=/src,readonly",
    '--mount', "type=bind,source=$cache,target=/build-cache",
    $Image, 'sh', '/src/tools/dm-build/build.sh'
)
$job = & 'D:\dm-hub\tools\execution\Invoke-DmDockerJob.ps1' `
    -Project smooth -Agent smooth-build -Task $Task `
    -Purpose windows-release-local-fork -Lifecycle ephemeral -RunArgs $argsList
if (!$job.Verified -or $job.ExitCode -ne 0) {
    $job | ConvertTo-Json -Depth 5
    throw "Build ou conciliação falhou. Preserve $($job.Directory)."
}
if (!(Test-Path -LiteralPath (Join-Path $job.Directory 'artifacts\smooth.exe'))) {
    throw 'Recibo sem executável gerado.'
}
$job
