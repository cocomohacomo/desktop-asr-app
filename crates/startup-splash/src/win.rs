//! Win32 の窓。1 つのスレッドで作り、描き、閉じる。

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreateSolidBrush, DEFAULT_CHARSET, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FW_SEMIBOLD, FillRect, FrameRect,
    GetMonitorInfoW, HDC, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, UpdateWindow,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_DROPSHADOW, CreateWindowExW, DI_NORMAL, DefWindowProcW, DestroyWindow, DispatchMessageW,
    DrawIconEx, GetClientRect, GetCursorPos, GetMessageW, IDC_APPSTARTING, IMAGE_ICON,
    LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MSG, PostQuitMessage, RegisterClassW, SW_SHOW,
    SWP_NOZORDER, SetTimer, SetWindowPos, ShowWindow, WM_DESTROY, WM_ERASEBKGND, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::{SLOW_AFTER, Text, band};

/// 窓の大きさ（96 dpi）。
const WIDTH: i32 = 400;
const HEIGHT: i32 = 132;
/// 描き直しの間隔（ミリ秒）。閉じる合図もここで見る。
const FRAME_MS: u32 = 33;
/// `tauri-build` が実行ファイルに入れるアイコンの番号。
const APP_ICON: usize = 32_512;

/// 色（`0x00BBGGRR`）。画面の配色（tokens.css の明るいテーマ）に合わせる。
const PANEL: COLORREF = 0x00FF_FFFF;
const BORDER: COLORREF = 0x00D2_CAC4;
const TITLE: COLORREF = 0x0024_1F1C;
const BODY: COLORREF = 0x0072_675E;
const TRACK: COLORREF = 0x00FF_F2EE;
const ACCENT: COLORREF = 0x00E5_464F;

struct View {
    text: Text,
    started: Instant,
}

thread_local! {
    /// このスレッドの窓が描くもの（窓は 1 つだけ）。
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// 窓を出し、`done` が立つか `limit` を過ぎるまで動かす。
pub fn run(text: Text, limit: Duration, done: &AtomicBool) {
    let started = Instant::now();
    VIEW.set(Some(View { text, started }));
    let class = wide("VDocStartupSplash");
    let title = wide(&format!("{} — {}", text.name, text.status));
    // SAFETY: NULL は自分のモジュール。クラス名・題は呼び出しの間生きている。窓の手続きは
    // 下の `procedure` で、このスレッドからだけ呼ばれる。
    let window = unsafe {
        let instance = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(procedure),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_APPSTARTING),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        });
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            WIDTH,
            HEIGHT,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    };
    if window.is_null() {
        return;
    }
    place(window);
    // SAFETY: このスレッドが作った、生きている窓。
    unsafe {
        ShowWindow(window, SW_SHOW);
        UpdateWindow(window);
        if SetTimer(window, 1, FRAME_MS, None) == 0 {
            // 閉じる合図を見られないので、出したままにしない。
            DestroyWindow(window);
        }
    }
    let mut message = MSG::default();
    // SAFETY: `message` は書ける。0 は終了、-1 は失敗。
    while unsafe { GetMessageW(&raw mut message, null_mut(), 0, 0) } > 0 {
        if message.message == WM_TIMER
            && (done.load(Ordering::Acquire) || started.elapsed() >= limit)
        {
            // SAFETY: このスレッドが作った窓。WM_DESTROY で繰り返しを抜ける。
            unsafe { DestroyWindow(window) };
            continue;
        }
        // SAFETY: GetMessageW が書いた内容をそのまま渡す。
        unsafe { DispatchMessageW(&raw const message) };
    }
}

/// カーソルのある画面の中央に、その画面の拡大率で置く。
fn place(window: HWND) {
    let mut cursor = POINT::default();
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..MONITORINFO::default()
    };
    // SAFETY: 渡すのは生きている書ける変数と、このスレッドの窓。
    unsafe {
        GetCursorPos(&raw mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY);
        if GetMonitorInfoW(monitor, &raw mut info) == 0 {
            return;
        }
        let area = info.rcWork;
        // 先に目的の画面へ移してから、その画面の拡大率で大きさを決める。
        SetWindowPos(
            window,
            null_mut(),
            area.left,
            area.top,
            WIDTH,
            HEIGHT,
            SWP_NOZORDER,
        );
        let (width, height) = (scaled(window, WIDTH), scaled(window, HEIGHT));
        SetWindowPos(
            window,
            null_mut(),
            area.left + (area.right - area.left - width) / 2,
            area.top + (area.bottom - area.top - height) / 2,
            width,
            height,
            SWP_NOZORDER,
        );
    }
}

