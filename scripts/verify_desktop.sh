#!/usr/bin/env bash
set -euo pipefail

# Public CI & Local Verification Script for EvoNet Desktop
# Verifies: Rust workspace tests, src-tauri compilation, Preact bundle < 500 KB, and Zero-Secret hygiene.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESKTOP_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "==============================================================="
echo " EvoNet Desktop — Public Build, Security & Hygiene Verification"
echo "==============================================================="

cd "${DESKTOP_DIR}"

echo "[1/4] Checking Zero-Secret & Public Boundary Hygiene..."
LEAKED="$(find . -maxdepth 4 \( -name '*.key' -o -name '*.pem' -o -name '*.pfx' -o -name '*.p12' -o -name '.env' -o -name '*.db' \) -not -path './node_modules/*' -not -path './target/*' -not -path './src-tauri/target/*')"
if [ -n "${LEAKED}" ]; then
  echo "ERROR: Sensitive local artifacts detected inside repository:"
  echo "${LEAKED}"
  exit 1
fi
echo "  -> Zero secret/database files in tree OK"

echo "[2/4] Running Rust workspace tests (evonet-core + evonet-dev-server)..."
cargo test --workspace

echo "[3/4] Checking Tauri v2 desktop binary crate (src-tauri)..."
cargo check --manifest-path src-tauri/Cargo.toml

echo "[4/4] Building Preact/TypeScript UI & enforcing < 500 KB raw asset budget..."
npm run build
TOTAL_JS_CSS=$(find dist/assets -type f \( -name "*.js" -o -name "*.css" \) -exec stat -c%s {} + | awk '{s+=$1} END {print s+0}')
echo "  -> Frontend raw assets: ${TOTAL_JS_CSS} bytes"
if [ "${TOTAL_JS_CSS}" -gt 512000 ]; then
  echo "ERROR: Frontend bundle exceeded 500 KB raw budget (${TOTAL_JS_CSS} bytes)"
  exit 1
fi

echo ""
echo "✅ EvoNet Desktop verification passed — safe to publish!"
