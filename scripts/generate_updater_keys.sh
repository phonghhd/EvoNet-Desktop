#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# EvoNet Desktop — Tauri v2 Signed Auto-Updater Keypair Provisioner
# ==============================================================================
# Generates a Minisign Ed25519 signing keypair OUTSIDE the git repository
# (`~/.evonet-signing/evonet-desktop.key`, chmod 600), embeds ONLY the verify-only
# public key into `src-tauri/tauri.updater.conf.json`, and prints the exact
# GitHub Actions Secrets required for commercial signed releases.
#
# Usage:
#   bash scripts/generate_updater_keys.sh
#   bash scripts/generate_updater_keys.sh --force                  # Interactive passphrase prompt (recommended)
#   EVONET_KEY_PASS=... bash scripts/generate_updater_keys.sh --force --password "$EVONET_KEY_PASS"
# ==============================================================================

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
KEY_DIR="${EVONET_SIGNING_DIR:-$HOME/.evonet-signing}"
PRIV_KEY="${KEY_DIR}/evonet-desktop.key"
PUB_KEY="${PRIV_KEY}.pub"
UPDATER_CONF="${ROOT_DIR}/src-tauri/tauri.updater.conf.json"

PASS=""
FORCE=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --force|-f)
      FORCE=1
      shift
      ;;
    --password|-p)
      PASS="${2:-}"
      shift 2
      ;;
    *)
      shift
      ;;
  esac
done

mkdir -p "${KEY_DIR}"
chmod 700 "${KEY_DIR}"

if [[ "${FORCE}" -eq 1 ]]; then
  rm -f "${PRIV_KEY}" "${PUB_KEY}"
fi

if [[ -f "${PRIV_KEY}" && -f "${PUB_KEY}" ]]; then
  echo "[*] Existing Tauri signing keypair found at ${PRIV_KEY} (reusing safely; pass --force to regenerate)."
else
  echo "[*] Generating new Tauri v2 Minisign Ed25519 keypair in ${KEY_DIR}..."
  if [[ -n "${PASS}" ]]; then
    (cd "${ROOT_DIR}" && npx --no-install tauri signer generate -w "${PRIV_KEY}" -p "${PASS}" --ci)
  else
    (cd "${ROOT_DIR}" && npx --no-install tauri signer generate -w "${PRIV_KEY}" --ci)
  fi
  chmod 600 "${PRIV_KEY}"
  chmod 644 "${PUB_KEY}"
fi

PUB_CONTENT="$(tr -d '\r\n' < "${PUB_KEY}")"
if [[ -z "${PUB_CONTENT}" ]]; then
  echo "[!] Failed to read generated public key from ${PUB_KEY}" >&2
  exit 1
fi

python3 - "${UPDATER_CONF}" "${PUB_CONTENT}" <<'PY'
import json, pathlib, sys
conf_path = pathlib.Path(sys.argv[1])
pubkey = sys.argv[2]
data = json.loads(conf_path.read_text(encoding="utf-8"))
data.setdefault("bundle", {})["createUpdaterArtifacts"] = True
upd = data.setdefault("plugins", {}).setdefault("updater", {})
upd["pubkey"] = pubkey
upd.setdefault("endpoints", [
    "https://evonet-studio-portal.founder-27e.workers.dev/api/desktop/update/{{target}}/{{current_version}}"
])
conf_path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
print(f"[*] Embedded verify-only public key into {conf_path}")
PY

echo ""
echo "=============================================================================="
echo " ✅ Tauri v2 Signed Auto-Updater Keypair Ready!"
echo "=============================================================================="
echo " Private Key (KEEP SECRET — NEVER COMMIT TO GIT): ${PRIV_KEY}"
echo " Public Key  (embedded in tauri.updater.conf.json): ${PUB_KEY}"
echo ""
echo " Next Step — Add these Secrets in GitHub Repo (phonghhd/evonet-desktop):"
echo "   Settings -> Secrets and variables -> Actions -> Secrets:"
echo "   1) TAURI_SIGNING_PRIVATE_KEY          = contents of ${PRIV_KEY}"
echo "   2) TAURI_SIGNING_PRIVATE_KEY_PASSWORD = your passphrase (empty if --ci)"
echo ""
echo " Optional OS Code Signing Secrets (eliminates Windows SmartScreen & macOS Gatekeeper):"
echo "   macOS   : APPLE_CERTIFICATE (base64 .p12), APPLE_CERTIFICATE_PASSWORD,"
echo "             APPLE_SIGNING_IDENTITY, APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID"
echo "   Windows : WINDOWS_CERTIFICATE (base64 .pfx), WINDOWS_CERTIFICATE_PASSWORD"
echo "=============================================================================="
