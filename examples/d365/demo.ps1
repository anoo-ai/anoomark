# End-to-end D365 demo on Windows with no ERP and no printer.
# Run from the repository root:  powershell -ExecutionPolicy Bypass -File examples\d365\demo.ps1
$ErrorActionPreference = "Stop"

cargo build -q --release -p anoomark-cli -p anoomark-agent
$bin  = "target\release"
$work = Join-Path $env:TEMP ("anoomark-demo-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
$env:ANOOMARK_SECRET = "demo-secret"

$emu = Start-Process -PassThru -NoNewWindow "$bin\anoomark.exe" `
  -ArgumentList "emulate","--listen","127.0.0.1:19100","--out","$work\printed" `
  -RedirectStandardError "$work\printer.log"
(Get-Content examples\agent.toml) `
  -replace '127.0.0.1:9100','127.0.0.1:19100' `
  -replace '127.0.0.1:8080','127.0.0.1:18080' `
  -replace '^spool_dir = "spool"', ('spool_dir = "' + ($work -replace '\\','/') + '/spool"') |
  Set-Content "$work\agent.toml"
$agent = Start-Process -PassThru -NoNewWindow "$bin\anoomark-agent.exe" `
  -ArgumentList "-c","$work\agent.toml" -RedirectStandardOutput "$work\agent.out.log" -RedirectStandardError "$work\agent.log"

try {
  Start-Sleep -Seconds 2
  $url = "http://127.0.0.1:18080/v1/connectors/d365/print"
  Write-Host "== ZPL layout"
  & "$bin\anoomark.exe" d365 simulate --url $url --printer DOCK-01 `
    --layout examples\d365\license-plate.zpl `
    --field LicensePlateId=LP-000123 --field ItemId=HB-M8-40 --field Qty=500 --field WarehouseId=WH-24
  Write-Host "== Variables layout"
  & "$bin\anoomark.exe" d365 simulate --url $url --printer DOCK-01 `
    --layout examples\d365\license-plate.variables.json `
    --field "ItemName=Hex Bolt M8 x 40" --field ItemId=HB-M8-40 --field GTIN=09506000134352 `
    --field LicensePlateId=LP-000124 --field BatchId=B77
  Start-Sleep -Seconds 1
  Write-Host "== Printed labels in $work\printed"
  Get-ChildItem "$work\printed" | Select-Object -ExpandProperty Name
  Invoke-Item (Get-ChildItem "$work\printed\*.svg" | Select-Object -First 1).FullName
} finally {
  Stop-Process -Id $emu.Id, $agent.Id -ErrorAction SilentlyContinue
}
