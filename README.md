# Snapix

Ứng dụng chụp và chú thích màn hình cho Windows, viết bằng Rust. Một file `.exe` khoảng 300 KB, không cần cài đặt.

![Snapix: làm mờ, đánh số, mũi tên và ghi chữ ngay trên màn hình](docs/demo.png)

## Tải về

[**Tải snapix.exe**](https://github.com/leqlong04/snapix/releases/latest/download/snapix.exe) rồi mở lên là dùng được (Windows 64-bit).

File chưa có chữ ký số nên Windows có thể hiện cảnh báo SmartScreen ở lần mở đầu.

## Tính năng

- Chọn vùng bằng cách kéo chuột, hoặc bấm một cái để lấy cả cửa sổ
- Bút vẽ, đường thẳng, mũi tên, khung chữ nhật, elip, bút đánh dấu
- Ghi chữ, đánh số tự động, làm mờ thông tin
- 7 màu, 3 cỡ nét, hoàn tác và làm lại
- Sao chép để dán ngay, hoặc lưu nhanh PNG vào thư mục đã chọn

## Phím tắt

| Phím | Tác dụng |
|---|---|
| `PrtSc` | Chụp màn hình |
| `Ctrl+Shift+A` | Chụp màn hình (dự phòng, nếu chưa bị ứng dụng khác chiếm) |
| `Enter` hoặc `Ctrl+C` | Sao chép và đóng |
| `Ctrl+S` | Lưu nhanh vào thư mục đã chọn, đồng thời sao chép |
| `Ctrl+Shift+S` | Lưu vào chỗ khác |
| `Ctrl+Z` | Hoàn tác |
| `Ctrl+Y` hoặc `Ctrl+Shift+Z` | Làm lại |
| Giữ `Shift` khi vẽ | Đường thẳng góc, hình vuông, hình tròn |
| `Esc` | Đóng |

Khi đang ghi chữ:

| Phím | Tác dụng |
|---|---|
| `Enter` | Xong |
| `Shift+Enter` | Xuống dòng |
| `Esc` | Bỏ chữ đang gõ |

Chuột phải trên màn hình chụp: bỏ vùng chọn (khi chưa vẽ gì), hoặc đóng nếu chưa chọn vùng.

## Khay hệ thống

Snapix chạy ở khay hệ thống. Bấm chuột trái vào biểu tượng để chụp, chuột phải để mở menu:

- **Mở thư mục ảnh**
- **Đổi thư mục lưu (Ctrl+S)**: mặc định là `Pictures\Snapix`
- **Khởi động cùng Windows**
- **Thoát**

Khi Snapix chạy, `PrtSc` mở Snapix thay cho công cụ chụp của Windows.

## Build

Cần [Rust](https://rustup.rs) trên Windows 64-bit.

```powershell
git clone https://github.com/leqlong04/snapix.git
cd snapix
powershell -ExecutionPolicy Bypass -File build.ps1
```

Script chạy test, build bản release và đặt `snapix.exe` ở thư mục gốc.

## Mã nguồn

| File | Nội dung |
|---|---|
| `src/main.rs` | Cửa sổ, khay hệ thống, phím tắt, clipboard, lưu file |
| `src/editor.rs` | Vùng chọn, công cụ chú thích, thanh công cụ |
| `src/gfx.rs` | Lớp vẽ trên GDI+ |

Thư viện duy nhất được dùng là [`windows-sys`](https://crates.io/crates/windows-sys).

## Lưu ý

Làm mờ kiểu ô vuông vẫn có thể bị đoán ngược với chữ ngắn. Với mật khẩu hay mã bí mật, hãy cắt hẳn phần đó ra khỏi ảnh.
