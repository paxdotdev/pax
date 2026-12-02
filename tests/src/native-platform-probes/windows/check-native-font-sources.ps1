param(
    [Parameter(Mandatory)][ValidateSet('increment','native-font-sources')][string]$Fixture,
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$FontLock,
    [Parameter(Mandatory)][string]$FontMetricsExecutable,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$ControlExecutable
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ((Get-Process -Id $PID).SessionId -eq 0) { throw 'Run this probe from the signed-in desktop' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$FontMetricsExecutable = (Resolve-Path -LiteralPath $FontMetricsExecutable).Path
$package = Split-Path $Executable
if (!(Test-Path -LiteralPath (Join-Path $package 'pax-app.json'))) { throw 'Supply the relocated CLI distribution' }
function Get-OfflineRules([string]$Program) {
    $rules = @(Get-NetFirewallApplicationFilter -PolicyStore ActiveStore -Program $Program |
        Get-NetFirewallRule | Where-Object { $_.Direction -eq 'Outbound' -and $_.Action -eq 'Block' -and
            $_.Enabled -eq 'True' -and $_.Profile -eq 'Any' } | Where-Object {
            $address = $_ | Get-NetFirewallAddressFilter
            $ports = $_ | Get-NetFirewallPortFilter
            $interface = $_ | Get-NetFirewallInterfaceFilter
            $interfaceType = $_ | Get-NetFirewallInterfaceTypeFilter
            $service = $_ | Get-NetFirewallServiceFilter
            ($address.LocalAddress -join ',') -eq 'Any' -and ($address.RemoteAddress -join ',') -eq 'Any' -and
                $ports.Protocol -eq 'Any' -and ($ports.LocalPort -join ',') -eq 'Any' -and ($ports.RemotePort -join ',') -eq 'Any' -and
                ($interface.InterfaceAlias -join ',') -eq 'Any' -and ($interfaceType.InterfaceType -join ',') -eq 'Any' -and $service.Service -eq 'Any'
        })
    if (!$rules.Count -or @(Get-NetFirewallProfile -PolicyStore ActiveStore | Where-Object Enabled -ne 'True').Count) {
        throw 'The offline probe requires an enabled all-profile outbound block for this executable'
    }
    return @($rules.Name)
}
$cases = Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot '..\font-source-cases.json') -Raw | ConvertFrom-Json
$locked = Get-Content -LiteralPath $FontLock -Encoding UTF8 -Raw | ConvertFrom-Json
$output = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
function Measure-Package([string]$Program, [string]$Directory, [bool]$IsControl) {
    $rules = @(Get-OfflineRules $Program)
    $oldLog = $env:PAX_WINDOWS_HOST_LOG
    $env:PAX_WINDOWS_HOST_LOG = Join-Path $Directory 'host.log'
    $process = $null
    $observations = @()
    try {
        $process = Start-Process -FilePath $Program -WorkingDirectory $Directory -PassThru
        $handle = $process.Handle
        $until = [DateTime]::UtcNow.AddSeconds(90)
        do {
            Start-Sleep -Milliseconds 200
            $process.Refresh()
            if ($process.HasExited) { throw "Application exited before startup: $($process.ExitCode)" }
            $firstFrame = (Test-Path $env:PAX_WINDOWS_HOST_LOG) -and
                ([IO.File]::ReadAllText($env:PAX_WINDOWS_HOST_LOG).Contains('first_frame_published'))
        } until (($firstFrame -and $process.MainWindowHandle -ne [IntPtr]::Zero) -or [DateTime]::UtcNow -gt $until)
        if (!$firstFrame -or $process.MainWindowHandle -eq [IntPtr]::Zero) { throw 'Timed out before the first WinUI frame' }
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
        foreach ($sample in $cases.$Fixture) {
            $filter = New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::NameProperty, $sample.text)
            $labels = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $filter)
            if ($labels.Count -ne 1) { throw "Expected one label with the text $($sample.text)" }
            $id = $labels.Item(0).Current.AutomationId
            $faces = @($locked.sources | Where-Object { $_.source.family -ceq $sample.family } |
                ForEach-Object { $_.faces } | Where-Object {
                    $_.style -eq $sample.style -and $_.weight[0] -le $sample.weight -and $_.weight[1] -ge $sample.weight })
            if ($faces.Count -ne 1) { throw "Ambiguous locked face for $($sample.text)" }
            $face = $faces[0]
            $files = @(Get-ChildItem (Join-Path $package 'assets') -File -Recurse -Filter "$($face.sha256).$($face.format)")
            if ($files.Count -ne 1 -or (Get-FileHash $files[0].FullName).Hash -ine $face.sha256) { throw 'Bundled face hash mismatch' }
            $notice = Join-Path $files[0].DirectoryName "LICENSE-$($face.license_sha256).txt"
            if ((Get-FileHash $notice).Hash -ine $face.license_sha256) { throw 'Bundled license hash mismatch' }
            $stdout = Join-Path $Directory "face-$($sample.weight).jsonl"
            $stderr = Join-Path $Directory "face-$($sample.weight).stderr"
            $italic = if ($sample.style -eq 'italic') { '1' } else { '0' }
            $arguments = @($process.Id, $id, $files[0].FullName, $sample.family, $sample.size,
                $sample.weight, $italic, $sample.text, $sample.segment) | ForEach-Object { '"' + $_ + '"' }
            $helper = Start-Process $FontMetricsExecutable -ArgumentList $arguments -PassThru -NoNewWindow -RedirectStandardOutput $stdout -RedirectStandardError $stderr
            $helperHandle = $helper.Handle
            if (!$helper.WaitForExit(20000)) { $helper.Kill(); throw 'DirectWrite comparison timed out' }
            $rows = @(Get-Content -Encoding UTF8 $stdout | ForEach-Object { $_ | ConvertFrom-Json } |
                Where-Object { $_.PSObject.Properties.Name -contains 'stage' -and $_.stage -eq 'complete' })
            if ($helper.ExitCode -notin @(0,1) -or $rows.Count -ne 1) { throw 'DirectWrite measurement failed' }
            $metric = $rows[0]
            $relative = $files[0].FullName.Substring($package.Length + 1).Replace('\','/')
            $uri = 'ms-appx:///' + (($relative.Split('/') | ForEach-Object { [uri]::EscapeDataString($_) }) -join '/') + '#' + $sample.family
            if ($metric.reportedFontName -cne $uri -or $metric.systemFamilyPresent -or $metric.pid -ne $process.Id -or
                $metric.hwnd -ne $process.MainWindowHandle.ToInt64() -or $metric.fontFile -ine $files[0].FullName -or
                $metric.automationId -cne $id -or $metric.text -cne $sample.text -or $metric.family -cne $sample.family) {
                throw "Could not distinguish the packaged face from installed fallbacks for $($sample.text)"
            }
            if (!$IsControl -and (!$metric.allRangesMatchBundled -or (!$ControlExecutable -and !$metric.qualified))) {
                throw "Measured glyphs could not distinguish the bundled $($sample.family) face for $($sample.text)"
            }
            $observations += @{face = $face.sha256; notice = $face.license_sha256; metrics = $metric}
        }
        return @{ observations = $observations; outboundRules = $rules; exeSha256 = (Get-FileHash $Program).Hash }
    } finally {
        if ($process -and !$process.HasExited) {
            [void]$process.CloseMainWindow()
            if (!$process.WaitForExit(15000)) { $process.Kill() }
        }
        $env:PAX_WINDOWS_HOST_LOG = $oldLog
    }
}

