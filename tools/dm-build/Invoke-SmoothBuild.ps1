#requires -Version 7.2
[CmdletBinding()]
param(
    [string]$Image = 'smooth-toolchain:rust-1.100-mingw-20261228',
    [string]$Task = ('pulse-editor-release-' + (Get-Date -Format 'yyyyMMdd-HHmmss')),
    [string]$EvidenceRoot = 'D:\dm-hub\temp\smooth\editor-20261228'
)
$ErrorActionPreference = 'Stop'
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
if ($repo -ne 'D:\dm-hub\apps\smooth') { throw 'Checkout canônico inesperado.' }
if (![IO.Path]::IsPathFullyQualified($EvidenceRoot)) { throw 'Use uma pasta de evidências absoluta.' }
$evidence = [IO.Path]::GetFullPath($EvidenceRoot)
if (!$evidence.StartsWith('D:\dm-hub\temp\smooth\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Evidências fora dos temporários do projeto.'
}
if ($Task -cnotmatch '^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,119}$' -or
    $Task.EndsWith('.') -or $Task -match '^(aux|prn|nul|con|com\d|lpt\d)(\.|$)') {
    throw 'Identificação de tarefa inválida.'
}
$ancestor = [IO.DirectoryInfo]::new($evidence)
while ($ancestor) {
    if ($ancestor.Exists -and ($ancestor.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Pasta de evidências redirecionada.'
    }
    $ancestor = $ancestor.Parent
}
$recordDirectory = Join-Path $evidence $Task
if (Test-Path -LiteralPath $recordDirectory) { throw 'Recibo dessa tarefa já existe; use outro nome.' }
if ((Get-PSDrive D).Free -lt 22GB) {
    throw 'Build requer 2 GiB de margem além da reserva de 20 GiB em D:.'
}
$cache = 'D:\dm-hub\temp\smooth\build-20261228\cache'
New-Item -ItemType Directory -Path $cache -Force | Out-Null
New-Item -ItemType Directory -Path $recordDirectory -Force | Out-Null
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
    -Purpose windows-dmpulse-local-fork -Lifecycle ephemeral -RunArgs $argsList
$job | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $recordDirectory 'job.json') -Encoding utf8
foreach ($name in @('manifest.json', 'receipt.json', 'stdout.log', 'stderr.log', 'container.id')) {
    $path = Join-Path $job.Directory $name
    if (Test-Path -LiteralPath $path) { Copy-Item -LiteralPath $path -Destination (Join-Path $recordDirectory $name) }
}
if (!$job.Verified -or $job.ExitCode -ne 0) {
    $job | ConvertTo-Json -Depth 5
    throw "Build ou conciliação falhou. Preserve $($job.Directory)."
}
if (!(Test-Path -LiteralPath (Join-Path $job.Directory 'artifacts\dmpulse.exe'))) {
    throw 'Recibo sem executável gerado.'
}
$job
