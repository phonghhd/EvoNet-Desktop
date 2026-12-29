#!/usr/bin/env bash
# Provision a local RFC-5280 compliant Root CA + HTTPS TLS leaf certificate for the EvoNet Desktop
# Office Bridge (https://127.0.0.1:17425) so Microsoft Word & Outlook Office.js Add-ins can sideload cleanly.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: setup_local_https.sh [--data-root <DIR>] [--days <N>] [--force]

Generates:
  - <data_root>/certs/office-bridge-ca.crt (Local Root CA to trust in OS store)
  - <data_root>/certs/office-bridge.crt    (Leaf TLS cert, CA:FALSE, SAN IP:127.0.0.1,DNS:localhost)
  - <data_root>/certs/office-bridge.key    (Private key, mode 600)

Options:
  --data-root <DIR>   Override EvoNet Desktop data directory (default: OS data_local_dir/evonet-desktop)
  --days <N>          Leaf certificate validity in days (default: 825)
  --force             Overwrite existing certificates and private keys
  -h, --help          Show this help message
EOF
}

default_data_root() {
  if [[ -n "${EVONET_DATA_ROOT:-}" ]]; then
    printf '%s\n' "${EVONET_DATA_ROOT}"
    return
  fi
  case "$(uname -s)" in
    Darwin)
      printf '%s/Library/Application Support/evonet-desktop\n' "${HOME}"
      ;;
    MINGW*|MSYS*|CYGWIN*)
      if [[ -n "${LOCALAPPDATA:-}" ]]; then
        printf '%s/evonet-desktop\n' "${LOCALAPPDATA}"
      else
        printf '%s/evonet-desktop\n' "${HOME}"
      fi
      ;;
    *)
      printf '%s/evonet-desktop\n' "${XDG_DATA_HOME:-${HOME}/.local/share}"
      ;;
  esac
}

DATA_ROOT=""
DAYS="825"
FORCE="0"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --data-root)
      [[ $# -ge 2 ]] || { echo "Error: --data-root requires an argument" >&2; exit 1; }
      DATA_ROOT="$2"
      shift 2
      ;;
    --days)
      [[ $# -ge 2 ]] || { echo "Error: --days requires an argument" >&2; exit 1; }
      DAYS="$2"
      shift 2
      ;;
    --force)
      FORCE="1"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: Unknown option '$1'" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if ! command -v openssl >/dev/null 2>&1; then
  echo "Error: 'openssl' CLI is required to generate local HTTPS certificates." >&2
  exit 1
fi

if [[ -z "${DATA_ROOT}" ]]; then
  DATA_ROOT="$(default_data_root)"
fi

CERTS_DIR="${DATA_ROOT}/certs"
CA_CERT="${CERTS_DIR}/office-bridge-ca.crt"
CA_KEY="${CERTS_DIR}/office-bridge-ca.key"
CERT_FILE="${CERTS_DIR}/office-bridge.crt"
KEY_FILE="${CERTS_DIR}/office-bridge.key"

if [[ -f "${CERT_FILE}" && -f "${KEY_FILE}" && "${FORCE}" != "1" ]]; then
  echo "Certificate already exists at:"
  echo "  Cert: ${CERT_FILE}"
  echo "  Key : ${KEY_FILE}"
  echo "Pass --force to regenerate."
  exit 0
fi

mkdir -p "${CERTS_DIR}"
chmod 700 "${CERTS_DIR}"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

echo "[EvoNet Desktop] Generating local Root CA + RSA-2048 leaf certificate (SAN IP:127.0.0.1, DNS:localhost)..."

openssl req -x509 \
  -newkey rsa:2048 \
  -sha256 \
  -nodes \
  -days 3650 \
  -subj "/CN=EvoNet Desktop Local Office Bridge CA/O=EvoNet AI" \
  -addext "basicConstraints=critical,CA:TRUE,pathlen:0" \
  -addext "keyUsage=critical,keyCertSign,cRLSign" \
  -keyout "${CA_KEY}" \
  -out "${CA_CERT}"

openssl req -new \
  -newkey rsa:2048 \
  -sha256 \
  -nodes \
  -subj "/CN=127.0.0.1/O=EvoNet Desktop Local Office Bridge" \
  -keyout "${KEY_FILE}" \
  -out "${TMP_DIR}/office-bridge.csr"

cat > "${TMP_DIR}/office-bridge.ext" <<'EOF'
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature,keyEncipherment
extendedKeyUsage=serverAuth
subjectAltName=IP:127.0.0.1,DNS:localhost
EOF

openssl x509 -req \
  -in "${TMP_DIR}/office-bridge.csr" \
  -CA "${CA_CERT}" \
  -CAkey "${CA_KEY}" \
  -CAcreateserial \
  -CAserial "${TMP_DIR}/ca.srl" \
  -days "${DAYS}" \
  -sha256 \
  -extfile "${TMP_DIR}/office-bridge.ext" \
  -out "${CERT_FILE}"

chmod 600 "${KEY_FILE}" "${CA_KEY}"
chmod 644 "${CERT_FILE}" "${CA_CERT}"

if [[ ! -s "${CERT_FILE}" || ! -s "${KEY_FILE}" || ! -s "${CA_CERT}" ]]; then
  echo "Error: Generated certificate or key file is empty." >&2
  exit 1
fi

echo ""
echo "[EvoNet Desktop] Verified generated X.509 leaf certificate:"
openssl verify -CAfile "${CA_CERT}" "${CERT_FILE}"
openssl x509 -in "${CERT_FILE}" -noout -subject -dates -ext basicConstraints,subjectAltName

cat <<EOF

====================================================================
EvoNet Office Bridge HTTPS TLS files provisioned:
  Local Root CA : ${CA_CERT}
  Server Cert   : ${CERT_FILE}
  Private Key   : ${KEY_FILE} (mode 600)

Restart EvoNet Desktop — Office Bridge will automatically bind HTTPS
on https://127.0.0.1:17425 (fail-closed TLS).

Trust the Local Root CA in your OS root store for MS Word/Outlook:

  [Linux — Debian/Ubuntu]
    sudo cp "${CA_CERT}" /usr/local/share/ca-certificates/evonet-office-bridge-ca.crt
    sudo update-ca-certificates

  [macOS]
    sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain "${CA_CERT}"

  [Windows — PowerShell / CMD]
    certutil -addstore -user Root "${CA_CERT}"
====================================================================
EOF
