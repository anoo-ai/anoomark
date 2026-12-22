#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (c) 2026 ANOO Intelligence, LLC
#
# Install or upgrade the AnooMark edge agent on Linux (x86_64, arm64,
# Raspberry Pi) as a systemd service. See docs/install.md.
# First draft by Gemini 3.8 Flash (agy); reviewed by the maintainer.
set -euo pipefail

usage() {
    echo "Usage: $0 [--version vX.Y.Z] [--archive path.tar.gz --sums path/SHA256SUMS] [--prefix /opt/anoomark] [--no-start] [--wait seconds]" >&2
    exit 1
}

if [ "$(id -u)" -ne 0 ]; then
    echo "Error: This script must be run as root." >&2
    exit 1
fi

prefix="/opt/anoomark"
version=""
archive_path=""
sums_path=""
no_start=0
# The first start of a new version backs up the data, which takes time.
wait_secs=120

while [ $# -gt 0 ]; do
    case "$1" in
        --version)
            version="$2"
            shift 2
            ;;
        --archive)
            archive_path="$2"
            shift 2
            ;;
        --sums)
            sums_path="$2"
            shift 2
            ;;
        --prefix)
            prefix="$2"
            shift 2
            ;;
        --wait)
            wait_secs="$2"
            shift 2
            ;;
        --no-start)
            no_start=1
            shift
            ;;
        -h|--help)
            usage
            ;;
        *)
            echo "Error: Unknown option $1" >&2
            usage
            ;;
    esac
done

# Old versions are deleted from the prefix, so it must be AnooMark's own folder.
case "$prefix" in
    */anoomark|*/anoomark-*) ;;
    *)
        echo "Error: --prefix must be a folder of its own named anoomark (e.g. /opt/anoomark), not $prefix" >&2
        exit 1
        ;;
esac

cat <<'EOF'
AnooMark is free software under the GNU AGPL v3 and comes with ABSOLUTELY
NO WARRANTY, to the extent permitted by law. You do not have to accept the
license to install or run it. It is pre-release software: before you rely on
it, print test labels on your own printers and keep a way to print without it.
  License:  https://github.com/anoo-ai/anoomark/blob/main/LICENSE
  Safe use: https://github.com/anoo-ai/anoomark/blob/main/docs/safe-use.md

EOF

# Secrets and the config are created readable by root only, then opened up.
umask 077

if [ -n "$archive_path" ] && [ -z "$sums_path" ]; then
    echo "Error: --sums is required when --archive is specified." >&2
    exit 1
fi

arch=$(uname -m)
case "$arch" in
    x86_64)
        target="x86_64-unknown-linux-musl"
        ;;
    aarch64|arm64)
        target="aarch64-unknown-linux-musl"
        ;;
    armv7l|armv6l)
        target="armv7-unknown-linux-musleabihf"
        ;;
    *)
        echo "Error: Unsupported architecture: $arch" >&2
        exit 1
        ;;
esac

download() {
    url="$1"
    dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL -o "$dest" "$url"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$dest" "$url"
    else
        echo "Error: Neither curl nor wget found." >&2
        exit 1
    fi
}

tmp_dir=$(mktemp -d)
trap 'rm -rf "$tmp_dir"' EXIT

if [ -n "$archive_path" ]; then
    archive_file="$archive_path"
    sums_file="$sums_path"
    if [ -z "$version" ]; then
        archive_name=$(basename "$archive_file")
        version=$(echo "$archive_name" | sed -E 's/^anoomark-([0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.]+)?)-.*/\1/')
        if [ "$version" = "$archive_name" ]; then
            version="custom"
        fi
    fi
    version="${version#v}"
    tag="v${version}"
elif [ -n "$version" ]; then
    version="${version#v}"
    tag="v${version}"
    asset="anoomark-${version}-${target}.tar.gz"
    archive_file="${tmp_dir}/${asset}"
    sums_file="${tmp_dir}/SHA256SUMS"
    download "https://github.com/anoo-ai/anoomark/releases/download/${tag}/${asset}" "$archive_file"
    download "https://github.com/anoo-ai/anoomark/releases/download/${tag}/SHA256SUMS" "$sums_file"
