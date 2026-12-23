# Pilot / proof of concept on one Windows PC: AnooMark agent + printer (or the
# printer emulator) + Cloudflare Tunnel, so Dynamics 365 in the cloud can reach
# the agent over HTTPS. Prints a test label before handing over the D365 values.
#
#   powershell -ExecutionPolicy Bypass -File scripts\poc\start-poc.ps1 -PrinterAddress 192.168.1.50:9100
#   powershell -ExecutionPolicy Bypass -File scripts\poc\start-poc.ps1      # no printer: emulator
#
# On a PC without this repository (a pilot site), docs/poc/pilot.md has the one
# command that downloads this script and runs it on the latest release.
#
# Tunnel: create a Cloudflare Tunnel in the dashboard with a public hostname
# (for example poc.anoo.ai -> http://localhost:8080), then either pass
# -TunnelToken or save the token in %LOCALAPPDATA%\AnooMark\poc\tunnel-token.txt.
# Without a token the script starts a temporary trycloudflare.com URL instead.
param(
  [string] $PrinterAddress = "",   # 192.168.1.50:9100, or device:\\localhost\ZebraShare; empty = printer emulator
  [string] $PrinterName = "DOCK-01",
  [string] $Version = "",          # release, e.g. 0.3.0; empty = local build in a checkout, else the latest release
  [string] $BinDir = "",           # folder with anoomark.exe + anoomark-agent.exe from a local build (our own testing only)
  [string] $TunnelToken = "",
  [string] $PublicUrl = "",        # named tunnel hostname to check, e.g. https://poc.anoo.ai
  [int]    $Port = 8080,
  [switch] $NoTunnel,              # local test only: no tunnel, stop after the test label
  [switch] $Detach                 # leave agent + tunnel running after the script exits
)
$ErrorActionPreference = "Stop"
$home_ = Join-Path $env:LOCALAPPDATA "AnooMark\poc"
New-Item -ItemType Directory -Force -Path $home_, "$home_\spool" | Out-Null

# 1. Binaries: -BinDir, a local build in a checkout, else a release checked against SHA256SUMS.
# Releases before $MinRelease lack the safeguards a plant PC needs (backup before a
# new version runs, template restore, release requirements: docs/backup-restore.md,
# docs/releasing.md), so they are refused.
$MinRelease = [version]"0.3.0"
if ($BinDir) {
  if (-not (Test-Path "$BinDir\anoomark-agent.exe") -or -not (Test-Path "$BinDir\anoomark.exe")) {
    throw "-BinDir $BinDir must hold anoomark.exe and anoomark-agent.exe (cargo build --release -p anoomark-cli -p anoomark-agent)"
  }
  $bin = (Resolve-Path $BinDir).Path
  Write-Warning "Using local binaries from $bin. This is a test build, not a release: do not use it at a customer site."
} elseif (-not $Version -and -not (Test-Path "Cargo.toml")) {
  $Version = (Invoke-RestMethod -UseBasicParsing "https://api.github.com/repos/anoo-ai/anoomark/releases/latest").tag_name.TrimStart("v")
  Write-Host "Latest release: v$Version"
}
if (-not $BinDir -and $Version) {
  $parsed = $null
  if (-not [version]::TryParse(($Version -replace '-.*$', ''), [ref]$parsed)) { throw "Not a release version: $Version" }
  if ($parsed -lt $MinRelease) {
    throw ("v$Version predates the pilot safeguards (automatic backups and template restore). " +
      "Pilot installs need v$MinRelease or later, which is not out yet. For our own testing, build main and pass -BinDir.")
  }
}
if ($BinDir) {
  # binaries chosen above
} elseif ($Version) {
  $name = "anoomark-$Version-x86_64-pc-windows-msvc"
  $dir  = Join-Path $home_ $name
  $zip  = "$dir.zip"
  if (-not (Get-ChildItem -Recurse -Filter anoomark-agent.exe -Path $dir -ErrorAction SilentlyContinue)) {
    $base = "https://github.com/anoo-ai/anoomark/releases/download/v$Version"
    Invoke-WebRequest -UseBasicParsing "$base/$name.zip" -OutFile $zip
    Invoke-WebRequest -UseBasicParsing "$base/SHA256SUMS" -OutFile "$dir.SHA256SUMS"
    $line = Get-Content "$dir.SHA256SUMS" | Where-Object { $_ -match "^[0-9a-fA-F]{64}\s+\*?$([regex]::Escape("$name.zip"))\s*$" } | Select-Object -First 1
    if (-not $line) { throw "No checksum for $name.zip in SHA256SUMS" }
    if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne ($line -split '\s+')[0].ToUpperInvariant()) {
      Remove-Item $zip
      throw "Checksum mismatch for $name.zip: not installing it"
    }
    Expand-Archive $zip -DestinationPath $dir -Force
  }
  $bin = (Get-ChildItem -Recurse -Filter anoomark-agent.exe -Path $dir | Select-Object -First 1).DirectoryName
} else {
  cargo build -q --release -p anoomark-cli -p anoomark-agent
  $bin = (Resolve-Path "target\release").Path
}

