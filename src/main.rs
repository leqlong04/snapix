#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Snapix - chụp màn hình gọn nhẹ: khay hệ thống + phím tắt + chú thích ngay trên màn hình.
mod editor;
mod gfx;

use editor::{rc, Act, Editor};
use gfx::*;
use std::cell::{Cell, RefCell};
use std::mem::{size_of, size_of_val, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::{Dwm::*, Gdi::*};
use windows_sys::Win32::System::{DataExchange::*, LibraryLoader::*, Com::CoTaskMemFree, Memory::*, Ole::OleInitialize, Registry::*, SystemInformation::GetLocalTime};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*};

const APP: &str = "Snapix";
const CLS_MAIN: &str = "SnapixMain";
const CLS_OVER: &str = "SnapixOverlay";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VAL: &str = "Snapix";
const CFG_KEY: &str = r"Software\Snapix";
const CFG_DIR: &str = "SaveDir";
const WM_TRAY: u32 = WM_APP + 1;
const WM_SHOOT: u32 = WM_APP + 2;

thread_local! {
    static ED: RefCell<Option<Editor>> = const { RefCell::new(None) };
    /// Thông báo gần nhất là "đã lưu" (bấm vào thì mở thư mục), không phải lời chào lúc khởi động.
    static SAVED: Cell<bool> = const { Cell::new(false) };
}

/// Truy cập editor; trả None nếu chưa mở hoặc đang bận (hộp thoại lồng nhau).
fn with<R>(f: impl FnOnce(&mut Editor) -> R) -> Option<R> {
    ED.with(|e| e.try_borrow_mut().ok()?.as_mut().map(f))
}

fn copy_wide(dst: &mut [u16], s: &str) {
    // Luôn chừa ký tự kết thúc chuỗi.
    let n = dst.len() - 1;
    for (d, c) in dst[..n].iter_mut().zip(wide(s)) {
        *d = c;
    }
}

// ---------- Chụp ----------
unsafe extern "system" fn on_monitor(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> BOOL {
    (*(out as *mut Vec<RECT>)).push(*r);
    1
}

unsafe extern "system" fn on_window(h: HWND, out: LPARAM) -> BOOL {
    let mut cloaked = 0u32;
    DwmGetWindowAttribute(h, DWMWA_CLOAKED as _, &mut cloaked as *mut _ as _, 4);
    if IsWindowVisible(h) != 0 && IsIconic(h) == 0 && cloaked == 0 {
        // Bỏ các lớp phủ trong suốt cho chuột đi xuyên qua.
        let mut r: RECT = zeroed();
        if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT == 0
            && DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS as _, &mut r as *mut _ as _, size_of::<RECT>() as u32) == 0
            && r.right - r.left > 20
            && r.bottom - r.top > 20
        {
            (*(out as *mut Vec<RECT>)).push(r);
        }
    }
    1
}

unsafe fn shoot() {
    if ED.with(|e| e.try_borrow().map_or(true, |e| e.is_some())) {
        return;
    }
    let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
    let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
    let Some(shot) = Canvas::new(w, h) else { return };
    let screen = GetDC(null_mut());
    let ok = BitBlt(shot.dc, 0, 0, w, h, screen, x, y, SRCCOPY);
    ReleaseDC(null_mut(), screen);
    if ok == 0 {
        return;
    }

    let (mut mons, mut wins): (Vec<RECT>, Vec<RECT>) = (vec![], vec![]);
    EnumDisplayMonitors(null_mut(), null(), Some(on_monitor), &mut mons as *mut _ as _);
    EnumWindows(Some(on_window), &mut wins as *mut _ as _);
    for r in mons.iter_mut().chain(wins.iter_mut()) {
        *r = rc((r.left - x).max(0), (r.top - y).max(0), (r.right - x).min(w), (r.bottom - y).min(h));
    }

    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    let (mut dpi, mut dy) = (96, 96);
    GetDpiForMonitor(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
    let Some(mut ed) = Editor::new(shot, dpi as f32 / 96.0, mons, wins) else { return };
    ed.moved(p.x - x, p.y - y, false);
    ED.with(|e| *e.borrow_mut() = Some(ed));

    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW, wide(CLS_OVER).as_ptr(), wide(APP).as_ptr(), WS_POPUP,
        x, y, w, h, null_mut(), null_mut(), GetModuleHandleW(null()), null(),
    );
    if hwnd.is_null() {
        ED.with(|e| *e.borrow_mut() = None);
        return;
    }
    ShowWindow(hwnd, SW_SHOW);
    // Windows chỉ cho lấy tiêu điểm khi tiến trình vừa có thao tác nhập: gửi một cú nhích chuột 0px.
    mouse_event(MOUSEEVENTF_MOVE, 0, 0, 0, 0);
    SetForegroundWindow(hwnd);
    SetFocus(hwnd);
}

