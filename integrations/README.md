# EvoNet Desktop — Tích hợp trực tiếp MS Word, Outlook & Zalo Work

EvoNet Desktop tự động khởi chạy cầu nối cục bộ an toàn (**Office Bridge**) tại `http://127.0.0.1:17425` và hỗ trợ **Local HTTPS TLS (`https://127.0.0.1:17425` qua `rustls`)** khi nạp chứng chỉ nội bộ (chỉ lắng nghe loopback, khóa chặt `Origin` và yêu cầu mã bí mật `X-EvoNet-Office-Token` so sánh thời gian hằng số).

## 1. Cài đặt Add-in cho MS Word & Outlook (`office-addin/`)
- **Lấy Token**: Mở **EvoNet Desktop → Cài đặt → Tích hợp MS Word / Outlook / Zalo Work** → bấm **📋 Sao chép Token**.
- **Sideload trên Word / Outlook**:
  - **Windows / macOS**: Mở Word hoặc Outlook → **Add-ins → My Add-ins → Upload My Add-in** → chọn file `integrations/office-addin/manifest.xml` (hoặc triển khai tập trung qua Microsoft 365 Admin Center cho toàn công ty).
  - Bấm mở thanh tác vụ **EvoNet Copilot** → dán Token → chọn chế độ chuẩn hóa **Nghị định 30/2020/NĐ-CP**, **Sửa điều khoản Hợp đồng**, hoặc **Quét PII Nghị định 13** (giữ nguyên định dạng đoạn văn bản gốc của Word!).

## 2. Cài đặt Tiện ích cho Zalo Work (`zalo-work-extension/`)
1. Mở Chrome / Edge / Cốc Cốc → truy cập `chrome://extensions` (hoặc `edge://extensions`).
2. Bật **Developer mode (Chế độ dành cho nhà phát triển)** → bấm **Load unpacked** → chọn thư mục `integrations/zalo-work-extension/`.
3. Bấm biểu tượng **🛡️ EvoNet Copilot** trên thanh tiện ích → dán **Office Bridge Token** → bấm **Lưu & Kiểm tra kết nối**.
4. Mở `https://chat.zalo.me` — nút nổi **🛡️ EvoNet** sẽ xuất hiện ngay cạnh khung soạn thảo để trau chuốt câu chữ, dịch nhanh và tự động che CCCD/SĐT/STK theo Nghị định 13/2023/NĐ-CP trước khi gửi!
