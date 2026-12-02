param(
    [Parameter(Mandatory)][ValidateSet('Build', 'Interactive')][string]$Phase,
    [Parameter(Mandatory)][string]$SessionDirectory,
    [string]$DcvSession,
    [switch]$UseDcvObservation
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$checkout = (Resolve-Path (& git rev-parse --show-toplevel)).Path
if ($LASTEXITCODE -ne 0) { throw 'Start in the staged task checkout' }
Set-Location -LiteralPath $checkout
$session = [IO.Path]::GetFullPath($SessionDirectory).TrimEnd('\')
if ($session -eq $checkout -or $session.StartsWith("$checkout\", [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Keep evidence and native packages outside the checkout'
}
$evidence = Join-Path $session 'evidence'
$packages = Join-Path $session 'packages'
$project = Join-Path $checkout 'examples\fixtures\native-desktop-smoke'
$probes = Join-Path $checkout 'tests\src\native-platform-probes\windows'
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $checkout 'target' }
$cli = Join-Path $env:CARGO_TARGET_DIR 'debug\pax-cli.exe'
$exe = 'native-desktop-smoke.exe'
$marker = 'PAX_LAB_EDIT_OBSERVED'

function Invoke-Step([string]$Name, [string]$Program, [string[]]$Arguments) {
    $start = [DateTime]::UtcNow
    $ErrorActionPreference = 'Continue'
    & $Program @Arguments *> "$evidence\$Name.log"
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    @{started=$start.ToString('o'); elapsedSeconds=([DateTime]::UtcNow-$start).TotalSeconds; exitCode=$code} |
        ConvertTo-Json | Set-Content "$evidence\$Name.json"
    if ($code -ne 0) { throw "$Name failed ($code), see the task evidence" }
}

if ($Phase -eq 'Build') {
    if ((Test-Path $evidence) -or (Test-Path $packages)) { throw 'Use an unused session directory' }
    & git diff --quiet
    if ($LASTEXITCODE -ne 0) { throw 'Preserve unstaged task edits before the Rust probe' }
    New-Item -ItemType Directory -Path $evidence,$packages | Out-Null
    & git rev-parse HEAD | Set-Content "$evidence\base.txt"
    & git write-tree | Set-Content "$evidence\tree.txt"
    if (-not (Test-Path Cargo.lock)) { Invoke-Step lock cargo @('generate-lockfile') }
    Copy-Item Cargo.lock "$evidence\workspace-Cargo.lock"
    Invoke-Step cli-build cargo @('build','-p','pax-cli','--locked')
    $build = @('build','--libdev','--path',$project,'--target','windows')
    Invoke-Step native-build $cli $build
    $output = Join-Path $project '.pax\build\debug\windows'
    Copy-Item -LiteralPath $output -Destination "$packages\baseline" -Recurse
    if (Test-Path "$project\Cargo.lock") { Copy-Item "$project\Cargo.lock" "$evidence\fixture-Cargo.lock" }

    $main = Join-Path $project 'src\main.rs'
    $original = [IO.File]::ReadAllBytes($main)
    $text = [Text.Encoding]::UTF8.GetString($original)
    $needle = '    let options = pax_kit::host::InitOptions'
    if ([regex]::Matches($text,[regex]::Escape($needle)).Count -ne 1) { throw 'Unexpected fixture initializer' }
    try {
        $edit = '    eprintln!("' + $marker + '");' + [Environment]::NewLine + $needle
        [IO.File]::WriteAllText($main,$text.Replace($needle,$edit),(New-Object Text.UTF8Encoding($false)))
        Invoke-Step rust-rebuild $cli $build
        Copy-Item -LiteralPath $output -Destination "$packages\edited" -Recurse
    } finally { [IO.File]::WriteAllBytes($main,$original) }
    $hashes = @{}
    foreach ($name in 'baseline','edited') { $hashes[$name]=(Get-FileHash "$packages\$name\$exe").Hash }
    if ($hashes.baseline -eq $hashes.edited) { throw 'The Rust edit produced the same executable' }
    $hashes | ConvertTo-Json | Set-Content "$evidence\packages.json"
    Invoke-Step build-uia powershell.exe @('-NoProfile','-File',"$probes\build-uia.ps1")
    return
}

if (-not $DcvSession -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    throw 'Supply the task DCV session and use its connected interactive desktop'
}
$dcv = Join-Path $env:ProgramFiles 'NICE\DCV\Server\bin\dcv.exe'
function Confirm-Desktop {
    if ($UseDcvObservation) {
        & "$PSScriptRoot\windows-dcv-observation.ps1" -Session $DcvSession
        return
    }
    $description = & $dcv describe-session $DcvSession --json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect the task DCV session' }
    $desktop = ($description -join "`n") | ConvertFrom-Json
    if ($desktop.id -ne $DcvSession -or $desktop.type -ne 'console' -or $desktop.'num-of-connections' -lt 1) {
        throw 'Connect the task DCV client before running interactive checks'
    }
}
Confirm-Desktop
$hashes = Get-Content "$evidence\packages.json" -Raw | ConvertFrom-Json
# A disconnected desktop can be retried against the same immutable packages.
$evidence = Join-Path $evidence ('desktop-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $evidence | Out-Null
Invoke-Step inventory node @('scripts/native-gpu-lab/guest/dev-inventory.cjs')
foreach ($name in 'baseline','edited') {
    Confirm-Desktop
    $path = "$packages\$name\$exe"
    if ((Get-FileHash $path).Hash -ne $hashes.$name) { throw "Package changed: $name" }
    Invoke-Step "input-$name" powershell.exe @('-NoProfile','-File',"$probes\check-native-app.ps1",
        '-Executable',$path,'-NativeUiaExecutable',"$probes\out\x64\uia\native-uia.exe",'-OutputDirectory',"$evidence\input-$name")
    $log = @(Get-ChildItem "$evidence\input-$name" -Recurse -Filter app.stderr.log)
    if ($log.Count -ne 1) { throw 'Expected one native application log' }
    $observed = @(Get-Content $log[0].FullName) -contains $marker
    if ($observed -ne ($name -eq 'edited')) { throw "Incorrect Rust execution marker: $name" }
    if ($name -eq 'baseline') {
        Confirm-Desktop
        Invoke-Step reload powershell.exe @('-NoProfile','-File',"$probes\check-native-reload.ps1",
            '-Cli',$cli,'-Project',$project,'-OutputDirectory',"$evidence\reload")
    }
}
