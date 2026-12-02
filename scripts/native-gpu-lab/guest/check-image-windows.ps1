$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = 'C:\PaxGpuLab'
$recipe = Get-Content "$root\development.json" -Raw | ConvertFrom-Json
$gpu = ((& nvidia-smi --query-gpu=name,driver_version --format=csv,noheader | Out-String).Trim() -split ', *')
if ($gpu.Count -ne 2 -or $gpu[0] -notlike '*T4*' -or $gpu[1] -ne $recipe.windows.driver) { throw 'Unexpected GPU or driver' }
$winlogon = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
if ($winlogon.PSObject.Properties['AutoAdminLogon'] -and $winlogon.AutoAdminLogon -eq '1') { throw 'Automatic login is enabled' }
if (Test-Path C:\PaxCandidate) { throw 'Builder staging is still present' }
if (@(Get-ChildItem Cert:\LocalMachine\My | Where-Object Subject -eq 'CN=pax-packer').Count -or
    @(Get-NetFirewallRule | Where-Object DisplayName -eq 'Pax Packer WinRM TLS').Count -or
    @(Get-ScheduledTask | Where-Object TaskName -eq 'PaxGpuLabRemoveBuilderAccess').Count) {
    throw 'Packer desktop access artifacts remain on the fresh instance'
}
$admins = @(Get-LocalUser | Where-Object { $_.SID.Value.EndsWith('-500') })
if ($admins.Count -ne 1) { throw 'Cannot identify local machine SID' }
function Digest([byte[]]$bytes) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-','').ToLowerInvariant() }
    finally { $sha.Dispose() }
}
$machine = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Cryptography').MachineGuid
$dcv = "$env:ProgramFiles\NICE\DCV\Server\bin\dcv.exe"
$endpoints = (& $dcv list-endpoints -j | Out-String) | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'DCV endpoints unavailable' }
# Use the certificate reported by the running service for independent launch comparisons.
$env:CARGO_HOME = "$root\cargo"
$env:RUSTUP_HOME = "$root\rustup"
$env:PATH = [Environment]::GetEnvironmentVariable('Path','Machine')
$tools = @{}
foreach ($name in @('rustc','cargo','node','wasm-pack','wasm-bindgen')) {
    $tools[$name] = (& $name --version | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { throw "Cannot run $name" }
}
& wasm-split-cli --help | Out-Null
if ($LASTEXITCODE -ne 0 -or !$tools.rustc.StartsWith("rustc $($recipe.rust) ") -or $tools.node -ne "v$($recipe.node)") {
    throw 'Fresh guest toolchain differs from the image recipe'
}
@{gpu=$gpu[0];driver=$gpu[1];tools=$tools;endpoints=$endpoints;machine=(Digest ([Text.Encoding]::UTF8.GetBytes($machine)));
  machine_sid=(Digest ([Text.Encoding]::UTF8.GetBytes($admins[0].SID.AccountDomainSid.Value)));
  builder_staging_absent=$true;builder_access_absent=$true;automatic_login_disabled=$true} | ConvertTo-Json -Depth 8 -Compress