// ---------- Xuất ----------
/// Đưa ảnh vào clipboard dạng CF_DIB 24bpp (app nào cũng dán được).
unsafe fn copy_image(hwnd: HWND, px: &[u32], w: i32, h: i32) -> bool {
    let stride = (w as usize * 3 + 3) & !3;
    let head = size_of::<BITMAPINFOHEADER>();
    let mem = GlobalAlloc(GMEM_MOVEABLE, head + stride * h as usize);
    if mem.is_null() {
        return false;
    }
    let p = GlobalLock(mem) as *mut u8;
    let mut bi: BITMAPINFOHEADER = zeroed();
    bi.biSize = head as u32;
    bi.biWidth = w;
    bi.biHeight = h;
    bi.biPlanes = 1;
    bi.biBitCount = 24;
    bi.biSizeImage = (stride * h as usize) as u32;
    std::ptr::copy_nonoverlapping(&bi as *const _ as *const u8, p, head);
    std::ptr::write_bytes(p.add(head), 0, stride * h as usize);
    let out = std::slice::from_raw_parts_mut(p.add(head), stride * h as usize);
    for (src, dst) in px.chunks(w as usize).rev().zip(out.chunks_mut(stride)) {
        for (c, d) in src.iter().zip(dst.chunks_exact_mut(3)) {
            d.copy_from_slice(&c.to_le_bytes()[..3]);
        }
    }
    GlobalUnlock(mem);
    // Clipboard có thể đang bị app khác giữ trong tích tắc.
    for _ in 0..10 {
        if OpenClipboard(hwnd) != 0 {
            EmptyClipboard();
            let ok = !SetClipboardData(8 /* CF_DIB */, mem).is_null();
            CloseClipboard();
            if !ok {
                GlobalFree(mem);
            }
            return ok;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    GlobalFree(mem);
    false
}

fn from_wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())])
}

/// Thư mục lưu nhanh: lấy từ cấu hình, chưa đặt thì dùng Pictures\Snapix.
unsafe fn save_dir() -> PathBuf {
    let mut b = [0u16; 1024];
    let mut n = size_of_val(&b) as u32;
    let r = RegGetValueW(HKEY_CURRENT_USER, wide(CFG_KEY).as_ptr(), wide(CFG_DIR).as_ptr(), RRF_RT_REG_SZ, null_mut(), b.as_mut_ptr() as _, &mut n);
    if r == 0 && b[0] != 0 {
        return from_wide(&b).into();
    }
    b = [0; 1024];
    SHGetFolderPathW(null_mut(), CSIDL_MYPICTURES as i32, null_mut(), 0, b.as_mut_ptr());
    PathBuf::from(from_wide(&b)).join("Snapix")
}

unsafe extern "system" fn on_browse(h: HWND, msg: u32, _: LPARAM, dir: LPARAM) -> i32 {
    if msg == BFFM_INITIALIZED {
        SendMessageW(h, BFFM_SETSELECTIONW, 1, dir);
    }
    0
}

unsafe fn choose_dir(hwnd: HWND) {
    let (title, now) = (wide("Chọn thư mục để Ctrl+S lưu ảnh vào"), wide(&save_dir().to_string_lossy()));
    let mut b: BROWSEINFOW = zeroed();
    b.hwndOwner = hwnd;
    b.lpszTitle = title.as_ptr();
    b.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    b.lpfn = Some(on_browse);
    b.lParam = now.as_ptr() as _;
    let id = SHBrowseForFolderW(&b);
    if id.is_null() {
        return;
    }
    let mut p = [0u16; 1024];
    if SHGetPathFromIDListW(id, p.as_mut_ptr()) != 0 {
        let s = wide(&from_wide(&p));
        if RegSetKeyValueW(HKEY_CURRENT_USER, wide(CFG_KEY).as_ptr(), wide(CFG_DIR).as_ptr(), REG_SZ, s.as_ptr() as _, s.len() as u32 * 2) != 0 {
            error(hwnd, "Không lưu được cấu hình thư mục.");
        }
    }
    CoTaskMemFree(id as _);
}

