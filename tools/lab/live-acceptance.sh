#!/usr/bin/env bash
# Live acceptance lab for file transfer v3: relay container, host on a Windows VM, headless Chrome viewer.
# Everything site-specific comes from the environment (nothing is committed):
#   BP_LAB_DOCKER_SSH   ssh name of the Docker host (a checkout of this repo lives in ~/bp-acceptance/src there)
#   BP_LAB_VM_SSH       ssh name of the Windows VM (OpenSSH, key auth, a snapshot taken before use)
#   BP_LAB_PKG_DIR      folder holding the CI package artifact (bubbleplay-windows-package) already unpacked on the VM
#   BP_LAB_OUT          scratch folder for results; BP_LAB_PLAYWRIGHT = folder with playwright-core installed
# Steps: relay-up | tunnels | host | run [tests...] | down. With no argument it runs all of them in order.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
ssh_bin="${BP_LAB_SSH:-ssh}"
port="${BP_LAB_PORT:-18480}"
: "${BP_LAB_DOCKER_SSH:?}" "${BP_LAB_VM_SSH:?}" "${BP_LAB_OUT:?}"

relay_up() {
  # relay-rs image from the repo Dockerfile, a stub that approves the site gate, own port, host networking.
  "$ssh_bin" -o BatchMode=yes "$BP_LAB_DOCKER_SSH" "cd ~/bp-acceptance/src && docker build -q -t bp-relay-acceptance:local -f relay-rs/Dockerfile ."
  "$ssh_bin" -o BatchMode=yes "$BP_LAB_DOCKER_SSH" "docker rm -f bp-relay-acceptance bp-ntfy-stub-acceptance >/dev/null 2>&1 || true
    mkdir -p ~/bp-acceptance/data
    docker run -d --name bp-ntfy-stub-acceptance --network host -v ~/bp-acceptance/src/tools/lab/live:/stub:ro node:22-alpine node /stub/ntfy-approve-stub.mjs 19999
    echo 'write ~/bp-acceptance/data/relay.json (public_origin http://127.0.0.1:$port, listen 127.0.0.1:$port, ntfy url http://127.0.0.1:19999/ntfy, and ntfy_prefix_limit 200 + ntfy_publish_limit 400: every lab browser shares one address and the default allows two approvals per address), then:'
    docker run -d --name bp-relay-acceptance --network host -v ~/bp-acceptance/data:/data bp-relay-acceptance:local"
}
tunnels() {
  # The viewer (this PC) and the host (the VM) both reach the relay as 127.0.0.1:$port.
  "$ssh_bin" -o BatchMode=yes -fN -L "$port:127.0.0.1:$port" "$BP_LAB_DOCKER_SSH"
  "$ssh_bin" -o BatchMode=yes -fN -R "$port:127.0.0.1:$port" "$BP_LAB_VM_SSH"
}
host_start() {
  # prepare-host.ps1 seeds the trusted-device list; session1.ps1 starts run-host.ps1 in the interactive session.
  "$ssh_bin" -o BatchMode=yes "$BP_LAB_VM_SSH" "powershell -NoProfile -ExecutionPolicy Bypass -File C:\bp-lab\prepare-host.ps1"
  "$ssh_bin" -o BatchMode=yes "$BP_LAB_VM_SSH" "powershell -NoProfile -ExecutionPolicy Bypass -File C:\bp-lab\session1.ps1 -Script C:\bp-lab\run-host.ps1 -Name bp-lab-host"
}
run_tests() { (cd "$here/live" && node matrix.mjs "$@"); }
down() {
  "$ssh_bin" -o BatchMode=yes "$BP_LAB_DOCKER_SSH" "docker rm -f bp-relay-acceptance bp-ntfy-stub-acceptance"
  "$ssh_bin" -o BatchMode=yes "$BP_LAB_VM_SSH" "powershell -NoProfile -Command \"Stop-Process -Name bubbleplay-host -Force -ErrorAction SilentlyContinue; Unregister-ScheduledTask bp-lab-host -Confirm:\$false -ErrorAction SilentlyContinue\""
  echo "Kill the two ssh tunnels and revert the VM snapshot yourself."
}
step="${1:-all}"; shift || true
case "$step" in
  relay-up) relay_up ;; tunnels) tunnels ;; host) host_start ;; run) run_tests "$@" ;; down) down ;;
  all) relay_up; tunnels; host_start; run_tests; down ;;
  *) echo "usage: $0 relay-up|tunnels|host|run [tests]|down|all" >&2; exit 2 ;;
esac
