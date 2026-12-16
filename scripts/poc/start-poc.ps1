# Live proof of concept on a Windows PC: AnooMark agent + real printer +
# Cloudflare Tunnel, so Dynamics 365 in the cloud can reach the agent over HTTPS.
#
#   powershell -ExecutionPolicy Bypass -File scripts\poc\start-poc.ps1 -PrinterAddress 192.168.1.50:9100
#
# Tunnel: create a Cloudflare Tunnel in the dashboard with a public hostname
# (for example poc.anoo.ai -> http://localhost:8080), then either pass
# -TunnelToken or save the token in %LOCALAPPDATA%\AnooMark\poc\tunnel-token.txt.
# Without a token the script starts a temporary trycloudflare.com URL instead.
param(
  [Parameter(Mandatory = $true)] [string] $PrinterAddress,  # 192.168.1.50:9100, or device:\\localhost\ZebraShare
  [string] $PrinterName = "DOCK-01",
  [string] $Version = "",          # release to download, e.g. 0.1.0; empty = use target\release from a local build
  [string] $TunnelToken = "",
  [int]    $Port = 8080
)
$ErrorActionPreference = "Stop"
$home_ = Join-Path $env:LOCALAPPDATA "AnooMark\poc"
New-Item -ItemType Directory -Force -Path $home_, "$home_\spool" | Out-Null

# 1. Binaries
if ($Version) {
  $name = "anoomark-$Version-x86_64-pc-windows-msvc"
  $zip  = Join-Path $home_ "$name.zip"
  if (-not (Test-Path "$home_\$name\anoomark-agent.exe")) {
    Invoke-WebRequest "https://github.com/anoo-ai/anoomark/releases/download/v$Version/$name.zip" -OutFile $zip
    Expand-Archive $zip -DestinationPath $home_ -Force
  }
  $bin = "$home_\$name"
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

# 3. Agent config: loopback only, the tunnel is the one way in.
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

# 4. Tunnel
if (-not (Get-Command cloudflared -ErrorAction SilentlyContinue)) {
  winget install --id Cloudflare.cloudflared -e --accept-source-agreements --accept-package-agreements
  $env:Path += ";${env:ProgramFiles(x86)}\cloudflared;$env:ProgramFiles\cloudflared"
}
$tokenFile = Join-Path $home_ "tunnel-token.txt"
if (-not $TunnelToken -and (Test-Path $tokenFile)) { $TunnelToken = (Get-Content $tokenFile -Raw).Trim() }
if ($TunnelToken) {
  $tunnelArgs = @("tunnel", "--no-autoupdate", "run", "--token", $TunnelToken)
  Write-Host "Starting the named tunnel; the public URL is the hostname set on the tunnel (e.g. https://poc.anoo.ai)."
} else {
  $tunnelArgs = @("tunnel", "--no-autoupdate", "--url", "http://127.0.0.1:$Port")
  Write-Host "No tunnel token: starting a temporary trycloudflare.com URL (look for it in $home_\tunnel.log)."
}
$tunnel = Start-Process -PassThru -NoNewWindow cloudflared -ArgumentList $tunnelArgs -RedirectStandardError "$home_\tunnel.log"

Write-Host ""
Write-Host "D365 External service instance:"
Write-Host "  Base URL              = the tunnel's https URL"
Write-Host "  Authentication secret = contents of $secretFile"
Write-Host "  Printer name          = $PrinterName"
Write-Host "Smoke test from any machine:  ANOOMARK_SECRET=<secret> bash scripts/poc/smoke-test.sh https://<tunnel url> $PrinterName"
Write-Host "Press Ctrl+C to stop."
try { Wait-Process -Id $agent.Id } finally { Stop-Process -Id $agent.Id, $tunnel.Id -ErrorAction SilentlyContinue }