fn scaled(window: HWND, size: i32) -> i32 {
    // SAFETY: 生きている窓。失敗は 0。
    let dpi = unsafe { GetDpiForWindow(window) };
    let dpi = i32::try_from(dpi).ok().filter(|d| *d > 0).unwrap_or(96);
    size * dpi / 96
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            paint(window);
            0
        }
        // 背景は WM_PAINT でまとめて描く（ちらつかせない）。
        WM_ERASEBKGND => 1,
        WM_TIMER => {
            // SAFETY: 呼ばれた窓。NULL は全体。
            unsafe { InvalidateRect(window, null(), 0) };
            0
        }
        WM_DESTROY => {
            // SAFETY: 引数だけの呼び出し。
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: 受け取った引数をそのまま既定の処理へ渡す。
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// 裏の画像に描いてから写す。
fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let mut area = RECT::default();
    // SAFETY: WM_PAINT の中で、呼ばれた窓に対して BeginPaint / EndPaint を対で呼ぶ。
    // 作った DC と画像はこの中で選び直してから消す。
    unsafe {
        let screen = BeginPaint(window, &raw mut paint);
        GetClientRect(window, &raw mut area);
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
        let previous = SelectObject(memory, bitmap);
        VIEW.with_borrow(|view| {
            if let Some(view) = view {
                draw(window, memory, area, view);
            }
        });
        BitBlt(screen, 0, 0, area.right, area.bottom, memory, 0, 0, SRCCOPY);
        SelectObject(memory, previous);
        DeleteObject(bitmap);
        DeleteDC(memory);
        EndPaint(window, &raw const paint);
    }
}

fn draw(window: HWND, dc: HDC, area: RECT, view: &View) {
    let px = |size: i32| scaled(window, size);
    fill(dc, area, PANEL);
    // SAFETY: 生きている DC と、ここで作って消すブラシ・共有のアイコン。
    unsafe {
        let brush = CreateSolidBrush(BORDER);
        FrameRect(dc, &raw const area, brush);
        DeleteObject(brush);
        SetBkMode(dc, i32::try_from(TRANSPARENT).unwrap_or(1));
    }
    let left = if icon(dc, px(24), px(22), px(40)) {
        px(80)
    } else {
        px(24)
    };
    let row = |top: i32, bottom: i32| RECT {
        left,
        top: px(top),
        right: area.right - px(24),
        bottom: px(bottom),
    };
    line(dc, view.text.name, row(18, 44), px(20), true, TITLE);
    line(dc, view.text.status, row(44, 66), px(14), false, BODY);
    let elapsed = view.started.elapsed();
    let track = RECT {
        left: px(24),
        top: px(80),
        right: area.right - px(24),
        bottom: px(84),
    };
    fill(dc, track, TRACK);
    let (from, to) = band(track.right - track.left, elapsed);
    let moving = RECT {
        left: track.left + from,
        right: track.left + to,
        ..track
    };
    fill(dc, moving, ACCENT);
    if elapsed >= SLOW_AFTER {
        let row = RECT {
            left: px(24),
            ..row(94, 116)
        };
        line(dc, view.text.slow, row, px(12), false, BODY);
    }
}

/// アプリのアイコンを描く。無ければ `false`。
fn icon(dc: HDC, left: i32, top: i32, size: i32) -> bool {
    // SAFETY: 番号で自分の実行ファイルの資源を読み、描いてから消す。
    unsafe {
        let icon = LoadImageW(
            GetModuleHandleW(null()),
            APP_ICON as *const u16,
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        );
        if icon.is_null() {
            return false;
        }
        let drawn = DrawIconEx(dc, left, top, icon, size, size, 0, null_mut(), DI_NORMAL) != 0;
        windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
        drawn
    }
}

fn fill(dc: HDC, area: RECT, color: COLORREF) {
    // SAFETY: 生きている DC と、ここで作って消すブラシ。
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &raw const area, brush);
        DeleteObject(brush);
    }
}

fn line(dc: HDC, text: &str, mut area: RECT, height: i32, bold: bool, color: COLORREF) {
    let face = wide("Yu Gothic UI");
    let text: Vec<u16> = text.encode_utf16().collect();
    let weight = if bold { FW_SEMIBOLD } else { FW_NORMAL };
    // SAFETY: 書体名は終端つき、本文は長さつき。書体は選び直してから消す。
    unsafe {
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            i32::try_from(weight).unwrap_or(400),
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            0,
            0,
            u32::from(CLEARTYPE_QUALITY),
            0,
            face.as_ptr(),
        );
        let previous = SelectObject(dc, font);
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            text.as_ptr(),
            i32::try_from(text.len()).unwrap_or(0),
            &raw mut area,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(dc, previous);
        DeleteObject(font);
    }
}
