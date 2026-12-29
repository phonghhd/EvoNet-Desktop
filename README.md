<div align="center">
  <h1>🚀 EvoNet Desktop</h1>
  <p><b>Lightweight (&lt; 15 MB) Cross-Platform Vietnamese AI Copilot — Personal Offline &amp; Enterprise Studio</b></p>
  <p><em>Siêu nhẹ (&lt; 15 MB). 100% Offline trên máy cá nhân. Hậu Lượng Tử PQC FIPS 203/204 cho Doanh nghiệp.</em></p>

  <p>
    <a href="#-kiến-trúc-suy-luận-đa-động-cơ-auto-hal--zero-python-rag">Kiến trúc</a> •
    <a href="#-6-trụ-cột-năng-lực-cốt-lõi">Tính năng</a> •
    <a href="#-so-sánh-chế-độ-cá-nhân-mit-vs-doanh-nghiệp">So sánh</a> •
    <a href="#-phát-triển-kiểm-thử--đóng-gói">Cài đặt &amp; Build</a> •
    <a href="#-cicd--ngân-sách-dung-lượng-15-mb">CI/CD</a> •
    <a href="#-cấu-trúc-mã-nguồn">Cấu trúc</a> •
    <a href="#-số-liệu-kiểm-định-thực-tế-modal-server-cpu--zero-mock">Benchmark</a>
  </p>

  <img src="https://img.shields.io/badge/Shell-Tauri%20v2%20%2B%20Rust-f97316" alt="Tauri v2 + Rust">
  <img src="https://img.shields.io/badge/License-MIT-10b981" alt="License">
  <img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20macOS%20%7C%20Ubuntu-0ea5e9" alt="Platforms">
  <img src="https://img.shields.io/badge/Installer-%3C%2015%20MB%20(Zero--Python)-6366f1" alt="Installer Size">
  <img src="https://img.shields.io/badge/Vault-AES--256--GCM%20%2B%20OS%20Keychain-10b981" alt="Encrypted Vault">
  <img src="https://img.shields.io/badge/PQC-FIPS%20203%20ML--KEM--768%20%2B%20FIPS%20204%20ML--DSA--65-purple" alt="Post-Quantum Cryptography">
  <img src="https://img.shields.io/badge/Framework-vietnamese--ai%20v31.3.0-red" alt="Framework">
</div>

---