# 2. Secret (kept on this PC only; paste it into the D365 external service instance)
$secretFile = Join-Path $home_ "secret.txt"
if (-not (Test-Path $secretFile)) {
  $bytes = New-Object byte[] 32
  [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
  [Convert]::ToBase64String($bytes).TrimEnd('=').Replace('+','-').Replace('/','_') | Set-Content -NoNewline $secretFile
}
$env:ANOOMARK_SECRET = (Get-Content $secretFile -Raw).Trim()

# 3. No printer given: the printer emulator stands in and saves each label as .zpl + .svg.
$emu = $null
if (-not $PrinterAddress) {
  $PrinterAddress = "127.0.0.1:19100"
  New-Item -ItemType Directory -Force -Path "$home_\printed" | Out-Null
  $emu = Start-Process -PassThru -NoNewWindow "$bin\anoomark.exe" -ArgumentList "emulate","--listen",$PrinterAddress,"--out","$home_\printed" `
    -RedirectStandardOutput "$home_\emulator.out.log" -RedirectStandardError "$home_\emulator.log"
  Write-Host "No printer given: printer emulator on $PrinterAddress, labels saved in $home_\printed"
}
$stopIds = { @($agent.Id) + @($tunnel | ForEach-Object Id) + @($emu | ForEach-Object Id) }

# 4. Agent config: loopback only, the tunnel is the one way in.
$templates = if (Test-Path "examples\templates") { (Resolve-Path "examples\templates").Path -replace '\\','/' } else { "" }
@"
listen = "127.0.0.1:$Port"
spool_dir = "$(($home_ -replace '\\','/'))/spool"
$(if ($templates) { "templates_dir = `"$templates`"" })
auth_secret_env = "ANOOMARK_SECRET"
max_attempts = 0

[[printers]]
name = "$PrinterName"
address = '$PrinterAddress'
dpi = 203
"@ | Set-Content "$home_\agent.toml"

$agent = Start-Process -PassThru -NoNewWindow "$bin\anoomark-agent.exe" -ArgumentList "-c","$home_\agent.toml" `
  -RedirectStandardOutput "$home_\agent.out.log" -RedirectStandardError "$home_\agent.log"
Start-Sleep -Seconds 2
Invoke-RestMethod "http://127.0.0.1:$Port/healthz" | Out-Null
Write-Host "Agent running (pid $($agent.Id)), log: $home_\agent.log"

# 5. Test label, sent exactly as D365's external label service sends it.
$tunnel = $null
$runId = "PILOT-" + (Get-Date -Format "yyyyMMdd-HHmmss")
$layout = Join-Path $home_ "test-label.zpl"
@'
^XA
^CI28
^PW812^LL406
^FO40,30^A0N,50,50^FDAnooMark pilot test^FS
^FO40,100^A0N,32,32^FDPrinter: $PrinterName$^FS
^FO40,145^A0N,32,32^FDRun: $RunId$^FS
^FO40,200^BY3^BCN,120,Y,N,N^FD$RunId$^FS
^XZ
'@ | Set-Content -NoNewline $layout
$before = @(Get-ChildItem "$home_\printed" -Filter *.zpl -ErrorAction SilentlyContinue).Count
& "$bin\anoomark.exe" d365 simulate --url "http://127.0.0.1:$Port/v1/connectors/d365/print" --printer $PrinterName `
  --layout $layout --field "PrinterName=$PrinterName" --field "RunId=$runId" | Out-Null
if ($LASTEXITCODE -ne 0) { Stop-Process -Id (& $stopIds) -ErrorAction SilentlyContinue; throw "The agent refused the test label; see $home_\agent.log" }
if ($emu) {
  $printed = $false
  for ($i = 0; $i -lt 10 -and -not $printed; $i++) {
    Start-Sleep -Seconds 1
    $printed = @(Get-ChildItem "$home_\printed" -Filter *.zpl).Count -gt $before
  }
  if (-not $printed) { Stop-Process -Id (& $stopIds) -ErrorAction SilentlyContinue; throw "The test label did not reach the emulator; see $home_\agent.log" }
  Write-Host "Test label $runId printed to the emulator: $home_\printed"
} else {
  Write-Host "Test label $runId sent: check that it came out of the printer."
}
if ($NoTunnel) {
  Write-Host "Local test passed. Rerun without -NoTunnel to connect Dynamics 365."
  Stop-Process -Id (& $stopIds) -ErrorAction SilentlyContinue
  exit 0
}

# 6. Tunnel
if (-not (Get-Command cloudflared -ErrorAction SilentlyContinue)) {
  winget install --id Cloudflare.cloudflared -e --accept-source-agreements --accept-package-agreements
  $env:Path += ";${env:ProgramFiles(x86)}\cloudflared;$env:ProgramFiles\cloudflared"
}
$tokenFile = Join-Path $home_ "tunnel-token.txt"
if (-not $TunnelToken -and (Test-Path $tokenFile)) { $TunnelToken = (Get-Content $tokenFile -Raw).Trim() }
# Never read ~/.cloudflared/config.yml (it may belong to another tunnel or
# account on this PC, and quick tunnels refuse to work when it exists).
$emptyConfig = Join-Path $home_ "empty-cloudflared.yml"
if (-not (Test-Path $emptyConfig)) { New-Item -ItemType File -Path $emptyConfig | Out-Null }
if ($TunnelToken) {
  # Token goes in the environment, not on the command line, so it stays out of
  # process listings and logs.
  $env:TUNNEL_TOKEN = $TunnelToken
  $tunnelArgs = @("tunnel", "--no-autoupdate", "--config", $emptyConfig, "run")
  Write-Host "Starting the named tunnel; the public URL is the hostname set on the tunnel (e.g. https://poc.anoo.ai)."
} else {
  $tunnelArgs = @("tunnel", "--no-autoupdate", "--config", $emptyConfig, "--url", "http://127.0.0.1:$Port")
  Write-Host "No tunnel token: starting a temporary trycloudflare.com URL (no uptime guarantee; use a named tunnel for demos)."
}
$tunnel = Start-Process -PassThru -NoNewWindow cloudflared -ArgumentList $tunnelArgs -RedirectStandardError "$home_\tunnel.log"
Remove-Item Env:TUNNEL_TOKEN -ErrorAction SilentlyContinue

# Check the public URL really reaches the agent before saying it works.
if (-not $TunnelToken) {
  $publicUrl = $null
  for ($i = 0; $i -lt 30 -and -not $publicUrl; $i++) {
    Start-Sleep -Seconds 2
    $m = Select-String -Path "$home_\tunnel.log" -Pattern 'https://[a-z0-9-]+\.trycloudflare\.com' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($m) { $publicUrl = $m.Matches[0].Value }
  }
} elseif (-not $PublicUrl) {
  Write-Host "Named tunnel: pass -PublicUrl https://<your hostname> to check it, or open <hostname>/healthz."
} else {
  $publicUrl = $PublicUrl.TrimEnd("/")
}
if ($publicUrl) {
  $ok = $false
  for ($i = 0; $i -lt 30 -and -not $ok; $i++) {
    Start-Sleep -Seconds 2
    try { $ok = ((Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 "$publicUrl/healthz").Content -eq "ok") } catch { }
  }
  if ($ok) { Write-Host "Public URL works: $publicUrl" }
  else { Write-Warning "Tunnel URL $publicUrl is not reachable after 60 s. Try Clear-DnsClientCache (Windows caches failed lookups). Quick tunnels sometimes never get DNS; use a named tunnel (-TunnelToken)." }
}

Write-Host ""
Write-Host "D365 External service instance:"
Write-Host "  Base URL              = the tunnel's https URL"
Write-Host "  Authentication secret = contents of $secretFile"
Write-Host "  Printer name          = $PrinterName"
Write-Host "Smoke test from any machine:  ANOOMARK_SECRET=<secret> bash scripts/poc/smoke-test.sh https://<tunnel url> $PrinterName"
if ($Detach) {
  Write-Host "Left running. Stop with:  Stop-Process -Id $((& $stopIds) -join ',')"
  exit 0
}
Write-Host "Press Ctrl+C to stop (or rerun with -Detach to keep it running)."
try { Wait-Process -Id $agent.Id } finally { Stop-Process -Id (& $stopIds) -ErrorAction SilentlyContinue }