$result = Measure-Package $Executable $output $false
$result.fixture = $Fixture
if ($ControlExecutable) {
    if ($Fixture -ne 'increment' -or $result.observations.Count -ne 1) { throw 'The single-file fallback control is for Increment' }
    $control = (Resolve-Path -LiteralPath $ControlExecutable).Path
    $controlRoot = Split-Path $control
    if ($controlRoot -ieq $package -or (Split-Path $control -Leaf) -ine (Split-Path $Executable -Leaf)) { throw 'Supply a separate cloned Increment package' }
    $sample = $result.observations[0].metrics
    $originalFiles = @(Get-ChildItem $package -File -Recurse)
    if (@(Get-ChildItem $controlRoot -File -Recurse).Count -ne $originalFiles.Count) { throw 'Control package file count differs' }
    $replacement = (Get-FileHash "$env:WINDIR\Fonts\segoeui.ttf").Hash
    if ($replacement -ieq $result.observations[0].face) { throw 'Control and authored font are identical' }
    foreach ($file in $originalFiles) {
        $copy = Join-Path $controlRoot $file.FullName.Substring($package.Length + 1)
        $expected = if ($file.FullName -ieq $sample.fontFile) { $replacement } else { (Get-FileHash $file.FullName).Hash }
        if ((Get-FileHash -LiteralPath $copy).Hash -ine $expected) { throw "Unexpected control asset: $copy" }
    }
    $controlDir = (New-Item -ItemType Directory (Join-Path $output 'control')).FullName
    $controlResult = Measure-Package $control $controlDir $true
    $fallback = $controlResult.observations[0].metrics
    # The same WinUI label names the same URI in both runs. Only its referenced file changed.
    # Require the control to reproduce Segoe UI geometry and to separate from the real package.
    if ($sample.dpi -ne $fallback.dpi -or $sample.text -cne $fallback.text -or
        $sample.reportedFontName -cne $fallback.reportedFontName -or
        [Math]::Abs($fallback.observedWidthDip - $fallback.segoeWidthDip) -gt $fallback.toleranceDip -or
        [Math]::Abs($sample.observedWidthDip - $fallback.observedWidthDip) -le 2 * $sample.toleranceDip) {
        throw 'Replacing the packaged Roboto file did not produce a distinct Segoe UI fallback'
    }
    $result.control = @{replacementSha256 = $replacement; observed = $controlResult}
}
$result | ConvertTo-Json -Depth 12 | Set-Content -Encoding UTF8 (Join-Path $output 'faces.json')
