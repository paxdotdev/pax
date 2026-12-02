$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$here = $PSScriptRoot
$recipe = Get-Content "$here\development.json" -Raw | ConvertFrom-Json
$inputs = Get-Content "$here\inputs.json" -Raw | ConvertFrom-Json
Copy-Item "$here\inputs.json" C:\Windows\Temp\pax-lab-inputs.json
Copy-Item "$here\buildtools.vsconfig" C:\Windows\Temp\pax-buildtools.vsconfig
& "$here\setup-windows.ps1" -VendorDevelopment

$root = 'C:\PaxGpuLab'
$env:CARGO_HOME = "$root\cargo"
$env:RUSTUP_HOME = "$root\rustup"
$nodeZip = "$here\node.zip"
Invoke-WebRequest -UseBasicParsing $recipe.windows.node_archive -OutFile $nodeZip
if ((Get-FileHash $nodeZip).Hash.ToLowerInvariant() -ne $recipe.windows.node_sha256) { throw 'Node archive hash mismatch' }
& tar.exe -xf $nodeZip -C $root
if ($LASTEXITCODE -ne 0) { throw 'Node extraction failed' }
$node = "$root\node-v$($recipe.node)-win-x64"
$machinePath = [Environment]::GetEnvironmentVariable('Path','Machine')
[Environment]::SetEnvironmentVariable('Path', "$node;$machinePath", 'Machine')
$env:PATH = "$node;$root\cargo\bin;C:\Program Files\Git\cmd;C:\Program Files\Git\bin;$env:PATH"
& rustup target add wasm32-unknown-unknown
if ($LASTEXITCODE -ne 0) { throw 'Wasm target installation failed' }
& rustup toolchain install $recipe.windows.splitter_build_rust --profile minimal
if ($LASTEXITCODE -ne 0) { throw 'Splitter toolchain installation failed' }
# Cargo needs the native x64 SDK and LLVM paths even in a noninteractive build.
$vars = & cmd.exe /d /s /c '"C:\BuildTools\Common7\Tools\VsDevCmd.bat" -arch=x64 -host_arch=x64 >nul && set'
if ($LASTEXITCODE -ne 0) { throw 'MSVC developer environment failed' }
foreach ($line in $vars) {
    $parts = $line -split '=', 2
    if ($parts.Length -eq 2 -and $parts[0]) { [Environment]::SetEnvironmentVariable($parts[0], $parts[1], 'Process') }
}
$env:LIBCLANG_PATH = 'C:\BuildTools\VC\Tools\Llvm\x64\bin'
$env:PATH = "$env:LIBCLANG_PATH;$env:PATH"
$env:CARGO_BUILD_JOBS = '2'
foreach ($tool in $recipe.windows.wasm_archives.PSObject.Properties) {
    $archive = "$here\$($tool.Name).tar.gz"
    Invoke-WebRequest -UseBasicParsing $tool.Value.url -OutFile $archive
    if ((Get-FileHash $archive).Hash.ToLowerInvariant() -ne $tool.Value.sha256) { throw "Archive checksum mismatch for $($tool.Name)" }
    & tar.exe -xf $archive -C $root
    if ($LASTEXITCODE -ne 0) { throw "Archive extraction failed for $($tool.Name)" }
    Copy-Item "$root\$($tool.Value.directory)\*.exe" "$root\cargo\bin"
}
& cargo "+$($recipe.windows.splitter_build_rust)" install --locked --version $recipe.cargo_tools.wasm_split_cli_support wasm_split_cli_support --features build-binary
if ($LASTEXITCODE -ne 0) { throw 'Splitter installation failed' }
& wasm-split-cli --help | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Splitter executable is unavailable' }
& rustc -Vv | Set-Content "$root\rust.txt"
& cargo install --list | Set-Content "$root\cargo-tools.txt"
& node -v | Set-Content "$root\node.txt"
$gpu = (& nvidia-smi --query-gpu=name,driver_version,driver_model.current --format=csv,noheader | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Cannot identify the Windows GPU' }
$adapter = $gpu | ConvertFrom-Csv -Header Name, Driver, Model
if ($adapter.Name -notlike '*T4*' -or $adapter.Driver.Trim() -ne $recipe.windows.driver -or $adapter.Model.Trim() -ne 'WDDM') {
    throw "Unexpected Windows graphics stack: $gpu"
}
$gpu | Set-Content "$root\gpu.txt"
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*' |
    Where-Object { $_.PSObject.Properties.Name -contains 'DisplayName' } |
    Select-Object DisplayName, DisplayVersion | ConvertTo-Json | Set-Content "$root\packages.json"
Copy-Item "$here\development.json" "$root\development.json"
Remove-Item -LiteralPath $nodeZip

Stop-Service dcvserver -ErrorAction Stop
$dcvIdentity = "$env:SystemRoot\System32\config\systemprofile\AppData\Local\NICE\dcv"
foreach ($filename in @('dcv.pem', 'dcv.key')) {
    $path = Join-Path $dcvIdentity $filename
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -ErrorAction Stop }
}