unsafe fn open_dir() {
    let d = save_dir();
    let _ = std::fs::create_dir_all(&d);
    ShellExecuteW(null_mut(), null(), wide(&d.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL);
}

unsafe fn file_name() -> String {
    let mut t: SYSTEMTIME = zeroed();
    GetLocalTime(&mut t);
    format!("Snapix_{}-{:02}-{:02}_{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Không bao giờ ghi đè: trùng tên thì thêm _2, _3...
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let mut p = dir.join(format!("{name}.png"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{name}_{i}.png"));
        i += 1;
    }
    p
}

/// Lưu thẳng vào thư mục đã cấu hình; không ghi được thì mới hỏi chỗ khác.
unsafe fn save_quick(hwnd: HWND, px: &[u32], w: i32, h: i32) -> bool {
    let dir = save_dir();
    let _ = std::fs::create_dir_all(&dir);
    let p = free_path(&dir, &file_name());
    if !save_png(px, w, h, wide(&p.to_string_lossy()).as_ptr()) {
        error(hwnd, &format!("Không ghi được vào thư mục:\n{}\n\nHãy chọn chỗ lưu khác.", dir.display()));
        return save_dialog(hwnd, px, w, h);
    }
    if copy_image(hwnd, px, w, h) {
        SAVED.with(|s| s.set(true));
        tray(FindWindowW(wide(CLS_MAIN).as_ptr(), null()), NIM_MODIFY, &format!("Đã lưu và sao chép. Bấm để mở thư mục.\n{}", p.display()));
    } else {
        error(hwnd, "Đã lưu file nhưng chưa sao chép được, clipboard đang bị ứng dụng khác giữ.");
    }
    true
}

unsafe fn save_dialog(hwnd: HWND, px: &[u32], w: i32, h: i32) -> bool {
    let mut file = [0u16; 1024];
    copy_wide(&mut file, &format!("{}.png", file_name()));
    let (filter, ext) = (wide("Ảnh PNG\0*.png\0"), wide("png"));
    let mut o: OPENFILENAMEW = zeroed();
    o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    o.hwndOwner = hwnd;
    o.lpstrFilter = filter.as_ptr();
    o.lpstrFile = file.as_mut_ptr();
    o.nMaxFile = file.len() as u32;
    o.lpstrDefExt = ext.as_ptr();
    o.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
    if GetSaveFileNameW(&mut o) == 0 {
        return false;
    }
    let ok = save_png(px, w, h, file.as_ptr());
    if !ok {
        error(hwnd, "Không lưu được ảnh vào vị trí này.");
    } else if !copy_image(hwnd, px, w, h) {
        // Lưu xong thì ảnh cũng nằm sẵn trong clipboard để dán ngay.
        error(hwnd, "Đã lưu file nhưng chưa sao chép được, clipboard đang bị ứng dụng khác giữ.");
    }
    ok
}

unsafe fn error(hwnd: HWND, s: &str) {
    MessageBoxW(hwnd, wide(s).as_ptr(), wide(APP).as_ptr(), MB_ICONERROR | MB_TOPMOST);
}

unsafe fn act(hwnd: HWND, a: Option<Act>) {
    match a {
        Some(Act::Redraw) => {
            InvalidateRect(hwnd, null(), 0);
        }
        Some(Act::Close) => {
            DestroyWindow(hwnd);
        }
        Some(a @ (Act::Copy | Act::Save | Act::SaveAs)) => {
            // Lấy ảnh ra trước để không giữ editor khi hộp thoại chạy vòng lặp riêng.
            let Some(Some((px, w, h))) = with(|e| e.export()) else { return };
            InvalidateRect(hwnd, null(), 0);
            let done = if a == Act::Save {
                save_quick(hwnd, &px, w, h)
            } else if a == Act::SaveAs {
                save_dialog(hwnd, &px, w, h)
            } else {
                let ok = copy_image(hwnd, &px, w, h);
                if !ok {
                    error(hwnd, "Không sao chép được, clipboard đang bị ứng dụng khác giữ.");
                }
                ok
            };
            if done {
                DestroyWindow(hwnd);
            }
        }
        _ => {}
    }
}

fn held(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            with(|e| {
                e.render(true);
                e.present(dc);
            });
            EndPaint(hwnd, &ps);
        }
        WM_SETCURSOR => {
            if let Some(c) = with(|e| e.cursor()) {
                SetCursor(LoadCursorW(null_mut(), c));
                return 1;
            }
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            let a = with(|e| e.down(x, y));
            if !matches!(a, Some(Act::Redraw | Act::None)) {
                ReleaseCapture();
            }
            act(hwnd, a);
        }
        WM_MOUSEMOVE => act(hwnd, with(|e| e.moved(x, y, held(VK_SHIFT)))),
        WM_LBUTTONUP => {
            ReleaseCapture();
            // Chốt theo đúng điểm nhả, không theo lần di chuyển gần nhất.
            act(hwnd, with(|e| {
                let m = e.moved(x, y, held(VK_SHIFT));
                let u = e.up();
                if u == Act::None { m } else { u }
            }));
        }
        WM_RBUTTONUP => act(hwnd, with(|e| e.right_click())),
        WM_KEYDOWN => act(hwnd, with(|e| e.key(wp as u16, held(VK_CONTROL), held(VK_SHIFT)))),
        WM_CHAR => act(hwnd, with(|e| e.char(wp as u16))),
        WM_DPICHANGED => {}
        WM_DESTROY => ED.with(|e| {
            if let Ok(mut e) = e.try_borrow_mut() {
                *e = None;
            }
        }),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

// ---------- Khay hệ thống ----------
unsafe fn make_icon() -> HICON {
    let Some(mut c) = Canvas::new(32, 32) else { return null_mut() };
    {
        let g = G::new(&c);
        g.disc(0xFF1E88E5, 15.5, 15.5, 15.0);
        g.rect(0xFFFFFFFF, 2.5, &rc(8, 10, 23, 21), false);
        g.disc(0xFFFFFFFF, 15.5, 15.5, 3.5);
    }
    // GDI+ vẽ qua HDC không giữ kênh alpha: tự đặt alpha theo hình tròn.
    for (i, p) in c.pixels().iter_mut().enumerate() {
        let (dx, dy) = ((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5);
        *p = if dx.hypot(dy) <= 15.0 { *p | 0xFF000000 } else { 0 };
    }
    let color = CreateBitmap(32, 32, 1, 32, c.pixels().as_ptr() as _);
    let mask = CreateBitmap(32, 32, 1, 1, [0u8; 128].as_ptr() as _);
    let icon = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color });
    DeleteObject(color);
    DeleteObject(mask);
    icon
}

unsafe fn tray(hwnd: HWND, op: NOTIFY_ICON_MESSAGE, info: &str) {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd;
    n.uID = 1;
    if op != NIM_DELETE {
        n.uFlags = NIF_INFO;
        copy_wide(&mut n.szInfoTitle, APP);
        copy_wide(&mut n.szInfo, info);
    }
    if op == NIM_ADD {
        n.uFlags |= NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = make_icon();
        copy_wide(&mut n.szTip, info);
    }
    Shell_NotifyIconW(op, &n);
    if !n.hIcon.is_null() {
        DestroyIcon(n.hIcon);
    }
}

unsafe fn autostart() -> bool {
    RegGetValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(RUN_VAL).as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == 0
}

unsafe fn toggle_autostart() {
    let (k, v) = (wide(RUN_KEY), wide(RUN_VAL));
    if autostart() {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr());
    } else if let Ok(exe) = std::env::current_exe() {
        let s = wide(&format!("\"{}\"", exe.display()));
        RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), REG_SZ, s.as_ptr() as _, s.len() as u32 * 2);
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    let m = CreatePopupMenu();
    AppendMenuW(m, MF_STRING, 1, wide("Chụp màn hình").as_ptr());
    AppendMenuW(m, MF_STRING, 5, wide("Mở thư mục ảnh").as_ptr());
    AppendMenuW(m, MF_STRING, 4, wide(&format!("Đổi thư mục lưu (Ctrl+S): {}", save_dir().display()).replace('&', "&&")).as_ptr());
    AppendMenuW(m, if autostart() { MF_CHECKED } else { MF_STRING }, 2, wide("Khởi động cùng Windows").as_ptr());
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    AppendMenuW(m, MF_STRING, 3, wide("Thoát").as_ptr());
    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null());
    DestroyMenu(m);
    match id {
        // Chờ menu tan hẳn rồi mới chụp.
        1 => {
            SetTimer(hwnd, 1, 250, None);
        }
        2 => toggle_autostart(),
        4 => choose_dir(hwnd),
        5 => open_dir(),
        3 => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY | WM_SHOOT => shoot(),
        WM_TIMER => {
            KillTimer(hwnd, 1);
            shoot();
        }
        WM_TRAY => match lp as u32 {
            WM_LBUTTONUP => {
                SetTimer(hwnd, 1, 100, None);
            }
            WM_RBUTTONUP => tray_menu(hwnd),
            NIN_BALLOONUSERCLICK if SAVED.with(|s| s.get()) => open_dir(),
            _ => {}
        },
        WM_DESTROY => {
            tray(hwnd, NIM_DELETE, "");
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

/// Bắt PrtSc bằng hook: RegisterHotKey có thể báo thành công mà Windows 11 vẫn không gửi phím về.
/// Chỉ xét đúng phím PrtSc không kèm phím bổ trợ, mọi phím khác cho qua ngay.
unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let mods = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    if code == HC_ACTION as i32
        && (*(lp as *const KBDLLHOOKSTRUCT)).vkCode == VK_SNAPSHOT as u32
        && !mods.iter().any(|&v| GetAsyncKeyState(v as i32) < 0)
    {
        if wp as u32 == WM_KEYDOWN {
            PostMessageW(FindWindowW(wide(CLS_MAIN).as_ptr(), null()), WM_SHOOT, 0, 0);
        }
        return 1;
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}

fn main() {
    unsafe {
        let cls = wide(CLS_MAIN);
        // Đã chạy sẵn: mở lại exe = chụp luôn.
        let running = FindWindowW(cls.as_ptr(), null());
        if !running.is_null() {
            AllowSetForegroundWindow(u32::MAX);
            PostMessageW(running, WM_SHOOT, 0, 0);
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        gdiplus_init();
        OleInitialize(null_mut()); // hộp thoại chọn thư mục cần OLE

        let inst = GetModuleHandleW(null());
        let over = wide(CLS_OVER);
        let mut wc: WNDCLASSW = zeroed();
        wc.hInstance = inst;
        wc.lpfnWndProc = Some(main_proc);
        wc.lpszClassName = cls.as_ptr();
        RegisterClassW(&wc);
        wc.lpfnWndProc = Some(overlay_proc);
        wc.lpszClassName = over.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(0, cls.as_ptr(), wide(APP).as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());

        let prt = !SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), inst, 0).is_null();
        let alt = RegisterHotKey(hwnd, 2, MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT, 0x41) != 0;
        tray(hwnd, NIM_ADD, match (prt, alt) {
            (true, true) => "Nhấn PrtSc hoặc Ctrl+Shift+A để chụp",
            (true, false) => "Nhấn PrtSc để chụp",
            (false, true) => "Nhấn Ctrl+Shift+A để chụp",
            _ => "Bấm vào biểu tượng này để chụp",
        });

        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_overwrites() {
        let d = std::env::temp_dir().join(format!("snapix-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(free_path(&d, "a"), d.join("a.png"));
        std::fs::write(d.join("a.png"), "").unwrap();
        assert_eq!(free_path(&d, "a"), d.join("a_2.png"));
        std::fs::write(d.join("a_2.png"), "").unwrap();
        assert_eq!(free_path(&d, "a"), d.join("a_3.png"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowStationW(n: *const u16, f: u32, a: u32, s: *const u8) -> HANDLE;
        fn SetProcessWindowStation(h: HANDLE) -> BOOL;
        fn CreateDesktopW(n: *const u16, d: *const u16, m: *const u8, f: u32, a: u32, s: *const u8) -> HANDLE;
        fn SetThreadDesktop(h: HANDLE) -> BOOL;
    }

    /// Chạy trong window station riêng nên không đụng clipboard của người dùng.
    /// Phải chạy một mình (đổi trạng thái cả tiến trình): cargo test -- --ignored
    #[test]
    #[ignore]
    fn clipboard_roundtrip() {
        unsafe {
            let ws = CreateWindowStationW(null(), 0, 0x37F, null());
            assert!(!ws.is_null() && SetProcessWindowStation(ws) != 0);
            let dk = CreateDesktopW(wide("t").as_ptr(), null(), null(), 0, 0x1FF, null());
            assert!(!dk.is_null() && SetThreadDesktop(dk) != 0);
            let hwnd = CreateWindowExW(0, wide("STATIC").as_ptr(), null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null());
            assert!(!hwnd.is_null());

            // Rộng lẻ để kiểm tra phần đệm cuối dòng.
            let px = [0x112233, 0x445566, 0x778899, 0xAA0000, 0x00BB00, 0x0000CC];
            assert!(copy_image(hwnd, &px, 3, 2));
            assert!(OpenClipboard(hwnd) != 0);
            let p = GlobalLock(GetClipboardData(8)) as *const u8;
            let bi = &*(p as *const BITMAPINFOHEADER);
            assert_eq!((bi.biWidth, bi.biHeight, bi.biBitCount), (3, 2, 24));
            let d = std::slice::from_raw_parts(p.add(40), 24);
            assert_eq!(d, [0, 0, 0xAA, 0, 0xBB, 0, 0xCC, 0, 0, 0, 0, 0, 0x33, 0x22, 0x11, 0x66, 0x55, 0x44, 0x99, 0x88, 0x77, 0, 0, 0]);
            CloseClipboard();
        }
    }
}