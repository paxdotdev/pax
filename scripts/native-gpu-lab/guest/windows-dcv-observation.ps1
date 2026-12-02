param(
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9_-]{1,64}$')][string]$Session,
    [ValidateRange(1,14400)][int]$PublishSeconds
)
$ErrorActionPreference = 'Stop'
$directory = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Pax GPU Lab\DCV observations'
$path = Join-Path $directory "$Session.json"

if ($PSBoundParameters.ContainsKey('PublishSeconds')) {
    # The desktop user can read Program Files. Only the administrative observer writes here.
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $operator = New-Object Security.Principal.WindowsPrincipal($identity)
    if (!$operator.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Publish from an administrator session' }
    $dcv = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'NICE\DCV\Server\bin\dcv.exe'
    New-Item -ItemType Directory -Force $directory | Out-Null
    $temp = Join-Path $directory ([Guid]::NewGuid().ToString('N') + '.tmp')
    $until = [DateTime]::UtcNow.AddSeconds($PublishSeconds)
    # Only one publisher may own and remove a session's observation.
    $lock = [IO.FileStream]::new("$path.lock", [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::Write,
        [IO.FileShare]::None, 1, [IO.FileOptions]::DeleteOnClose)
    try {
        do {
            $lines = & $dcv describe-session $Session --json
            if ($LASTEXITCODE) { throw 'Could not inspect the requested DCV session' }
            $desktop = $lines -join "`n" | ConvertFrom-Json
            if ($desktop.id -cne $Session -or $desktop.type -ne 'console') { throw 'Unexpected DCV console' }
            $state = @{
                session = $desktop.id
                observedUtc = [DateTime]::UtcNow.ToString('o')
                windowsSession = $desktop.'win-session-id'
                connections = $desktop.'num-of-connections'
                owner = $desktop.owner
            }
            [IO.File]::WriteAllText($temp, ($state | ConvertTo-Json -Compress))
            if ([IO.File]::Exists($path)) { [IO.File]::Replace($temp, $path, [NullString]::Value) }
            else { [IO.File]::Move($temp, $path) }
            Start-Sleep -Seconds 2
        } while ([DateTime]::UtcNow -lt $until)
    } finally {
        Remove-Item -LiteralPath $temp,$path -Force -ErrorAction SilentlyContinue
        $lock.Dispose()
    }
    return
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$state = [IO.File]::ReadAllText($path) | ConvertFrom-Json
$age = [DateTime]::UtcNow - [DateTimeOffset]::Parse($state.observedUtc).UtcDateTime
$owner = if ($state.owner.Contains('\')) { $state.owner } else { "$env:COMPUTERNAME\$($state.owner)" }
$processSession = [Diagnostics.Process]::GetCurrentProcess().SessionId
if ($state.session -cne $Session -or $age.TotalSeconds -lt 0 -or $age.TotalSeconds -gt 10 -or
    $state.connections -lt 1 -or $processSession -eq 0 -or $state.windowsSession -ne $processSession -or
    $identity.Name -ine $owner) { throw 'Connect the DCV console as its owner and refresh the administrative observation' }
