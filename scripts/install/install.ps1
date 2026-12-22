# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (c) 2026 ANOO Intelligence, LLC
#
# Install or upgrade the AnooMark edge agent as a Windows service.
# See docs/install.md. First draft by Gemini 3.8 Flash (agy); reviewed by
# the maintainer.
#Requires -RunAsAdministrator
[CmdletBinding()]
param(
    [string]$Version,
    [string]$Archive,
    [string]$Sums,
    [string]$Root = "C:\ProgramData\AnooMark",
    [switch]$NoStart,
    # The first start of a new version backs up the data, which takes time.
    [int]$WaitSeconds = 120
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

Write-Host @"
AnooMark is free software under the GNU AGPL v3 and comes with ABSOLUTELY
NO WARRANTY, to the extent permitted by law. You do not have to accept the
license to install or run it. It is pre-release software: before you rely on
it, print test labels on your own printers and keep a way to print without it.
  License:  https://github.com/anoo-ai/anoomark/blob/main/LICENSE
  Safe use: https://github.com/anoo-ai/anoomark/blob/main/docs/safe-use.md

"@

[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$target = "x86_64-pc-windows-msvc"

if ($Archive) {
    if (-not $Sums) {
        throw "The -Sums parameter is required when -Archive is specified."
    }
    if (-not $Version) {
        $archiveName = [System.IO.Path]::GetFileName($Archive)
        if ($archiveName -match '^anoomark-([0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.]+)?)-') {
            $Version = $Matches[1]
        } else {
            $Version = "custom"
        }
    }
    $Version = $Version.TrimStart('v')
    $tag = "v$Version"
} elseif ($Version) {
    $Version = $Version.TrimStart('v')
    $tag = "v$Version"
} else {
    $apiUrl = "https://api.github.com/repos/anoo-ai/anoomark/releases/latest"
    $headers = @{ "User-Agent" = "AnooMark-Installer" }
    $response = Invoke-WebRequest -Uri $apiUrl -Headers $headers -UseBasicParsing
    $json = $response.Content | ConvertFrom-Json
    $tag = $json.tag_name
    $Version = $tag.TrimStart('v')
}

$assetName = "anoomark-$Version-$target.zip"
$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("anoomark-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tempDir -Force | Out-Null

try {
    if ($Archive) {
        $zipPath = (Resolve-Path -Path $Archive).Path
        $sumsFile = (Resolve-Path -Path $Sums).Path
    } else {
        $zipPath = Join-Path $tempDir $assetName
        $sumsFile = Join-Path $tempDir "SHA256SUMS"
        $downloadUrl = "https://github.com/anoo-ai/anoomark/releases/download/$tag/$assetName"
        $sumsUrl = "https://github.com/anoo-ai/anoomark/releases/download/$tag/SHA256SUMS"

        Write-Host "Downloading $assetName..."
        Invoke-WebRequest -Uri $downloadUrl -OutFile $zipPath -UseBasicParsing
        Invoke-WebRequest -Uri $sumsUrl -OutFile $sumsFile -UseBasicParsing
    }

    $sumsLines = Get-Content -Path $sumsFile
    $expectedHash = $null
    foreach ($line in $sumsLines) {
        if ($line -match '^([a-fA-F0-9]{64})\s+[*]?(.+)$') {
            $h = $Matches[1]
            $f = $Matches[2].Trim()
            if ($f -eq $assetName -or $f -eq [System.IO.Path]::GetFileName($zipPath)) {
                $expectedHash = $h
                break
            }
        }
    }

    if (-not $expectedHash) {
        throw "Checksum for $assetName not found in $sumsFile."
    }

    $actualHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash
    if ($actualHash.ToLowerInvariant() -ne $expectedHash.ToLowerInvariant()) {
        throw "SHA256 checksum mismatch for $assetName! Expected: $expectedHash, got: $actualHash"
    }

    $extractDir = Join-Path $tempDir "extracted"
    Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force

    $agentBin = Get-ChildItem -Path $extractDir -Filter "anoomark-agent.exe" -Recurse | Select-Object -First 1
    $cliBin = Get-ChildItem -Path $extractDir -Filter "anoomark.exe" -Recurse | Select-Object -First 1

    if (-not $agentBin -or -not $cliBin) {
        throw "Failed to find anoomark-agent.exe and anoomark.exe in the extracted archive."
    }

    New-Item -ItemType Directory -Path $Root -Force | Out-Null
    $versionDir = Join-Path $Root "versions\$Version"
    New-Item -ItemType Directory -Path $versionDir -Force | Out-Null

    Copy-Item -Path $agentBin.FullName -Destination $versionDir -Force
    Copy-Item -Path $cliBin.FullName -Destination $versionDir -Force
    foreach ($doc in 'LICENSE', 'NOTICE') {
        $docPath = Join-Path $agentBin.DirectoryName $doc
        if (Test-Path -Path $docPath) { Copy-Item -Path $docPath -Destination $versionDir -Force }
    }


    $configPath = Join-Path $Root "agent.toml"
    if (-not (Test-Path -Path $configPath)) {
        # Relative paths: the service resolves them next to agent.toml.
        $minimalToml = @"
site = "$($env:COMPUTERNAME)"
listen = "127.0.0.1:8080"
spool_dir = "spool"
template_store = "template-store"
audit_file = "audit.jsonl"
backup_dir = "backups"
auth_secret_file = "secret.txt"

# Add your printers, then: Restart-Service AnooMarkAgent
# [[printers]]
# name = "DOCK-01"
# address = "192.168.1.50:9100"
# dpi = 203
"@
        # UTF-8 without a byte order mark: Windows PowerShell 5.1 adds one otherwise.
        [System.IO.File]::WriteAllText($configPath, $minimalToml, (New-Object System.Text.UTF8Encoding $false))
    }

    # Well-known SIDs, so this works on Windows in any language:
    # S-1-5-18 SYSTEM, S-1-5-32-544 Administrators, S-1-5-19 LocalService.
    function Invoke-Icacls {
        & icacls @args | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "icacls $($args -join ' ') failed with exit code $LASTEXITCODE" }
    }
    # Only SYSTEM, Administrators and the service account may read the
    # secret and the config (webhook URLs and tokens live there).
    function Protect-File($path) {
        Invoke-Icacls $path /inheritance:r /grant:r '*S-1-5-18:F' '*S-1-5-32-544:F' '*S-1-5-19:R' /Q
    }

    Invoke-Icacls $Root /grant '*S-1-5-19:(OI)(CI)M' /Q
    Protect-File $configPath

    $secretPath = Join-Path $Root "secret.txt"
    if (-not (Test-Path -Path $secretPath)) {
        # Create it empty and locked down before the secret goes in.
        [System.IO.File]::WriteAllText($secretPath, '')
        Protect-File $secretPath
        $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
        $bytes = New-Object byte[] 32
        $rng.GetBytes($bytes)
        $secretBase64 = [Convert]::ToBase64String($bytes)
        [System.IO.File]::WriteAllText($secretPath, $secretBase64, [System.Text.Encoding]::ASCII)
    }
    Protect-File $secretPath

    $activeAgentExe = Join-Path $Root "anoomark-agent.exe"
    $activeCliExe = Join-Path $Root "anoomark.exe"
    $prevAgentExe = Join-Path $Root "anoomark-agent.exe.previous"

    $service = Get-Service -Name "AnooMarkAgent" -ErrorAction SilentlyContinue

    if ($service) {
        Write-Host "Upgrading existing AnooMarkAgent service..."
        if ($service.Status -eq 'Running') {
            Stop-Service -Name "AnooMarkAgent" -Force
        }

        if (Test-Path -Path $activeAgentExe) {
            Copy-Item -Path $activeAgentExe -Destination $prevAgentExe -Force
        }

        Copy-Item -Path (Join-Path $versionDir "anoomark-agent.exe") -Destination $activeAgentExe -Force
        Copy-Item -Path (Join-Path $versionDir "anoomark.exe") -Destination $activeCliExe -Force

        if (-not $NoStart) {
            # A new binary that cannot start is caught by the health check below.
            try {
                Start-Service -Name "AnooMarkAgent"
            } catch {
                Write-Warning "The service did not start: $($_.Exception.Message)"
            }

            $listen = "127.0.0.1:8080"
            if (Test-Path -Path $configPath) {
                foreach ($line in (Get-Content -Path $configPath)) {
                    if ($line -match '^\s*listen\s*=\s*"([^"]+)"') {
                        $listen = $Matches[1]
                        break
                    }
                }
            }

            # An agent listening on every interface is still reached locally:
            # Windows refuses connections to 0.0.0.0 and [::].
            if ($listen -match '^0\.0\.0\.0:(\d+)$') {
                $listen = "127.0.0.1:$($Matches[1])"
            } elseif ($listen -match '^\[::\]:(\d+)$') {
                $listen = "[::1]:$($Matches[1])"
            }
            $healthUrl = "http://$listen/healthz"
            $healthy = $false
            $sw = [System.Diagnostics.Stopwatch]::StartNew()

            while ($sw.Elapsed.TotalSeconds -lt $WaitSeconds) {
                try {
                    $resp = Invoke-WebRequest -Uri $healthUrl -UseBasicParsing -TimeoutSec 2
                    if ($resp.StatusCode -eq 200 -or $resp.StatusCode -eq 503) {
                        $healthy = $true
                        break
                    }
                } catch {
                    # 503 (a passive standby) also means the agent runs. Windows
                    # PowerShell throws WebException, PowerShell 7 an
                    # HttpResponseException; both carry Response.StatusCode.
                    $r = $_.Exception.PSObject.Properties['Response']
                    if ($r -and $r.Value) {
                        $status = [int]$r.Value.StatusCode
                        if ($status -eq 200 -or $status -eq 503) {
                            $healthy = $true
                            break
                        }
                    }
                }
                Start-Sleep -Seconds 1
            }

            if (-not $healthy) {
                Write-Warning "Health check failed after upgrade. Restoring previous binary..."
                if (Test-Path -Path $prevAgentExe) {
                    Stop-Service -Name "AnooMarkAgent" -Force -ErrorAction SilentlyContinue
                    Copy-Item -Path $prevAgentExe -Destination $activeAgentExe -Force
                    Start-Service -Name "AnooMarkAgent"
                }
                throw "upgrade rolled back"
            }
        }
    } else {
        Write-Host "Performing initial installation of AnooMarkAgent..."
        Copy-Item -Path (Join-Path $versionDir "anoomark-agent.exe") -Destination $activeAgentExe -Force
        Copy-Item -Path (Join-Path $versionDir "anoomark.exe") -Destination $activeCliExe -Force

        & $activeAgentExe service install --config $configPath
        if (-not $NoStart) {
            Start-Service -Name "AnooMarkAgent"
        }
    }

    $versionsBase = Join-Path $Root "versions"
    # Keep the two most recently installed versions.
    $versionDirs = @(Get-ChildItem -Path $versionsBase -Directory | Sort-Object -Property LastWriteTime)

    if ($versionDirs.Count -gt 2) {
        $toDelete = $versionDirs[0..($versionDirs.Count - 3)]
        foreach ($d in $toDelete) {
            Remove-Item -Path $d.FullName -Recurse -Force
        }
    }

    $logPath = Join-Path $Root "anoomark-agent.log"
    Write-Host ""
    Write-Host "AnooMark Agent version $Version installed successfully."
    Write-Host "Configuration file: $configPath"
    Write-Host "Log file: $logPath"
    Write-Host "Backups (one before each new version runs): $(Join-Path $Root 'backups'). Copy them to another machine."
    Write-Host "To restart the service: Restart-Service AnooMarkAgent"
} finally {
    if (Test-Path -Path $tempDir) {
        Remove-Item -Path $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