else
    api_url="https://api.github.com/repos/anoo-ai/anoomark/releases/latest"
    if command -v curl >/dev/null 2>&1; then
        json=$(curl -fsSL -H "Accept: application/vnd.github.v3+json" "$api_url")
    elif command -v wget >/dev/null 2>&1; then
        json=$(wget -qO- --header="Accept: application/vnd.github.v3+json" "$api_url")
    else
        echo "Error: Neither curl nor wget found." >&2
        exit 1
    fi
    tag=$(echo "$json" | grep -m1 '"tag_name":' | sed -E 's/.*"tag_name":[[:space:]]*"([^"]+)".*/\1/')
    if [ -z "$tag" ]; then
        echo "Error: Failed to determine latest release tag from GitHub API." >&2
        exit 1
    fi
    version="${tag#v}"
    asset="anoomark-${version}-${target}.tar.gz"
    archive_file="${tmp_dir}/${asset}"
    sums_file="${tmp_dir}/SHA256SUMS"
    download "https://github.com/anoo-ai/anoomark/releases/download/${tag}/${asset}" "$archive_file"
    download "https://github.com/anoo-ai/anoomark/releases/download/${tag}/SHA256SUMS" "$sums_file"
fi

asset_filename=$(basename "$archive_file")
expected_sum=$(grep -E "[[:space:]]\*?${asset_filename}\$" "$sums_file" | awk '{print $1}' || true)
if [ -z "$expected_sum" ]; then
    echo "Error: Checksum for ${asset_filename} not found in ${sums_file}." >&2
    exit 1
fi

actual_sum=$(sha256sum "$archive_file" | awk '{print $1}')
if [ "$expected_sum" != "$actual_sum" ]; then
    echo "Error: SHA256 mismatch for ${asset_filename}! Expected: ${expected_sum}, got: ${actual_sum}" >&2
    exit 1
fi

if ! id -u anoomark >/dev/null 2>&1; then
    useradd --system --no-create-home --shell /usr/sbin/nologin anoomark 2>/dev/null || \
    useradd --system --no-create-home --shell /sbin/nologin anoomark 2>/dev/null || \
    useradd -r -s /bin/false anoomark
fi

mkdir -p "${tmp_dir}/extract"
tar -xzf "$archive_file" -C "${tmp_dir}/extract"

extracted_folder="${tmp_dir}/extract/anoomark-${version}-${target}"
if [ ! -d "$extracted_folder" ]; then
    extracted_folder=$(find "${tmp_dir}/extract" -mindepth 1 -maxdepth 1 -type d | head -n 1)
fi

version_dir="${prefix}/${version}"
mkdir -p "$version_dir"
chmod 0755 "$prefix" "$version_dir"
cp "${extracted_folder}/anoomark" "${extracted_folder}/anoomark-agent" "${version_dir}/"
chmod 0755 "${version_dir}/anoomark" "${version_dir}/anoomark-agent"
for doc in LICENSE NOTICE; do
    if [ -f "${extracted_folder}/${doc}" ]; then
        cp "${extracted_folder}/${doc}" "${version_dir}/"
        chmod 0644 "${version_dir}/${doc}"
    fi
done

mkdir -p /etc/anoomark
chgrp anoomark /etc/anoomark
chmod 0750 /etc/anoomark
mkdir -p /var/lib/anoomark
chown anoomark:anoomark /var/lib/anoomark
chmod 0750 /var/lib/anoomark

if [ ! -f /etc/anoomark/secret.txt ]; then
    head -c 32 /dev/urandom | base64 | tr -d '\r\n' > /etc/anoomark/secret.txt
    echo "" >> /etc/anoomark/secret.txt
    chown root:anoomark /etc/anoomark/secret.txt
    chmod 0640 /etc/anoomark/secret.txt
fi

if [ ! -f /etc/anoomark/agent.toml ]; then
    site_name=$(uname -n)
    cat <<EOF > /etc/anoomark/agent.toml
site = "${site_name}"
listen = "127.0.0.1:8080"
spool_dir = "/var/lib/anoomark/spool"
template_store = "/var/lib/anoomark/template-store"
audit_file = "/var/lib/anoomark/audit.jsonl"
backup_dir = "/var/lib/anoomark/backups"
auth_secret_file = "/etc/anoomark/secret.txt"