**EvoNet Desktop** là ứng dụng AI Copilot đa nền tảng siêu nhẹ (**`< 15 MB`**, không cần cài Python hay Docker trên máy người dùng) xây dựng bằng **Tauri v2 + Rust (`evonet-core`) + Preact/TypeScript Zero-CDN**. Ứng dụng hỗ trợ chuyển đổi 1-Click giữa **Chế độ Cá nhân (Miễn phí 100% Offline)** và **Chế độ Doanh nghiệp** kết nối khép kín tới [**EvoNet-Studio Enterprise**](https://github.com/phonghhd/EvoNet-Studio), đồng bộ bản quyền hậu lượng tử qua [**EvoNet Portal**](https://portal.evonetai.cloud) và bảo vệ toàn diện cùng [**EvoNet-Security**](https://github.com/phonghhd/EvoNet-Security).

---

## ⚡ Kiến Trúc Suy Luận Đa Động Cơ (Auto-HAL & Zero-Python RAG)

| Môi trường / Phần cứng | Động cơ LLM cục bộ (Auto-HAL) | Truy hồi Tài liệu RAG (Rust thuần) | Tích hợp & Bảo vệ Điểm cuối |
| --- | --- | --- | --- |
| **Apple Silicon (M1–M4)** | `Apple MLX` / `Ollama Metal` / `llama-server` | SQLite FTS5 + Dynamic ONNX (`CoreML`/CPU) | macOS Keychain, Quick Copilot `Alt+Space`, Office Bridge |
| **NVIDIA CUDA / AMD ROCm** | `Ollama` / Managed `llama-server` (auto-reap 10m idle) | SQLite FTS5 + Dynamic ONNX (`bge-m3-int8`) | AES-256-GCM Vault, DLP Nghị định 13 (`< 2 ms`) |
| **CPU / Laptop Văn phòng** | Managed `llama-server` GGUF / `Ollama` | SQLite FTS5 (chịu lỗi dấu tiếng Việt) + RRF | Zero-Python, bộ cài `< 15 MB`, 100% Air-Gapped |
| **Doanh nghiệp (Studio Enterprise)** | Streaming SSE / **PQC E2EE Tunnel** | Kho RAG phòng ban RBAC + Edge Vision PII | OIDC SSO (RFC 8252 + PKCE), MDM Policy, Remote Wipe |

---

## ✨ 6 Trụ Cột Năng Lực Cốt Lõi

### 1. 💻 Chế Độ Cá Nhân 100% Offline & Hybrid RAG Tiếng Việt
- **Kho Tài Liệu Thuần Rust (Zero Python)**: Kéo thả trực tiếp (`tauri://drag-drop`) **PDF** (tự chuyển font cũ **TCVN3 → Unicode NFC** + cảnh báo PDF scan), **Word (`.docx`)** giữ bảng biểu, **Excel (`.xlsx`/`.xls`/`.ods`)** và **CSV** để hỏi đáp có trích dẫn.
- **Hybrid Search + Dynamic ONNX Runtime**: Kết hợp **SQLite FTS5** chịu lỗi gõ thiếu dấu với **ONNX Dense Vector** (`multilingual-e5-small-int8` / `bge-m3-int8`) xếp hạng **Reciprocal Rank Fusion (RRF)**; tải động `libonnxruntime` theo nhu cầu giúp bộ cài gốc luôn giữ `< 15 MB`.
- **Managed LLM Sidecar**: Tự nhận diện phần cứng, khởi chạy/dừng tự động `llama-server` theo file `.gguf` cục bộ và tự giải phóng RAM/VRAM sau 10 phút nhàn rỗi.

### 2. ⚡ Quick Copilot Toàn Hệ Thống & Office Bridge (Word / Outlook / Zalo Work)
- **Quick Copilot (`Alt+Space` / `Ctrl+Space`)**: Tự nhận diện cửa sổ active thật (**Zalo PC, Microsoft Word, Outlook, VS Code**) trên Windows/macOS/Linux; chèn kết quả chuẩn **UTF-8 NFC + khôi phục clipboard gốc** an toàn 100% với **Unikey / EVKey / OpenKey**.
- **Local Office Bridge (`127.0.0.1:17425`, hỗ trợ HTTP & Local HTTPS TLS `rustls`)**: Cầu nối trực tiếp cho Add-in MS Word / Outlook (chuẩn hóa Nghị định 30/2020/NĐ-CP giữ nguyên định dạng) và Extension Zalo Work — khóa chặt `Origin` và xác thực thời gian hằng số `X-EvoNet-Office-Token`. Xem chi tiết tại [integrations/README.md](integrations/README.md).

### 3. ⚖️ Giải Pháp Chuyên Ngành Việt Nam & Edge Vision PII (Nghị Định 13)
- **Giải Pháp VN Offline (`⚖️ Giải pháp VN`)**: Rà soát rủi ro Hợp đồng (Luật Thương mại 2005, Nghị định 13) và Bóc tách Hóa đơn VAT xuất **CSV UTF-8 BOM** mở chuẩn trên Excel Windows.
- **👁️ Edge Vision & Lá Chắn PII Hình Ảnh**: Gửi ảnh hợp đồng/hóa đơn/CCCD từ tab **Tài liệu** sang EvoNet-Studio để nhận diện dấu đỏ, chữ ký xanh, bảng biểu và che mờ PII (`Pixelate` / `Gaussian` / `Box`) ngay trên máy trạm.

### 4. 🏢 Chế Độ Doanh Nghiệp — 1-Click SSO, MDM & DPO Data Flywheel
- **Kết Nối 1-Click & MDM**: Đăng nhập **OIDC SSO (RFC 8252 + PKCE S256)** hoặc Password + 2FA TOTP, Deep Link `evonet://connect?server=https://ai.congty.vn`, triển khai hàng loạt qua chính sách MDM ([`deploy/mdm/enterprise-policy.json`](deploy/mdm/enterprise-policy.json)) kèm heartbeat 5 phút & Offline TTL.
- **Đồng Bộ Phòng Ban & MCP HITL**: Tự động đồng bộ kho RAG theo RBAC, Thư viện Prompt (`/slash`), MCP Tools + duyệt **Human-in-the-Loop**, kho model nội bộ & ONNX Air-Gapped (`SHA-256` + `PQC`).
- **DPO Data Flywheel (Nghị định 13)**: Nhân viên đánh giá 👍/👎 và chỉnh sửa trực tiếp câu trả lời (Inline Editor) → tự che PII bằng Rust Edge DLP (có hàng đợi SQLite offline) → đẩy qua phong bì mã hóa PQC về Studio để huấn luyện cải tiến.

### 5. 🛡️ Bảo Mật Hậu Lượng Tử (PQC FIPS 203/204) & AES-256-GCM Vault
- **Mã Hóa Tại Chỗ (At-Rest)**: Toàn bộ SQLite (`messages`, `chunks`, `corrected_answer`, `dpo_outbox`) mã hóa **AES-256-GCM** bằng khóa DEK 256-bit lưu trong **OS Keychain** (`keyring`). Khi Admin kích hoạt **Per-Device Remote Wipe**, khóa DEK Doanh nghiệp bị hủy tức thì (*Cryptographic Erasure*) mà vẫn giữ nguyên dữ liệu Cá nhân.
- **Kênh Truyền PQC E2EE & Zero-Token-in-WebView**: Hỗ trợ đường hầm **NIST FIPS 203 (`ML-KEM-768`) + `X25519` + `HKDF-SHA256` + `AES-256-GCM`** và xác thực chữ ký lai **`pqc-hybrid-v4` (`Ed25519 + NIST FIPS 204 ML-DSA-65`)**; mọi HTTP/SSE đi qua Rust proxy (`reqwest` + OS Root CA tin cậy HTTPS nội bộ).

### 6. 🔄 Auto-Updater Tại Chỗ & Bản Quyền Thống Nhất (Unified 1-License)
- **Cập Nhật Tại Chỗ (In-Place Auto-Updater)**: Xác thực chữ ký **Minisign + PQC ML-DSA-65** từ `evonet-studio-portal` (Cá nhân) hoặc Mirror LAN Air-Gapped trên `EvoNet-Studio` (`/api/desktop/updates/latest.json` cho Doanh nghiệp) — nâng cấp bằng 1 cú bấm không cần tải lại bộ cài.
- **Unified 1-License Toàn Hệ Sinh Thái**: Một file **`license.key` (`pqc-hybrid-v4`)** duy nhất từ [portal.evonetai.cloud](https://portal.evonetai.cloud/#pricing) mở khóa đồng thời **EvoNet-Studio + EvoNet Desktop + [EvoNet-Security](https://github.com/phonghhd/EvoNet-Security)**.

---

## 💼 So Sánh Chế Độ Cá Nhân (MIT) vs Doanh Nghiệp

| Tính năng | Cá Nhân (MIT — Miễn phí 100% Offline) | Doanh Nghiệp (EvoNet-Studio Enterprise) |
| --- | :---: | :---: |
| Đa động cơ cục bộ (Ollama / Apple MLX / Managed `llama-server`) | ✅ Đầy đủ | ✅ Đầy đủ |
| RAG Rust thuần (PDF/TCVN3, Word, Excel, CSV) + Dynamic ONNX RRF | ✅ Đầy đủ | ✅ + Kho RAG Phòng ban RBAC |
| Quick Copilot (`Alt+Space`), Office Bridge HTTPS TLS & Giải pháp VN | ✅ Đầy đủ | ✅ Đầy đủ |
| AES-256-GCM SQLite Vault + OS Keychain + Edge DLP Nghị định 13 | ✅ Cục bộ | ✅ + Chính sách tập trung MDM |
| OIDC SSO (PKCE S256) + 2FA TOTP + Deep Link 1-Click Provisioning | ❌ | ✅ Bắt buộc |
| Đường hầm PQC E2EE (`ML-KEM-768 + X25519`) + Per-Device Remote Wipe | ❌ | ✅ Cryptographic Erasure |
| MCP Tools HITL + Edge Vision PII + DPO Flywheel + Air-Gapped Mirror | ❌ | ✅ Đầy đủ |

---

## 🛠️ Phát Triển, Kiểm Thử & Đóng Gói

```bash
# 1. Clone mã nguồn
git clone https://github.com/phonghhd/EvoNet-Desktop.git
cd EvoNet-Desktop

# 2. Kiểm tra lint nghiêm ngặt Rust (0 cảnh báo) & chạy bộ kiểm thử lõi
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check --manifest-path src-tauri/Cargo.toml

# 3. Kiểm thử UI (21 tests), kiểm tra TypeScript & build Zero-CDN (< 500 KB)
npm ci
npm run typecheck
npm test
npm run build

# 4. Chạy bộ kiểm định đóng gói & vệ sinh public repo
bash scripts/verify_desktop.sh

# 5. Xem trước giao diện trên trình duyệt (không cần WebKitGTK)
cargo run -p evonet-dev-server   # Terminal 1 (:17420)
npm run dev                      # Terminal 2 (http://127.0.0.1:1420)

# 6. Đóng gói Tauri v2 Release (Windows .msi/.exe, macOS .dmg, Ubuntu .deb/.AppImage)
# Ubuntu cần: sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libxdo-dev
npm run tauri:build
```

---

## 🛡️ CI/CD & Ngân Sách Dung Lượng (`< 15 MB`)

GitHub Actions trong [`.github/workflows/build-release.yml`](.github/workflows/build-release.yml) tự động kiểm định trên mỗi push/PR/tag:
- **`core-and-ui-tests`**: Chạy `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check -p evonet-core --features onnx-dynamic`, `cargo test --workspace`, `npm test`, `npm run build` và chặn cứng nếu bundle UI vượt **`500 KB`** raw.
- **Ma Trận Đóng Gói 3 HĐH**: Build Windows, macOS (Apple Silicon & Intel) và Ubuntu kèm cổng kích thước **`< 15 MB`**, xuất **CycloneDX 1.5 SBOM** (`571` thành phần Cargo + npm) và ký tự động `minisign` cho Tauri Auto-Updater.

---

## 📁 Cấu Trúc Mã Nguồn

```text
EvoNet-Desktop/
├── Cargo.toml                         # Rust Workspace (opt-level="z", lto, strip -> < 15 MB)
├── crates/
│   ├── evonet-core/                   # Lõi Rust thuần: SQLite AES-256-GCM, Hybrid RAG, ONNX Dynamic, PQC FIPS 203/204, DLP NĐ13, Office Bridge TLS, MDM, Updater
│   └── evonet-dev-server/             # Local dev bridge (:17420) xem trước UI trên trình duyệt
├── src-tauri/                         # Tauri v2 Native Shell: System Tray, Dual Windows, Global Hotkey, Deep Link `evonet://`, Capabilities tối thiểu
├── src/                               # Giao diện Preact + TypeScript Zero-CDN (Light/Dark, Markdown chống XSS, tìm kiếm hội thoại)
├── integrations/                      # Add-in MS Word / Outlook (`office-addin/`) & Extension Zalo Work (`zalo-work-extension/`)
├── deploy/mdm/                        # Mẫu chính sách MDM doanh nghiệp (`enterprise-policy.json`)
├── tests/                             # Unit & UI regression tests
├── scripts/verify_desktop.sh          # Cổng kiểm định bundle, clippy & zero-secret public repo
└── LICENSE                            # MIT License
```

---

## 🌐 Hệ Sinh Thái EvoNet AI

- **[vietnamese-ai](https://github.com/phonghhd/vietnamese-ai)** — Core AI & Cryptography Framework thuần tiếng Việt (`v31.3.0`).
- **[EvoNet-Studio](https://github.com/phonghhd/EvoNet-Studio)** — Nền tảng Web Studio LLMOps & Fine-Tuning Đa Chip (Zero-Gradio).
- **[EvoNet-Security](https://github.com/phonghhd/EvoNet-Security)** — Nền tảng Bảo mật AI 24/7 (Cloudflare Edge, Sidecar & Security Desktop App).
- **[EvoNet Portal](https://portal.evonetai.cloud)** — Cổng Bản quyền Hậu Lượng Tử (`pqc-hybrid-v4`) & Auto-Updater.

## 📜 License

Phát hành theo giấy phép mã nguồn mở **[MIT License](LICENSE)** — Copyright (c) 2026 Phong / EvoNet.

---

## 💖 Ủng Hộ Dự Án (Donate)

- **Ngân hàng:** MB BANK
- **Số tài khoản:** 0948622661
- **Tên người thụ hưởng:** HUYNH DUONG PHONG
- **Nội dung:** Donate EvoNet Desktop

---

## 📊 Số Liệu Kiểm Định Thực Tế (Modal Server CPU — Zero-Mock)

<!-- MODAL_BENCH_START -->
*Kết quả biên dịch & kiểm định thực tế trên **Modal Server CPU** ngày `2026-12-20 18:48:42 UTC`:*

| Hạng mục EvoNet Desktop (`evonet-core` Rust + Preact) | Kết quả đo thực tế | Ghi chú |
|:---|:---|:---|
| **Rust Workspace + `onnx-dynamic` (`cargo test`)** | **`34 tests PASSED`** (`53.41s`) | Bao gồm PQC FIPS 203/204, AES-256-GCM SQLite Vault, Edge DLP, MDM Policy |
| **Frontend Production Bundle (Vite + Preact/TS)** | **`110.5 KB`** (`113,152 bytes`) | Dưới trần ngân sách `500 KB` |
| **Live Rust ↔ Python FastAPI PQC E2EE Contract** | **`PASSED`** (`22.43s`) | Kiểm chứng tương thích bit-for-bit `ML-KEM-768 + ML-DSA-65` |
<!-- MODAL_BENCH_END -->
