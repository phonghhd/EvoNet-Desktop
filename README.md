# 🚀 EvoNet Desktop

**Ứng dụng AI Copilot đa nền tảng siêu nhẹ tối ưu sâu cho Tiếng Việt & Doanh nghiệp** — xây dựng bằng **Tauri v2 + Rust + Preact/TypeScript**, tích hợp khép kín với framework **`vietnamese-ai v31.3.0`**.

---

## ✨ Tính năng Cốt lõi

### 1. 💻 Chế độ Cá nhân (Miễn phí • 100% Offline)
- **Đa động cơ suy luận cục bộ (Auto-HAL + Managed Sidecar)**: Tự nhận diện phần cứng (Apple Silicon M1–M4 / NVIDIA CUDA / AMD ROCm / CPU), kết nối **Ollama**, **Apple MLX**, hoặc khởi chạy/dừng tự động **`llama-server`** với file `.gguf` cục bộ (tự giải phóng RAM/VRAM sau 10 phút idle).
- **Kho tài liệu RAG thuần Rust (Zero Python)**: Kéo thả trực tiếp (`tauri://drag-drop`) **PDF** (tự chuyển font cũ **TCVN3 → Unicode NFC** + cảnh báo PDF scan), **Word (`.docx`)** giữ bảng biểu, **Excel (`.xlsx`/`.xls`/`.ods`)** & **CSV** hỏi đáp tức thì có trích dẫn.
- **Hybrid Search Tiếng Việt**: Kết hợp **SQLite FTS5** chịu lỗi gõ thiếu dấu + **ONNX Dense Vector** (`multilingual-e5-small-int8` / `bge-m3-int8` tải 1-Click hoặc Air-Gapped) xếp hạng **Reciprocal Rank Fusion (RRF)**.
- **Quick Copilot Toàn hệ thống (`Alt+Space` / `Ctrl+Space`)**: Tự nhận diện cửa sổ active thật (**Zalo PC / Microsoft Word / Outlook / VS Code**) trên Windows/macOS/Linux; chèn kết quả chuẩn **UTF-8 NFC + khôi phục clipboard gốc** an toàn 100% với **Unikey / EVKey / OpenKey**.
- **Giải pháp Chuyên ngành Việt Nam Offline (`⚖️ Giải pháp VN`)**: Rà soát rủi ro Hợp đồng (Luật Thương mại 2005, Nghị định 13) & Bóc tách Hóa đơn VAT xuất **CSV UTF-8 BOM** mở đẹp bằng Excel Windows.
- **Giao diện Sáng / Tối & Markdown**: Render bảng biểu, danh sách, khối code có nút Copy (chống XSS), đồng bộ token Dark/Light Mode với `EvoNet-Studio`.

### 2. 🏢 Chế độ Doanh nghiệp (Nối 1-Click vào EvoNet-Studio Enterprise)
- **Đăng nhập 1-Click SSO (OIDC RFC 8252 + PKCE S256 / Password + 2FA TOTP)** & Deep Link `evonet://connect?server=https://ai.congty.vn` hoặc triển khai hàng loạt qua MDM ([`deploy/mdm/enterprise-policy.json`](deploy/mdm/enterprise-policy.json)).
- **Zero-Token-in-WebView**: Token lưu trong **OS Keychain** (`keyring`), toàn bộ HTTP/SSE đi qua Rust proxy (`reqwest` + OS Root CA tin cậy HTTPS nội bộ).
- **Đồng bộ 1-Click (`GET /api/desktop/bootstrap`)**: Kho RAG phòng ban theo RBAC, Thư viện Prompt (`/slash`), MCP Tools + duyệt **HITL**, chính sách **DLP Nghị định 13** (Rust Edge DLP `< 2ms`) và ghi danh **Device Registry**.
- **Kho Model Nội Bộ & ONNX Air-Gapped (`SHA-256`)**: Tải trực tiếp model GGUF `@production` và gói ONNX `bge-m3-int8` từ `EvoNet-Studio` mà không cần Internet / HuggingFace.
- **Vòng lặp Dữ liệu DPO thật**: Nhân viên bấm 👍/👎 + chỉnh sửa câu trả lời (Inline Editor) → tự che PII Nghị định 13 (có hàng đợi SQLite offline) → đẩy về Studio để Admin gom tập train DPO/GRPO 1-Click.
- **Per-Device Remote Wipe**: Admin thu hồi riêng từng laptop bị mất trong tab **Enterprise Admin → 💻 EvoNet Desktop** → Desktop tự xóa sạch cache Doanh nghiệp mà giữ nguyên dữ liệu Cá nhân.
- **Tauri Auto-Updater**: Tự động cập nhật qua `evonet-studio-portal` (`/api/desktop/update/{{target}}/{{current_version}}`) hoặc Mirror Air-Gapped trên Studio (`/api/desktop/updates/latest.json`).

---

## 🛠️ Phát triển, Kiểm thử & Đóng gói

```bash
# 1. Chạy toàn bộ bộ kiểm thử lõi Rust
cargo test --workspace

# 2. Chạy kiểm tra build, dung lượng UI (< 500KB) & vệ sinh bảo mật public repo
bash scripts/verify_desktop.sh

# 3. Xem trước Giao diện trên Trình duyệt (không cần cài WebKitGTK)
cargo run -p evonet-dev-server   # Terminal 1 (:17420)
npm run dev                      # Terminal 2 (http://127.0.0.1:1420)

# 4. Đóng gói Tauri v2 Release
# Linux cần: sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libxdo-dev
npm run tauri:build
```

## 🔄 Cập nhật Tự động Không cần Tải lại (In-Place Auto-Updater)

- **Người dùng Cá nhân (Public)**: Ứng dụng tự kiểm tra bản mới ký số Minisign + hậu lượng tử **PQC ML-DSA-65** từ EvoNet Portal, hiện thanh thông báo trên cùng và bấm **1 nút "Cập nhật ngay & Khởi động lại"** để vá tại chỗ.
- **Doanh nghiệp Nội bộ (On-Premise / LAN)**: Quản trị viên chỉ cần bấm **"Đồng bộ bản cập nhật Desktop về Mirror Nội bộ"** trong `EvoNet-Studio Enterprise → 💻 EvoNet Desktop`. Toàn bộ máy tính nhân viên trong mạng LAN sẽ tự nhận thông báo cập nhật từ máy chủ nội bộ (`/api/desktop/updates/latest.json`) và tự nâng cấp tại chỗ không cần Internet hay tải lại bộ cài.

## 📄 Giấy phép (License)

Phát hành theo giấy phép mã nguồn mở **[MIT License](./LICENSE)** — Copyright (c) 2026 Phong / EvoNet.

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