# Example printer configuration:
# [[printers]]
# name = "DOCK-01"
# address = "192.168.1.50:9100"    # or "device:/dev/usb/lp0" for USB
# dpi = 203
EOF
    chown root:anoomark /etc/anoomark/agent.toml
    chmod 0640 /etc/anoomark/agent.toml
fi

cat << EOF > /etc/systemd/system/anoomark-agent.service
[Unit]
Description=AnooMark Edge Agent
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=anoomark
Group=anoomark
SupplementaryGroups=lp
WorkingDirectory=/var/lib/anoomark
ExecStart=${prefix}/current/anoomark-agent --config /etc/anoomark/agent.toml
Restart=on-failure
RestartSec=5

# Hardening
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
ReadWritePaths=/var/lib/anoomark
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
LockPersonality=yes

[Install]
WantedBy=multi-user.target
EOF

chmod 0644 /etc/systemd/system/anoomark-agent.service
systemctl daemon-reload

listen_addr="127.0.0.1:8080"
if [ -f /etc/anoomark/agent.toml ]; then
    parsed_listen=$(grep -E '^[[:space:]]*listen[[:space:]]*=' /etc/anoomark/agent.toml | sed -E 's/^[[:space:]]*listen[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/')
    if [ -n "$parsed_listen" ]; then
        listen_addr="$parsed_listen"
    fi
fi

prev_target=""
if [ -e "${prefix}/current" ] || [ -L "${prefix}/current" ]; then
    prev_target=$(readlink "${prefix}/current" || true)
    ln -sfn "$version_dir" "${prefix}/current"

    if [ "$no_start" -eq 0 ]; then
        systemctl restart anoomark-agent

        healthy=0
        for _ in $(seq 1 "$wait_secs"); do
            if command -v curl >/dev/null 2>&1; then
                code=$(curl -s -o /dev/null -w '%{http_code}' "http://${listen_addr}/healthz" || true)
            else
                code=$(wget -S -qO /dev/null "http://${listen_addr}/healthz" 2>&1 | awk '/HTTP//{c=$2} END{print c}' || true)
            fi
            if [ "$code" = "200" ] || [ "$code" = "503" ]; then
                healthy=1
                break
            fi
            sleep 1
        done

        if [ "$healthy" -eq 0 ]; then
            echo "Error: Health check failed on upgrade. Rolling back to ${prev_target}..." >&2
            if [ -n "$prev_target" ]; then
                ln -sfn "$prev_target" "${prefix}/current"
                systemctl restart anoomark-agent || true
            fi
            echo "Upgrade was rolled back." >&2
            exit 1
        fi
    fi
else
    ln -sfn "$version_dir" "${prefix}/current"
    systemctl enable anoomark-agent
    if [ "$no_start" -eq 0 ]; then
        systemctl start anoomark-agent
    fi
fi

# Keep the version in use and the one before it (for rollback); remove others.
keep_current=$(readlink -f "${prefix}/current" || true)
keep_previous=$(readlink -f "${prev_target:-}" 2>/dev/null || true)
while IFS= read -r dir; do
    # Only version folders (0.1.0, 0.2.0-rc1, custom) are ever removed.
    case "$(basename "$dir")" in
        [0-9]*.[0-9]*.[0-9]*|custom) ;;
        *) continue ;;
    esac
    d=$(readlink -f "$dir")
    if [ "$d" != "$keep_current" ] && [ "$d" != "$keep_previous" ]; then
        rm -rf "$dir"
    fi
done < <(find "${prefix}" -mindepth 1 -maxdepth 1 -type d ! -name current)

echo ""
echo "AnooMark Agent version ${version} installed successfully."
echo "Configuration file: /etc/anoomark/agent.toml"
echo "To view live logs: journalctl -u anoomark-agent -f"
echo "Backups (one before each new version runs): /var/lib/anoomark/backups. Copy them to another machine."
echo "Next step: Configure printers in /etc/anoomark/agent.toml and run: systemctl restart anoomark-agent"
