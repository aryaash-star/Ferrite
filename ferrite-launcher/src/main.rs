#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod mc_sources;

#[cfg(target_os = "windows")]
mod win_visibility {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::OnceLock;

    const WM_TRAY: u32 = 0x8000 + 42;
    const WM_LBUTTONUP: isize = 0x0202;
    const WM_LBUTTONDBLCLK: isize = 0x0203;
    const WM_RBUTTONUP: isize = 0x0205;
    const WM_CONTEXTMENU: isize = 0x007B;
    const WM_DESTROY: u32 = 0x0002;
    const WM_NULL: u32 = 0x0000;

    const NIM_ADD: u32 = 0x00000000;
    const NIM_DELETE: u32 = 0x00000002;
    const NIF_MESSAGE: u32 = 0x00000001;
    const NIF_ICON: u32 = 0x00000002;
    const NIF_TIP: u32 = 0x00000004;

    const ID_TRAY_OPEN: usize = 1001;
    const ID_TRAY_EXIT: usize = 1002;

    static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
    static LAUNCHER_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_ACTIVE: AtomicBool = AtomicBool::new(false);
    static LAUNCHER_HIDDEN: AtomicBool = AtomicBool::new(false);
    static SAW_VISIBLE: AtomicBool = AtomicBool::new(false);
    static WANT_RESTORE: AtomicBool = AtomicBool::new(false);
    static WANT_EXIT: AtomicBool = AtomicBool::new(false);
    static EGUI_CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        h_wnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: isize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentThreadId() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(isize, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(h_wnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn GetWindowTextW(h_wnd: isize, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn IsWindow(h_wnd: isize) -> i32;
        fn IsWindowVisible(h_wnd: isize) -> i32;
        fn IsIconic(h_wnd: isize) -> i32;
        fn GetForegroundWindow() -> isize;
        fn ShowWindow(h_wnd: isize, n_cmd_show: i32) -> i32;
        fn BringWindowToTop(h_wnd: isize) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
        fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
        fn PostMessageW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: isize,
            h_menu: isize,
            h_instance: isize,
            lp_param: *const core::ffi::c_void,
        ) -> isize;
        fn DefWindowProcW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(lp_msg: *mut Msg, h_wnd: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn CreateIcon(
            h_instance: isize,
            n_width: i32,
            n_height: i32,
            c_planes: u8,
            c_bits_pixel: u8,
            lpb_and_bits: *const u8,
            lpb_xor_bits: *const u8,
        ) -> isize;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(h_menu: isize, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn TrackPopupMenu(
            h_menu: isize,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: isize,
            prc_rect: *const core::ffi::c_void,
        ) -> i32;
        fn DestroyMenu(h_menu: isize) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> i32;
    }

    fn build_ferrite_hicon() -> isize {
        let png_bytes = include_bytes!("../assets/ferrite_icon.png");
        let Ok(dyn_img) = image::load_from_memory(png_bytes) else {
            return 0;
        };
        let resized = image::imageops::resize(
            &dyn_img.to_rgba8(),
            32,
            32,
            image::imageops::FilterType::Lanczos3,
        );
        let (w, h) = (32usize, 32usize);
        let mut bgra = Vec::with_capacity(w * h * 4);
        let mut and_mask = vec![0u8; (w / 8) * h];
        for (i, px) in resized.pixels().enumerate() {
            let [r, g, b, a] = px.0;
            bgra.extend_from_slice(&[b, g, r, a]);
            if a < 128 {
                and_mask[i / 8] |= 1 << (7 - (i % 8));
            }
        }
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            CreateIcon(
                hinst,
                w as i32,
                h as i32,
                1,
                32,
                and_mask.as_ptr(),
                bgra.as_ptr(),
            )
        }
    }

    fn make_nid(hwnd: isize, hicon: isize, with_tip: bool) -> NotifyIconDataW {
        let mut nid: NotifyIconDataW = unsafe { core::mem::zeroed() };
        nid.cb_size = core::mem::size_of::<NotifyIconDataW>() as u32;
        nid.h_wnd = hwnd;
        nid.u_id = 1;
        nid.u_flags = NIF_MESSAGE | NIF_ICON | if with_tip { NIF_TIP } else { 0 };
        nid.u_callback_message = WM_TRAY;
        nid.h_icon = hicon;
        if with_tip {
            for (dst, src) in nid.sz_tip.iter_mut().zip("Ferrite Launcher".encode_utf16()) {
                *dst = src;
            }
        }
        nid
    }

    struct EnumCtx {
        target_pid: u32,
        tray_hwnd: isize,
        found: isize,
    }

    unsafe extern "system" fn enum_windows_cb(hwnd: isize, l_param: isize) -> i32 {
        let ctx = unsafe { &mut *(l_param as *mut EnumCtx) };
        if hwnd == ctx.tray_hwnd {
            return 1;
        }
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != ctx.target_pid {
            return 1;
        }
        let mut buf = [0u16; 64];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len > 0 && String::from_utf16_lossy(&buf[..len as usize]) == "Ferrite" {
            ctx.found = hwnd;
            return 0;
        }
        1
    }

    pub fn resolve_launcher_hwnd() -> isize {
        let cached = LAUNCHER_HWND.load(Ordering::SeqCst);
        if cached != 0 && unsafe { IsWindow(cached) } != 0 {
            return cached;
        }
        let mut ctx = EnumCtx {
            target_pid: unsafe { GetCurrentProcessId() },
            tray_hwnd: TRAY_HWND.load(Ordering::SeqCst),
            found: 0,
        };
        unsafe {
            EnumWindows(enum_windows_cb, (&mut ctx as *mut EnumCtx) as isize);
        }
        if ctx.found != 0 {
            LAUNCHER_HWND.store(ctx.found, Ordering::SeqCst);
        }
        ctx.found
    }

    pub fn capture_launcher_hwnd() {
        let hwnd = resolve_launcher_hwnd();
        if hwnd != 0
            && !LAUNCHER_HIDDEN.load(Ordering::SeqCst)
            && unsafe { IsWindowVisible(hwnd) } != 0
        {
            SAW_VISIBLE.store(true, Ordering::SeqCst);
        }
    }

    pub fn is_launcher_hidden() -> bool {
        if LAUNCHER_HIDDEN.load(Ordering::SeqCst) || TRAY_ACTIVE.load(Ordering::SeqCst) {
            return true;
        }
        let hwnd = LAUNCHER_HWND.load(Ordering::SeqCst);
        if hwnd == 0 || unsafe { IsWindow(hwnd) } == 0 {
            return false;
        }
        unsafe {
            if IsIconic(hwnd) != 0 {
                return true;
            }
            SAW_VISIBLE.load(Ordering::SeqCst) && IsWindowVisible(hwnd) == 0
        }
    }

    fn restore_from_tray() {
        WANT_RESTORE.store(true, Ordering::SeqCst);
        set_launcher_visible(true);
        if let Some(ctx) = EGUI_CTX.get() {
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: isize,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        if msg == WM_TRAY {
            let event = l_param & 0xFFFF;
            if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                restore_from_tray();
            } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                unsafe {
                    let menu = CreatePopupMenu();
                    if menu != 0 {
                        let open_lbl: Vec<u16> = "Open Ferrite Launcher\0".encode_utf16().collect();
                        let exit_lbl: Vec<u16> = "Quit Ferrite Launcher\0".encode_utf16().collect();
                        AppendMenuW(menu, 0, ID_TRAY_OPEN, open_lbl.as_ptr());
                        AppendMenuW(menu, 0, ID_TRAY_EXIT, exit_lbl.as_ptr());
                        let mut pt = Point { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(menu, 0x0100 | 0x0002, pt.x, pt.y, 0, hwnd, std::ptr::null());
                        PostMessageW(hwnd, WM_NULL, 0, 0);
                        DestroyMenu(menu);
                        if cmd as usize == ID_TRAY_OPEN {
                            restore_from_tray();
                        } else if cmd as usize == ID_TRAY_EXIT {
                            WANT_EXIT.store(true, Ordering::SeqCst);
                            set_launcher_visible(true);
                            if let Some(ctx) = EGUI_CTX.get() {
                                ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
                                ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Visible(true));
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            }
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
    }

    pub fn init_tray(ctx: &eframe::egui::Context) {
        let _ = EGUI_CTX.set(ctx.clone());
        if TRAY_HWND.load(Ordering::SeqCst) != 0 {
            return;
        }
        std::thread::Builder::new()
            .name("ferrite-tray".into())
            .spawn(|| unsafe {
                let hinst = GetModuleHandleW(std::ptr::null());
                let class_name: Vec<u16> = "FerriteTrayWndClass\0".encode_utf16().collect();
                let wc = WndClassW {
                    style: 0,
                    lpfn_wnd_proc: tray_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: 0,
                    h_cursor: 0,
                    hbr_background: 0,
                    lpsz_menu_name: std::ptr::null(),
                    lpsz_class_name: class_name.as_ptr(),
                };
                RegisterClassW(&wc);
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    hinst,
                    std::ptr::null(),
                );
                if hwnd == 0 {
                    return;
                }
                let hicon = build_ferrite_hicon();
                TRAY_ICON.store(hicon, Ordering::SeqCst);
                TRAY_HWND.store(hwnd, Ordering::SeqCst);
                let mut msg: Msg = core::mem::zeroed();
                while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                    if msg.message == WM_DESTROY {
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .ok();
    }

    pub fn set_tray_visible(show: bool) {
        let hwnd = TRAY_HWND.load(Ordering::SeqCst);
        let hicon = TRAY_ICON.load(Ordering::SeqCst);
        if hwnd == 0 {
            return;
        }
        let currently = TRAY_ACTIVE.load(Ordering::SeqCst);
        if show && !currently {
            let nid = make_nid(hwnd, hicon, true);
            unsafe {
                if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                    TRAY_ACTIVE.store(true, Ordering::SeqCst);
                }
            }
        } else if !show && currently {
            let nid = make_nid(hwnd, hicon, false);
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            TRAY_ACTIVE.store(false, Ordering::SeqCst);
        }
    }

    pub fn take_restore_requested() -> bool {
        WANT_RESTORE.swap(false, Ordering::SeqCst)
    }

    pub fn take_exit_requested() -> bool {
        WANT_EXIT.swap(false, Ordering::SeqCst)
    }

    pub fn set_launcher_visible(visible: bool) {
        LAUNCHER_HIDDEN.store(!visible, Ordering::SeqCst);
        let hwnd = resolve_launcher_hwnd();
        if hwnd == 0 {
            return;
        }
        unsafe {
            if visible {
                set_tray_visible(false);
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, 9);
                } else {
                    ShowWindow(hwnd, 5);
                }
                SAW_VISIBLE.store(true, Ordering::SeqCst);
                let fg = GetForegroundWindow();
                let cur_tid = GetCurrentThreadId();
                let fg_tid = if fg != 0 {
                    GetWindowThreadProcessId(fg, std::ptr::null_mut())
                } else {
                    0
                };
                let target_tid = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
                let attached_fg =
                    fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
                let attached_target = target_tid != 0
                    && target_tid != cur_tid
                    && target_tid != fg_tid
                    && AttachThreadInput(cur_tid, target_tid, 1) != 0;
                BringWindowToTop(hwnd);
                SetForegroundWindow(hwnd);
                if attached_target {
                    AttachThreadInput(cur_tid, target_tid, 0);
                }
                if attached_fg {
                    AttachThreadInput(cur_tid, fg_tid, 0);
                }
                // Wake winit's message loop immediately even if it was paused while SW_HIDE
                PostMessageW(hwnd, WM_NULL, 0, 0);
            } else {
                ShowWindow(hwnd, 0);
                set_tray_visible(true);
            }
        }
    }
}

use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};

const MANIFEST_URL: &str = "https://ferritecloudmc.blob.core.windows.net/ferrite/manifest.json";
const TRUSTED_MANIFEST_HOST: &str = "ferritecloudmc.blob.core.windows.net";
const CLIENT_EXE_NAME: &str = "ferrite-client.exe";
const PREPARE_EXE_NAME: &str = "ferrite-prepare.exe";
static TMP_FILE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Debug, Clone, Deserialize)]
struct RemoteAsset {
    url: String,
    sha256: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
struct RemoteManifest {
    #[serde(default)]
    launcher: Option<RemoteAsset>,
    #[serde(default)]
    client: Option<RemoteAsset>,
    #[serde(default)]
    prepare: Option<RemoteAsset>,
}

fn validate_download_url(url: &str, allowed_host: &str) -> Result<()> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| anyhow::anyhow!("download URL must use https://: {url}"))?;
    let authority_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        bail!("download URL is missing host: {url}");
    }
    if authority.contains('@') {
        bail!("download URL must not contain userinfo: {url}");
    }
    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if port != "443" {
                bail!("download URL uses disallowed port '{port}': {url}");
            }
            h
        }
        None => authority,
    };
    if !host.eq_ignore_ascii_case(allowed_host) {
        bail!("download URL host '{host}' is not allowed (expected '{allowed_host}')");
    }
    Ok(())
}

fn validate_sha256_hex(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid SHA-256 hex digest (expected 64 hex chars)");
    }
    Ok(trimmed.to_ascii_lowercase())
}

struct DownloadTempGuard {
    path: PathBuf,
    armed: bool,
}

impl DownloadTempGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for DownloadTempGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn unique_tmp_path_beside(dest: &Path) -> Result<PathBuf> {
    let parent = dest
        .parent()
        .ok_or_else(|| anyhow::anyhow!("destination has no parent directory: {}", dest.display()))?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download");
    let seq = TMP_FILE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(parent.join(format!("{name}.{}.{seq}.tmp", std::process::id())))
}

fn map_rename_error(dest: &Path, err: io::Error) -> anyhow::Error {
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("binary");
    if err.kind() == io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(5) | Some(32))
    {
        anyhow::anyhow!("Close Ferrite before updating {name} ({err})")
    } else {
        anyhow::anyhow!("Failed replacing {name}: {err}")
    }
}

fn stream_verify_and_install(
    mut reader: impl Read,
    dest: &Path,
    expected_sha256: &str,
    expected_size: Option<u64>,
    content_length: Option<u64>,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<()> {
    use sha2::{Digest, Sha256};

    let expected = validate_sha256_hex(expected_sha256)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = unique_tmp_path_beside(dest)?;
    let mut guard = DownloadTempGuard::new(tmp_path.clone());

    let mut out = File::create(&tmp_path)
        .with_context(|| format!("creating temp file {}", tmp_path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut bytes_done: u64 = 0;
    let total = content_length.or(expected_size);

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        bytes_done = bytes_done
            .checked_add(n as u64)
            .ok_or_else(|| anyhow::anyhow!("download size overflow"))?;
        if let Some(max_sz) = expected_size
            && bytes_done > max_sz
        {
            bail!("download exceeded expected size ({bytes_done} > {max_sz} bytes)");
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        on_progress(bytes_done, total);
    }

    if bytes_done == 0 {
        bail!("downloaded stream is empty (0 bytes)");
    }
    if let Some(exp_sz) = expected_size
        && bytes_done != exp_sz
    {
        bail!("download truncated or size mismatch ({bytes_done} != {exp_sz} bytes)");
    }

    let got_sha256 = format!("{:x}", hasher.finalize());
    if got_sha256 != expected {
        bail!("SHA-256 mismatch: expected {expected}, got {got_sha256}");
    }

    out.flush()?;
    drop(out);

    fs::rename(&tmp_path, dest).map_err(|e| map_rename_error(dest, e))?;
    guard.disarm();
    Ok(())
}

fn make_ureq_agent(connect_secs: u64, read_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(connect_secs))
        .timeout_read(Duration::from_secs(read_secs))
        .build()
}

fn fetch_remote_manifest() -> Result<RemoteManifest> {
    validate_download_url(MANIFEST_URL, TRUSTED_MANIFEST_HOST)?;
    let agent = make_ureq_agent(5, 10);
    let resp = agent
        .get(MANIFEST_URL)
        .call()
        .context("could not reach Ferrite update server")?;
    validate_download_url(resp.get_url(), TRUSTED_MANIFEST_HOST)?;
    let body = resp.into_string()?;
    let manifest: RemoteManifest =
        serde_json::from_str(body.trim_start_matches('\u{feff}')).context("invalid manifest.json")?;
    Ok(manifest)
}

fn download_asset_verified(
    asset: &RemoteAsset,
    dest: &Path,
    label: &str,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<()> {
    validate_download_url(&asset.url, TRUSTED_MANIFEST_HOST)?;
    let expected = validate_sha256_hex(&asset.sha256)?;
    let agent = make_ureq_agent(10, 60);
    let resp = agent
        .get(&asset.url)
        .call()
        .with_context(|| format!("downloading {label}"))?;
    validate_download_url(resp.get_url(), TRUSTED_MANIFEST_HOST)?;
    let content_length = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    stream_verify_and_install(
        resp.into_reader(),
        dest,
        &expected,
        asset.size,
        content_length,
        &mut on_progress,
    )
    .with_context(|| format!("installing {label}"))
}

fn sweep_stale_tmp_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("tmp") {
            let _ = fs::remove_file(&p);
        }
    }
}

fn resolve_client_exe_in(exe_dir: Option<&Path>, root: &Path, exe_name: &str) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let sibling = dir.join(exe_name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    let managed = root.join(exe_name);
    if managed.is_file() {
        return Some(managed);
    }
    None
}

fn resolve_client_exe(root: &Path, exe_name: &str) -> Option<PathBuf> {
    let current = env::current_exe().ok();
    let exe_dir = current.as_deref().and_then(Path::parent);
    resolve_client_exe_in(exe_dir, root, exe_name)
}

#[derive(Clone, Debug, Default)]
struct ManualUpdateState {
    checking: bool,
    updating: bool,
    has_launcher_update: bool,
    has_client_update: bool,
    has_prepare_update: bool,
    status: String,
    is_error: bool,
}

fn manual_update_state() -> &'static Mutex<ManualUpdateState> {
    static STATE: std::sync::OnceLock<Mutex<ManualUpdateState>> = std::sync::OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ManualUpdateState::default()))
}

fn asset_needs_update(expected_sha256: &str, local_path: &Path) -> Result<bool> {
    let expected = validate_sha256_hex(expected_sha256)?;
    if !local_path.is_file() {
        return Ok(true);
    }
    match file_sha256_hex(local_path) {
        Ok(got) => Ok(!got.eq_ignore_ascii_case(&expected)),
        Err(_) => Ok(true),
    }
}

fn apply_launcher_update(url: &str, sha256: &str, size: Option<u64>) -> Result<()> {
    let current_exe = env::current_exe()?;
    let expected = validate_sha256_hex(sha256)?;
    validate_download_url(url, TRUSTED_MANIFEST_HOST)?;

    let mut old_os = current_exe.clone().into_os_string();
    old_os.push(".old");
    let old_exe = PathBuf::from(old_os);
    let _ = fs::remove_file(&old_exe);

    let tmp_exe = unique_tmp_path_beside(&current_exe)?;
    let mut guard = DownloadTempGuard::new(tmp_exe.clone());
    let dl_agent = make_ureq_agent(10, 60);
    let dl_resp = dl_agent.get(url).call()?;
    validate_download_url(dl_resp.get_url(), TRUSTED_MANIFEST_HOST)?;
    let content_length = dl_resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    let staged_target = tmp_exe.with_extension("staged");
    if let Err(e) = stream_verify_and_install(
        dl_resp.into_reader(),
        &staged_target,
        &expected,
        size,
        content_length,
        |_, _| {},
    ) {
        let _ = fs::remove_file(&staged_target);
        return Err(e);
    }
    guard.disarm();

    if let Err(e) = fs::rename(&current_exe, &old_exe) {
        let _ = fs::remove_file(&staged_target);
        return Err(e.into());
    }
    if let Err(e) = fs::rename(&staged_target, &current_exe) {
        let _ = fs::rename(&old_exe, &current_exe);
        let _ = fs::remove_file(&staged_target);
        return Err(e.into());
    }

    Command::new(&current_exe)
        .args(env::args_os().skip(1))
        .spawn()?;
    std::process::exit(0);
}

fn start_manual_update_check(root: PathBuf, ctx: egui::Context) {
    if let Ok(mut s) = manual_update_state().lock() {
        if s.checking || s.updating {
            return;
        }
        s.checking = true;
        s.is_error = false;
        s.status = "Checking for updates...".to_string();
    } else {
        return;
    }
    ctx.request_repaint();

    thread::spawn(move || {
        let manifest = match fetch_remote_manifest() {
            Ok(m) => m,
            Err(e) => {
                if let Ok(mut s) = manual_update_state().lock() {
                    s.checking = false;
                    s.is_error = true;
                    s.status = format!("Check failed: {e}");
                }
                ctx.request_repaint();
                return;
            }
        };

        let mut has_launcher = false;
        let mut has_client = false;
        let mut has_prepare = false;
        let mut updates: Vec<&str> = Vec::new();
        let mut notes: Vec<String> = Vec::new();

        if let Some(launcher) = &manifest.launcher {
            match env::current_exe()
                .map_err(Into::into)
                .and_then(|exe| asset_needs_update(&launcher.sha256, &exe))
            {
                Ok(true) => {
                    has_launcher = true;
                    updates.push("launcher");
                }
                Ok(false) => {}
                Err(e) => notes.push(format!("launcher: {e}")),
            }
        }

        let client_dest = root.join(CLIENT_EXE_NAME);
        if let Some(client) = &manifest.client {
            let needs = if client_dest.is_file() {
                asset_needs_update(&client.sha256, &client_dest)
            } else {
                Ok(resolve_client_exe(&root, CLIENT_EXE_NAME).is_none())
            };
            match needs {
                Ok(true) => {
                    has_client = true;
                    updates.push("client");
                }
                Ok(false) => {}
                Err(e) => notes.push(format!("client: {e}")),
            }
        }

        let prepare_dest = root.join(PREPARE_EXE_NAME);
        if let Some(prepare) = &manifest.prepare {
            match asset_needs_update(&prepare.sha256, &prepare_dest) {
                Ok(true) => {
                    has_prepare = true;
                    updates.push("prepare");
                }
                Ok(false) => {}
                Err(e) => notes.push(format!("prepare: {e}")),
            }
        }

        if let Ok(mut s) = manual_update_state().lock() {
            s.checking = false;
            s.has_launcher_update = has_launcher;
            s.has_client_update = has_client;
            s.has_prepare_update = has_prepare;
            if !updates.is_empty() {
                s.is_error = false;
                s.status = format!("Update available: {}", updates.join(", "));
            } else if !notes.is_empty() {
                s.is_error = true;
                s.status = format!("Check warning: {}", notes.join(" · "));
            } else {
                s.is_error = false;
                s.status = "Up to date.".to_string();
            }
        }
        ctx.request_repaint();
    });
}

fn start_manual_update_apply(
    root: PathBuf,
    bin_sync: Arc<Mutex<BinarySyncState>>,
    ctx: egui::Context,
) {
    let (want_cp, want_launcher) = match manual_update_state().lock() {
        Ok(mut s) => {
            if s.checking || s.updating {
                return;
            }
            let cp = s.has_client_update || s.has_prepare_update;
            let l = s.has_launcher_update;
            if !cp && !l {
                return;
            }
            s.updating = true;
            s.is_error = false;
            s.status = "Preparing update...".to_string();
            (cp, l)
        }
        Err(_) => return,
    };
    ctx.request_repaint();

    thread::spawn(move || {
        if want_cp {
            let started = match bin_sync.lock() {
                Ok(mut s) => {
                    if s.active {
                        false
                    } else {
                        s.active = true;
                        s.failed = false;
                        s.is_error = false;
                        s.message = "Updating binaries...".to_string();
                        true
                    }
                }
                Err(_) => false,
            };
            if !started {
                if let Ok(mut s) = manual_update_state().lock() {
                    s.updating = false;
                    s.is_error = true;
                    s.status = "Another sync is already running.".to_string();
                }
                ctx.request_repaint();
                return;
            }

            run_binary_sync(root, true, false, Arc::clone(&bin_sync), ctx.clone());

            let (failed, msg) = bin_sync
                .lock()
                .map(|s| (s.failed, s.message.clone()))
                .unwrap_or((true, "Sync state lock error".to_string()));
            let soft_fail = msg.to_lowercase().contains("failed");

            if failed || (want_launcher && soft_fail) {
                if let Ok(mut s) = manual_update_state().lock() {
                    s.updating = false;
                    s.is_error = true;
                    s.status = if msg.is_empty() {
                        "Binary update failed.".to_string()
                    } else {
                        msg
                    };
                }
                ctx.request_repaint();
                return;
            }

            if !want_launcher {
                if let Ok(mut s) = manual_update_state().lock() {
                    s.updating = false;
                    if !soft_fail {
                        s.has_client_update = false;
                        s.has_prepare_update = false;
                    }
                    s.is_error = soft_fail;
                    s.status = if msg.is_empty() {
                        "Up to date.".to_string()
                    } else {
                        msg
                    };
                }
                ctx.request_repaint();
                return;
            }
        }

        if want_launcher {
            if let Ok(mut s) = manual_update_state().lock() {
                s.status = "Updating FerriteLauncher.exe...".to_string();
                s.is_error = false;
            }
            ctx.request_repaint();

            match fetch_remote_manifest() {
                Ok(manifest) => {
                    if let Some(launcher) = manifest.launcher {
                        if let Err(e) =
                            apply_launcher_update(&launcher.url, &launcher.sha256, launcher.size)
                        {
                            if let Ok(mut s) = manual_update_state().lock() {
                                s.updating = false;
                                s.is_error = true;
                                s.status = format!("Launcher update failed: {e}");
                            }
                            ctx.request_repaint();
                        }
                    } else {
                        if let Ok(mut s) = manual_update_state().lock() {
                            s.updating = false;
                            s.has_launcher_update = false;
                            s.is_error = true;
                            s.status = "Manifest has no launcher entry.".to_string();
                        }
                        ctx.request_repaint();
                    }
                }
                Err(e) => {
                    if let Ok(mut s) = manual_update_state().lock() {
                        s.updating = false;
                        s.is_error = true;
                        s.status = format!("Launcher update check failed: {e}");
                    }
                    ctx.request_repaint();
                }
            }
        }
    });
}

#[derive(Clone, Debug, Default)]
struct BinarySyncState {
    active: bool,
    client_replacing: bool,
    client_ready: bool,
    failed: bool,
    message: String,
    is_error: bool,
}

fn format_progress_message(label: &str, bytes_done: u64, total: Option<u64>) -> String {
    let mb = bytes_done as f64 / (1024.0 * 1024.0);
    if let Some(tot) = total
        && tot > 0
    {
        let tot_mb = tot as f64 / (1024.0 * 1024.0);
        let pct = ((bytes_done as f64 / tot as f64) * 100.0).min(100.0);
        format!("Downloading {label}: {mb:.1} / {tot_mb:.1} MB ({pct:.0}%)")
    } else {
        format!("Downloading {label}: {mb:.1} MB")
    }
}

fn run_binary_sync(
    root: PathBuf,
    manual_client_install: bool,
    no_self_update: bool,
    state: Arc<Mutex<BinarySyncState>>,
    ctx: egui::Context,
) {
    let set_status = |msg: String, is_err: bool| {
        if let Ok(mut s) = state.lock() {
            s.message = msg;
            s.is_error = is_err;
        }
        ctx.request_repaint();
    };

    let client_dest = root.join(CLIENT_EXE_NAME);
    let prepare_dest = root.join(PREPARE_EXE_NAME);
    let initial_client_exists = resolve_client_exe(&root, CLIENT_EXE_NAME).is_some();

    let manifest = match fetch_remote_manifest() {
        Ok(m) => m,
        Err(e) => {
            if let Ok(mut s) = state.lock() {
                s.active = false;
                s.client_replacing = false;
                s.client_ready = initial_client_exists;
                s.failed = !initial_client_exists;
                if initial_client_exists {
                    s.message = format!("Offline: using existing client ({e})");
                    s.is_error = false;
                } else {
                    s.message = format!("Client download failed: {e}");
                    s.is_error = true;
                }
            }
            ctx.request_repaint();
            return;
        }
    };

    let mut notes: Vec<String> = Vec::new();
    let mut fatal_error: Option<String> = None;

    // 1. Client binary (ferrite-client.exe)
    if let Some(client_asset) = &manifest.client {
        let managed_exists = client_dest.is_file();
        let any_exists = resolve_client_exe(&root, CLIENT_EXE_NAME).is_some();
        let need_fetch = if !any_exists {
            true
        } else if managed_exists && !no_self_update {
            match (
                validate_sha256_hex(&client_asset.sha256),
                file_sha256_hex(&client_dest),
            ) {
                (Ok(exp), Ok(got)) => !got.eq_ignore_ascii_case(&exp),
                (Ok(_), Err(_)) => true,
                (Err(e), _) => {
                    notes.push(format!("Invalid manifest client SHA-256: {e}"));
                    false
                }
            }
        } else {
            false
        };

        if need_fetch && (manual_client_install || !any_exists || !no_self_update) {
            if let Ok(mut s) = state.lock() {
                s.client_replacing = any_exists;
                s.message = if any_exists {
                    "Updating ferrite-client.exe...".to_string()
                } else {
                    "Downloading ferrite-client.exe...".to_string()
                };
                s.is_error = false;
            }
            ctx.request_repaint();

            let mut last_ui = Instant::now();
            let dl_res = download_asset_verified(
                client_asset,
                &client_dest,
                CLIENT_EXE_NAME,
                |done, total| {
                    if last_ui.elapsed() >= Duration::from_millis(100) {
                        set_status(format_progress_message(CLIENT_EXE_NAME, done, total), false);
                        last_ui = Instant::now();
                    }
                },
            );
            if let Ok(mut s) = state.lock() {
                s.client_replacing = false;
            }
            match dl_res {
                Ok(()) => notes.push(if any_exists {
                    "Updated ferrite-client.exe".to_string()
                } else {
                    "Installed ferrite-client.exe".to_string()
                }),
                Err(e) => {
                    if !any_exists {
                        fatal_error = Some(format!("Client install failed: {e}"));
                    } else {
                        notes.push(format!("Client update failed: {e}"));
                    }
                }
            }
        }
    } else if !initial_client_exists {
        fatal_error = Some("Update manifest has no client entry".to_string());
    }

    // 2. Optional prepare binary (ferrite-prepare.exe)
    if fatal_error.is_none()
        && !no_self_update
        && let Some(prepare_asset) = &manifest.prepare
    {
        let need_prepare = match (
            validate_sha256_hex(&prepare_asset.sha256),
            file_sha256_hex(&prepare_dest),
        ) {
            (Ok(exp), Ok(got)) => !got.eq_ignore_ascii_case(&exp),
            (Ok(_), Err(_)) => true,
            (Err(e), _) => {
                notes.push(format!("Invalid manifest prepare SHA-256: {e}"));
                false
            }
        };
        if need_prepare {
            set_status("Downloading ferrite-prepare.exe...".to_string(), false);
            let mut last_ui = Instant::now();
            match download_asset_verified(
                prepare_asset,
                &prepare_dest,
                PREPARE_EXE_NAME,
                |done, total| {
                    if last_ui.elapsed() >= Duration::from_millis(100) {
                        set_status(
                            format_progress_message(PREPARE_EXE_NAME, done, total),
                            false,
                        );
                        last_ui = Instant::now();
                    }
                },
            ) {
                Ok(()) => notes.push("Updated ferrite-prepare.exe".to_string()),
                Err(e) => notes.push(format!("Optional ferrite-prepare.exe failed: {e}")),
            }
        }
    }

    let final_client_ready = resolve_client_exe(&root, CLIENT_EXE_NAME).is_some();
    if let Ok(mut s) = state.lock() {
        s.active = false;
        s.client_replacing = false;
        s.client_ready = final_client_ready;
        if let Some(err) = fatal_error {
            s.failed = true;
            s.message = err;
            s.is_error = true;
        } else {
            s.failed = false;
            s.is_error = false;
            s.message = notes.join(" · ");
        }
    }
    ctx.request_repaint();
}

fn file_sha256_hex(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn resources_ready(ver_dir: &Path) -> bool {
    ver_dir.is_dir() && ver_dir.join("ferrite-resources.json").is_file()
}

const DISCORD_APP_ID: &str = "1571872913186099330";
const DEFAULT_WIDTH: u32 = 854;
const DEFAULT_HEIGHT: u32 = 480;
const DEFAULT_RAM_MB: u32 = 2048;
const MIN_RAM_MB: u32 = 1024;
const RAM_STEP_MB: u32 = 512;
const OPENING_HOLD: Duration = Duration::from_millis(1400);
const OPENING_REVEAL: Duration = Duration::from_millis(680);
const STAGGER_SEC: f32 = 0.06;
const ENTER_SEC: f32 = 0.60;

struct Opening {
    started: Option<Instant>,
    reveal: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DiscordActivity {
    Off,
    InLauncher,
    Playing { version: String, started_unix: u64 },
}

struct DiscordState {
    activity: DiscordActivity,
    stop: bool,
}

struct DiscordPresence {
    state: Arc<Mutex<DiscordState>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl DiscordPresence {
    fn new(enabled: bool) -> Self {
        let initial = if enabled {
            DiscordActivity::InLauncher
        } else {
            DiscordActivity::Off
        };
        let state = Arc::new(Mutex::new(DiscordState {
            activity: initial,
            stop: false,
        }));
        let worker_state = Arc::clone(&state);
        let worker = thread::Builder::new()
            .name("ferrite-discord-rpc".into())
            .spawn(move || discord_worker(worker_state))
            .ok();
        Self { state, worker }
    }

    fn set(&self, activity: DiscordActivity) {
        if let Ok(mut s) = self.state.lock() {
            if s.activity != activity {
                s.activity = activity;
                if let Some(h) = &self.worker {
                    h.thread().unpark();
                }
            }
        }
    }
}

impl DiscordPresence {
    fn shutdown(&mut self) {
        if let Ok(mut st) = self.state.lock() {
            st.activity = DiscordActivity::Off;
            st.stop = true;
        }
        if let Some(h) = self.worker.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

impl Drop for DiscordPresence {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn discord_encode(op: u32, payload: &serde_json::Value) -> Vec<u8> {
    let body = payload.to_string();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(body.as_bytes());
    frame
}

fn discord_read_frame(r: &mut impl Read) -> io::Result<(u32, serde_json::Value)> {
    let mut header = [0u8; 8];
    r.read_exact(&mut header)?;
    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > 1 << 20 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok((op, serde_json::from_slice(&body)?))
}

struct DiscordIpc {
    pipe: File,
    nonce: u64,
}

impl DiscordIpc {
    fn connect() -> Option<Self> {
        for n in 0..10 {
            let path = format!(r"\\?\pipe\discord-ipc-{n}");
            let Ok(pipe) = OpenOptions::new().read(true).write(true).open(&path) else {
                continue;
            };
            let mut ipc = Self { pipe, nonce: 0 };
            if ipc.handshake().is_ok() {
                return Some(ipc);
            }
        }
        None
    }

    fn handshake(&mut self) -> io::Result<()> {
        let hello = serde_json::json!({ "v": 1, "client_id": DISCORD_APP_ID });
        self.pipe.write_all(&discord_encode(0, &hello))?;
        self.wait_reply(|f| f["evt"] == "READY")
    }

    fn set_activity(&mut self, activity: Option<serde_json::Value>) -> io::Result<()> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let cmd = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity },
            "nonce": nonce,
        });
        self.pipe.write_all(&discord_encode(1, &cmd))?;
        self.wait_reply(|f| f["nonce"] == nonce.as_str())
    }

    fn wait_reply(&mut self, pred: impl Fn(&serde_json::Value) -> bool) -> io::Result<()> {
        loop {
            match discord_read_frame(&mut self.pipe)? {
                (1, frame) if pred(&frame) => return Ok(()),
                (3, frame) => self.pipe.write_all(&discord_encode(4, &frame))?,
                (2, _) => {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "closed",
                    ));
                }
                _ => {}
            }
        }
    }

    fn close(mut self) {
        let _ = self.pipe.write_all(&discord_encode(2, &serde_json::json!({})));
    }
}

fn discord_payload(act: &DiscordActivity) -> Option<serde_json::Value> {
    let assets = serde_json::json!({
        "large_image": "ferrite",
        "large_text": "Minecraft"
    });
    match act {
        DiscordActivity::Off => None,
        DiscordActivity::InLauncher => Some(serde_json::json!({
            "details": "In Launcher",
            "assets": assets,
        })),
        DiscordActivity::Playing {
            version,
            started_unix,
        } => Some(serde_json::json!({
            "details": format!("Playing Minecraft {version}"),
            "state": "In Game",
            "assets": assets,
            "timestamps": { "start": started_unix },
        })),
    }
}

fn discord_worker(state: Arc<Mutex<DiscordState>>) {
    let mut ipc: Option<DiscordIpc> = None;
    let mut last_sent: Option<(DiscordActivity, Instant)> = None;
    let mut last_try: Option<Instant> = None;

    loop {
        let (wanted, stop) = match state.lock() {
            Ok(s) => (s.activity.clone(), s.stop),
            Err(e) => {
                let s = e.into_inner();
                (s.activity.clone(), s.stop)
            }
        };

        if stop || wanted == DiscordActivity::Off {
            if let Some(mut c) = ipc.take() {
                let _ = c.set_activity(None);
                c.close();
            }
            last_sent = None;
            if stop {
                return;
            }
            thread::park();
            continue;
        }

        let now = Instant::now();
        if ipc.is_none() {
            if let Some(prev) = last_try {
                let elapsed = now.saturating_duration_since(prev);
                if elapsed < Duration::from_secs(15) {
                    thread::park_timeout(Duration::from_secs(15) - elapsed);
                    continue;
                }
            }
            last_try = Some(now);
            ipc = DiscordIpc::connect();
            if ipc.is_none() {
                continue;
            }
        }

        let needs_send = match &last_sent {
            None => true,
            Some((prev_act, at)) => {
                prev_act != &wanted || now.saturating_duration_since(*at) >= Duration::from_secs(60)
            }
        };

        if !needs_send {
            let at = last_sent.as_ref().unwrap().1;
            let wait = Duration::from_secs(60).saturating_sub(now.saturating_duration_since(at));
            thread::park_timeout(wait);
            continue;
        }

        if let Some(c) = ipc.as_mut() {
            match c.set_activity(discord_payload(&wanted)) {
                Ok(()) => last_sent = Some((wanted, now)),
                Err(_) => {
                    ipc = None;
                    last_sent = None;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct GameVersion {
    id: &'static str,
    label: &'static str,
    exe: &'static str,
    resources: &'static str,
}

const VERSIONS: &[GameVersion] = &[
    GameVersion {
        id: "26.4",
        label: "26.4",
        exe: "ferrite-client.exe",
        resources: "resources/26.4",
    },
    GameVersion {
        id: "26.3",
        label: "26.3",
        exe: "ferrite-client.exe",
        resources: "resources/26.3",
    },
    GameVersion {
        id: "26.2",
        label: "26.2",
        exe: "ferrite-client.exe",
        resources: "resources/26.2",
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Profile {
    username: String,
    uuid: String,
}

fn default_true() -> bool {
    true
}

fn default_ram_mb() -> u32 {
    DEFAULT_RAM_MB
}

#[derive(Debug, Serialize, Deserialize)]
struct ProfileStore {
    #[serde(default)]
    profiles: Vec<Profile>,
    #[serde(default)]
    last_selected: Option<String>,
    #[serde(default)]
    last_version: Option<String>,
    #[serde(default = "default_true")]
    dark_mode: bool,
    #[serde(default = "default_ram_mb")]
    allocated_ram_mb: u32,
    #[serde(default)]
    jvm_args: String,
    #[serde(default)]
    fullscreen: bool,
    #[serde(default = "default_true")]
    opening_animation: bool,
    #[serde(default = "default_true")]
    discord_rpc: bool,
    #[serde(default = "default_true")]
    hide_on_launch: bool,
    #[serde(default)]
    custom_minecraft_dir: Option<String>,
    #[serde(default)]
    version_stats: std::collections::BTreeMap<String, VersionPlayStats>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct VersionPlayStats {
    #[serde(default)]
    total_play_secs: u64,
    #[serde(default)]
    last_played_unix: Option<u64>,
}

impl Default for ProfileStore {
    fn default() -> Self {
        Self {
            profiles: Vec::new(),
            last_selected: None,
            last_version: None,
            dark_mode: true,
            allocated_ram_mb: DEFAULT_RAM_MB,
            jvm_args: String::new(),
            fullscreen: false,
            opening_animation: true,
            discord_rpc: true,
            hide_on_launch: true,
            custom_minecraft_dir: None,
            version_stats: std::collections::BTreeMap::new(),
        }
    }
}

impl ProfileStore {
    fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(raw) => {
                serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        let lower = name.trim().to_ascii_lowercase();
        self.profiles
            .iter()
            .position(|p| p.username.to_ascii_lowercase() == lower)
    }

    fn add(&mut self, username: &str) -> Result<usize> {
        let username = username.trim();
        if username.is_empty() {
            bail!("Username cannot be empty");
        }
        if username.len() > 16 {
            bail!("Max 16 characters");
        }
        if !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            bail!("Use letters, numbers, or _ only");
        }
        if let Some(i) = self.index_of(username) {
            return Ok(i);
        }
        self.profiles.push(Profile {
            username: username.to_string(),
            uuid: uuid::Uuid::new_v4().to_string(),
        });
        Ok(self.profiles.len() - 1)
    }

    fn remove_at(&mut self, idx: usize) {
        if idx >= self.profiles.len() {
            return;
        }
        let removed = self.profiles.remove(idx);
        if self
            .last_selected
            .as_deref()
            .is_some_and(|last| last.eq_ignore_ascii_case(&removed.username))
        {
            self.last_selected = self.profiles.first().map(|p| p.username.clone());
        }
    }
}

struct LogBuffer {
    file: File,
    lines: VecDeque<String>,
}

impl LogBuffer {
    fn push(&mut self, tag: &str, line: &str) {
        let _ = writeln!(self.file, "[{tag}] {line}");
        let _ = self.file.flush();
        if self.lines.len() >= 400 {
            self.lines.pop_front();
        }
        self.lines.push_back(format!("[{tag}] {line}"));
    }
}

fn spawn_pump<R: Read + Send + 'static>(
    reader: R,
    buf: Arc<Mutex<LogBuffer>>,
    tag: &'static str,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let mut br = BufReader::new(reader);
        let mut raw = Vec::new();
        let mut last_repaint = Instant::now() - Duration::from_secs(1);
        loop {
            raw.clear();
            match br.read_until(b'\n', &mut raw) {
                Ok(0) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&raw);
                    let line = text.trim_end_matches(['\r', '\n']);
                    if let Ok(mut b) = buf.lock() {
                        b.push(tag, line);
                    }
                    #[cfg(target_os = "windows")]
                    let hidden = win_visibility::is_launcher_hidden();
                    #[cfg(not(target_os = "windows"))]
                    let hidden = false;
                    if !hidden && last_repaint.elapsed() >= Duration::from_millis(100) {
                        ctx.request_repaint();
                        last_repaint = Instant::now();
                    }
                }
                Err(_) => break,
            }
        }
    });
}

fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "player".into()
    } else {
        cleaned
    }
}

fn root_dir() -> Result<PathBuf> {
    if let Ok(appdata) = env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join(".ferrite");
        fs::create_dir_all(&dir)?;
        return Ok(dir);
    }
    let exe = env::current_exe()?;
    Ok(exe
        .parent()
        .context("binary has no parent directory")?
        .to_path_buf())
}

fn load_window_icon() -> Option<egui::IconData> {
    let png_bytes = include_bytes!("../assets/ferrite_icon.png");
    let img = image::load_from_memory(png_bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

#[cfg(target_os = "windows")]
fn detect_max_ram_mb() -> u32 {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok != 0 && status.ull_total_phys > 0 {
        let total_mb = (status.ull_total_phys / (1024 * 1024)) as u32;
        let safe_cap = total_mb.saturating_sub(2048);
        let stepped = (safe_cap / RAM_STEP_MB) * RAM_STEP_MB;
        return stepped.clamp(2048, 32768);
    }
    8192
}

#[cfg(not(target_os = "windows"))]
fn detect_max_ram_mb() -> u32 {
    8192
}

fn parse_mem_flag_mb(token: &str) -> Option<u32> {
    let rest = token
        .strip_prefix("-Xmx")
        .or_else(|| token.strip_prefix("-Xms"))?;
    let (num_str, mult) = if let Some(n) = rest.strip_suffix(['G', 'g']) {
        (n, 1024u32)
    } else if let Some(n) = rest.strip_suffix(['M', 'm']) {
        (n, 1u32)
    } else if let Some(n) = rest.strip_suffix(['K', 'k']) {
        return n.parse::<u32>().ok().map(|v| (v / 1024).max(512));
    } else {
        (rest, 1u32)
    };
    num_str.parse::<u32>().ok().map(|v| v.saturating_mul(mult))
}

fn parse_runtime_args(raw: &str, base_ram_mb: u32) -> (u32, Vec<String>) {
    let mut effective_ram = base_ram_mb;
    let mut passthrough = Vec::new();
    for token in raw.split_whitespace() {
        if token.starts_with("-Xmx") {
            if let Some(mb) = parse_mem_flag_mb(token) {
                effective_ram = mb.clamp(512, 65536);
            }
        } else if token.starts_with("-X") || token.starts_with("-D") || token.starts_with("-XX:") {
            continue;
        } else {
            passthrough.push(token.to_string());
        }
    }
    (effective_ram, passthrough)
}

const GLASS_PAGE: Color32 = Color32::from_rgb(0x11, 0x13, 0x19);
const GLASS_BASE: Color32 = Color32::from_rgb(0x16, 0x19, 0x22);
const GLASS_PLATE: Color32 = Color32::from_rgba_premultiplied(0x10, 0x12, 0x19, 184);
const GLASS_BORDER: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
const GLASS_BUTTON: Color32 = Color32::from_rgba_premultiplied(0x12, 0x14, 0x1b, 178);
const GLASS_SELECTED: Color32 = Color32::from_rgba_premultiplied(0x1b, 0x1e, 0x28, 198);
const GLASS_HOVER: Color32 = Color32::from_rgba_premultiplied(0x23, 0x26, 0x31, 212);

const GLASS_ACCENT: Color32 = Color32::from_rgb(0xe4, 0x52, 0x22);
const GLASS_ACCENT_HOVER: Color32 = Color32::from_rgb(0xf2, 0x6a, 0x30);
const GLASS_ACCENT_PRESSED: Color32 = Color32::from_rgb(0xc4, 0x3e, 0x16);
const GLASS_ACCENT_SOFT: Color32 = Color32::from_rgb(0xf2, 0x6a, 0x30);
const GLASS_LIVE: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
const GLASS_WARN: Color32 = Color32::from_rgb(0xf2, 0xc4, 0x6b);
const GLASS_DANGER: Color32 = Color32::from_rgb(0xff, 0x8a, 0x8a);

const INK_FULL: Color32 = Color32::from_rgb(0xf2, 0xf4, 0xf8);
const INK_STRONG: Color32 = Color32::from_rgb(0xf2, 0xf4, 0xf8);
const INK_SOFT: Color32 = Color32::from_rgb(0x9b, 0xa3, 0xb4);
const INK_QUIET: Color32 = Color32::from_rgb(0x9b, 0xa3, 0xb4);
const INK_DIM: Color32 = Color32::from_rgb(0x73, 0x7b, 0x8d);

const RADIUS_PANEL: u8 = 20;
const RADIUS_LARGE: u8 = 14;
const RADIUS_ROW: u8 = 12;
const RADIUS_CONTROL: u8 = 10;

fn lerp_col(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
    )
}

fn draw_soft_cloud(
    p: &egui::Painter,
    x: f32,
    y: f32,
    scale: f32,
    variant: u8,
    lit: Color32,
    body: Color32,
    shade: Color32,
) {
    let s = scale;
    let lobes: &[(f32, f32, f32)] = match variant {
        0 => &[
            (0.0, 12.0, 22.0),
            (24.0, 4.0, 30.0),
            (58.0, -4.0, 36.0),
            (94.0, 6.0, 28.0),
            (122.0, 14.0, 20.0),
        ],
        1 => &[
            (0.0, 14.0, 18.0),
            (22.0, 8.0, 26.0),
            (52.0, 2.0, 32.0),
            (84.0, -6.0, 38.0),
            (118.0, 6.0, 28.0),
            (144.0, 14.0, 19.0),
        ],
        _ => &[
            (0.0, 13.0, 20.0),
            (28.0, -2.0, 32.0),
            (62.0, 6.0, 26.0),
            (92.0, -4.0, 34.0),
            (126.0, 10.0, 24.0),
        ],
    };

    let last_dx = lobes.last().map(|l| l.0).unwrap_or(120.0);
    let min_x = x - 14.0 * s;
    let max_x = x + (last_dx + 14.0) * s;
    let base_y = y + 18.0 * s;

    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(min_x, base_y - 6.0 * s),
            Pos2::new(max_x, base_y + 12.0 * s),
        ),
        CornerRadius::same((10.0 * s).round().clamp(4.0, 32.0) as u8),
        shade,
    );

    for &(dx, dy, r) in lobes {
        p.circle_filled(Pos2::new(x + dx * s, y + dy * s), r * s, body);
    }

    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(min_x - 2.0 * s, base_y - 10.0 * s),
            Pos2::new(max_x + 2.0 * s, base_y + 8.0 * s),
        ),
        CornerRadius::same((9.0 * s).round().clamp(4.0, 32.0) as u8),
        body,
    );

    for &(dx, dy, r) in lobes {
        p.circle_filled(
            Pos2::new(x + dx * s, y + (dy - 4.5) * s),
            r * 0.78 * s,
            lit,
        );
    }
}

fn paint_animated_sky(p: &egui::Painter, rect: Rect, time: f32) {
    let stops: &[(f32, Color32)] = &[
        (0.00, GLASS_BASE),
        (0.55, Color32::from_rgb(0x13, 0x16, 0x1d)),
        (1.00, GLASS_PAGE),
    ];
    let bands = 48usize;
    let band_h = rect.height() / bands as f32;
    for i in 0..bands {
        let tm = (i as f32 + 0.5) / bands as f32;
        let mut col = GLASS_PAGE;
        for w in stops.windows(2) {
            if tm >= w[0].0 && tm <= w[1].0 {
                let local = (tm - w[0].0) / (w[1].0 - w[0].0).max(0.0001);
                col = lerp_col(w[0].1, w[1].1, local);
                break;
            }
        }
        let y0 = rect.top() + i as f32 * band_h;
        let y1 = if i + 1 == bands {
            rect.bottom()
        } else {
            rect.top() + (i + 1) as f32 * band_h + 0.6
        };
        p.rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), y0), Pos2::new(rect.right(), y1)),
            CornerRadius::ZERO,
            col,
        );
    }

    let stars: &[(f32, f32, f32, f32, f32, u8)] = &[
        // (x_frac, y_frac, radius, speed, phase, tint: 0=white, 1=cool, 2=ember)
        (0.06, 0.08, 1.1, 1.1, 0.3, 0),
        (0.11, 0.24, 1.0, 0.9, 2.1, 1),
        (0.15, 0.14, 1.5, 1.5, 1.4, 0),
        (0.18, 0.10, 1.2, 1.3, 0.0, 0),
        (0.22, 0.31, 0.9, 0.8, 4.2, 1),
        (0.25, 0.06, 1.7, 1.2, 3.3, 0),
        (0.28, 0.19, 1.3, 1.6, 2.2, 2),
        (0.32, 0.27, 1.0, 1.0, 0.9, 1),
        (0.36, 0.07, 1.4, 1.4, 1.3, 0),
        (0.39, 0.16, 0.9, 1.7, 5.1, 0),
        (0.42, 0.34, 1.1, 0.9, 2.8, 1),
        (0.45, 0.05, 1.6, 1.1, 1.1, 0),
        (0.49, 0.22, 1.0, 1.5, 3.7, 0),
        (0.54, 0.14, 1.3, 1.2, 2.5, 2),
        (0.58, 0.09, 1.0, 0.8, 0.6, 1),
        (0.61, 0.29, 1.2, 1.4, 4.6, 0),
        (0.65, 0.17, 1.8, 1.0, 1.8, 0),
        (0.68, 0.06, 1.0, 1.6, 2.9, 1),
        (0.71, 0.08, 1.3, 1.3, 0.7, 0),
        (0.74, 0.33, 0.9, 0.9, 5.4, 1),
        (0.77, 0.15, 1.5, 1.5, 3.1, 0),
        (0.79, 0.21, 1.2, 1.1, 0.4, 0),
        (0.83, 0.09, 1.1, 1.4, 2.0, 2),
        (0.86, 0.13, 1.4, 1.2, 1.9, 0),
        (0.89, 0.27, 1.0, 0.9, 4.0, 1),
        (0.92, 0.26, 1.3, 1.6, 3.0, 2),
        (0.95, 0.11, 1.1, 1.3, 1.2, 0),
        (0.08, 0.39, 1.0, 1.0, 3.5, 1),
        (0.31, 0.43, 0.9, 0.8, 1.7, 0),
        (0.52, 0.38, 1.1, 1.2, 4.9, 0),
        (0.72, 0.44, 1.0, 1.1, 0.2, 1),
        (0.91, 0.41, 1.2, 0.9, 2.6, 0),
    ];
    for &(sx, sy, radius, speed, phase, tint) in stars {
        let twinkle = 0.35 + 0.65 * (time * speed + phase).sin();
        let max_alpha = if radius >= 1.5 {
            135.0
        } else if tint == 2 {
            88.0
        } else {
            102.0
        };
        let alpha = (twinkle * max_alpha).round() as u8;
        let col = match tint {
            1 => Color32::from_rgba_unmultiplied(0xc9, 0xd4, 0xe8, alpha),
            2 => Color32::from_rgba_unmultiplied(0xf2, 0x9c, 0x72, alpha),
            _ => Color32::from_rgba_unmultiplied(0xee, 0xf1, 0xf8, alpha),
        };
        p.circle_filled(
            Pos2::new(rect.left() + rect.width() * sx, rect.top() + rect.height() * sy),
            radius,
            col,
        );
    }

    // Occasional diagonal shooting stars with tapered fading tails
    let meteors: &[(f32, f32, f32, f32, f32, f32, f32)] = &[
        // (period, offset, duration, start_x, start_y, dx, dy)
        (6.8, 1.2, 0.72, 0.16, 0.06, 0.28, 0.24),
        (10.4, 5.6, 0.82, 0.56, 0.04, 0.26, 0.22),
    ];
    for &(period, offset, duration, sx, sy, dx, dy) in meteors {
        let cycle = (time + offset).rem_euclid(period);
        if cycle <= duration {
            let u = cycle / duration;
            let fade = if u < 0.15 {
                u / 0.15
            } else {
                (1.0 - (u - 0.15) / 0.85).max(0.0)
            };
            let head = Pos2::new(
                rect.left() + rect.width() * (sx + dx * u),
                rect.top() + rect.height() * (sy + dy * u),
            );
            let tail_len = 0.095_f32;
            let tail = Pos2::new(
                head.x - rect.width() * tail_len * (dx / dx.hypot(dy)),
                head.y - rect.width() * tail_len * (dy / dx.hypot(dy)),
            );
            let segs = 10usize;
            for i in 0..segs {
                let t0 = i as f32 / segs as f32;
                let t1 = (i + 1) as f32 / segs as f32;
                let p0 = Pos2::new(tail.x + (head.x - tail.x) * t0, tail.y + (head.y - tail.y) * t0);
                let p1 = Pos2::new(tail.x + (head.x - tail.x) * t1, tail.y + (head.y - tail.y) * t1);
                let a = (fade * t1 * t1 * 185.0).round().clamp(0.0, 220.0) as u8;
                let w = 0.4 + 1.5 * t1;
                p.line_segment(
                    [p0, p1],
                    Stroke::new(w, Color32::from_rgba_unmultiplied(0xf4, 0xf6, 0xff, a)),
                );
            }
            let head_a = (fade * 235.0).round().clamp(0.0, 255.0) as u8;
            p.circle_filled(
                head,
                1.8,
                Color32::from_rgba_unmultiplied(0xff, 0xfa, 0xf0, head_a),
            );
        }
    }

    let clouds: &[(f32, f32, f32, f32, u8, u8)] = &[
        (0.06, 0.18, 7.0, 0.72, 1, 0),
        (0.60, 0.22, 8.5, 0.78, 0, 0),
        (0.22, 0.38, 13.0, 0.92, 2, 1),
        (0.75, 0.32, 15.0, 0.88, 1, 1),
        (0.05, 0.56, 20.0, 1.12, 0, 2),
        (0.48, 0.50, 23.0, 1.18, 2, 2),
        (0.82, 0.62, 18.5, 1.05, 1, 2),
    ];

    let span = rect.width() + 420.0;
    for &(start_frac, y_frac, speed, scale, variant, layer) in clouds {
        let x = rect.left() - 210.0 + ((start_frac * span + time * speed) % span);
        let y = rect.top() + rect.height() * y_frac;
        // Low-opacity forged slate / subtle warm dusk tones (~12-22% alpha)
        let (lit, body, shade) = match layer {
            0 => (
                Color32::from_rgba_unmultiplied(0x2c, 0x31, 0x40, 32),
                Color32::from_rgba_unmultiplied(0x23, 0x27, 0x34, 28),
                Color32::from_rgba_unmultiplied(0x1a, 0x1d, 0x26, 24),
            ),
            1 => (
                Color32::from_rgba_unmultiplied(0x3a, 0x33, 0x38, 42),
                Color32::from_rgba_unmultiplied(0x2c, 0x31, 0x40, 36),
                Color32::from_rgba_unmultiplied(0x1f, 0x23, 0x2e, 32),
            ),
            _ => (
                Color32::from_rgba_unmultiplied(0x3a, 0x33, 0x38, 56),
                Color32::from_rgba_unmultiplied(0x2c, 0x31, 0x40, 46),
                Color32::from_rgba_unmultiplied(0x22, 0x26, 0x33, 38),
            ),
        };
        draw_soft_cloud(p, x, y, scale, variant, lit, body, shade);
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Play,
    Profiles,
    Settings,
    Console,
}

#[derive(Clone, Copy)]
enum Icon {
    Folder,
    Sliders,
    Terminal,
    Trash,
}

fn draw_icon(p: &egui::Painter, c: Pos2, icon: Icon, fg: Color32) {
    let stroke = Stroke::new(1.5_f32, fg);
    match icon {
        Icon::Folder => {
            p.rect_stroke(
                Rect::from_min_max(Pos2::new(c.x - 6.5, c.y - 3.8), Pos2::new(c.x + 6.5, c.y + 4.8)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment(
                [Pos2::new(c.x - 6.0, c.y - 5.6), Pos2::new(c.x - 1.0, c.y - 5.6)],
                stroke,
            );
        }
        Icon::Sliders => {
            for (dy, dx) in [(-4.0_f32, -2.5_f32), (0.0, 2.5), (4.0, -1.5)] {
                let y = c.y + dy;
                p.line_segment([Pos2::new(c.x - 6.5, y), Pos2::new(c.x + 6.5, y)], stroke);
                p.circle_filled(Pos2::new(c.x + dx, y), 1.8, fg);
            }
        }
        Icon::Terminal => {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::new(13.0, 10.5)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            p.line_segment(
                [Pos2::new(c.x - 3.8, c.y - 2.0), Pos2::new(c.x - 1.5, c.y)],
                stroke,
            );
            p.line_segment(
                [Pos2::new(c.x - 1.5, c.y), Pos2::new(c.x - 3.8, c.y + 2.0)],
                stroke,
            );
            p.line_segment(
                [Pos2::new(c.x + 0.5, c.y + 2.0), Pos2::new(c.x + 3.8, c.y + 2.0)],
                stroke,
            );
        }
        Icon::Trash => {
            p.line_segment(
                [Pos2::new(c.x - 5.2, c.y - 3.5), Pos2::new(c.x + 5.2, c.y - 3.5)],
                stroke,
            );
            p.line_segment(
                [Pos2::new(c.x - 2.0, c.y - 5.2), Pos2::new(c.x + 2.0, c.y - 5.2)],
                stroke,
            );
            p.rect_stroke(
                Rect::from_min_max(Pos2::new(c.x - 3.8, c.y - 3.5), Pos2::new(c.x + 3.8, c.y + 5.0)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
}

fn draw_profile_avatar(
    p: &egui::Painter,
    rect: Rect,
    username: &str,
    skin_tex: Option<&egui::TextureHandle>,
    rounding: u8,
) {
    if let Some(tex) = skin_tex {
        p.image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        p.rect_filled(rect, CornerRadius::same(rounding), GLASS_ACCENT);
        let ch = username
            .chars()
            .next()
            .unwrap_or('?')
            .to_ascii_uppercase()
            .to_string();
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            ch,
            FontId::new(12.0, egui::FontFamily::Name("heading".into())),
            INK_FULL,
        );
    }
}

fn find_exact_skin_file(root: &Path, exact_filename: &str) -> Option<PathBuf> {
    let dirs = [
        root.join("assets").join("skins"),
        root.parent()
            .map(|p| p.join("assets").join("skins"))
            .unwrap_or_default(),
    ];
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy() == exact_filename {
                    let path = entry.path();
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}

fn load_profile_skin_head(
    root: &Path,
    username: &str,
    ctx: &egui::Context,
) -> Option<egui::TextureHandle> {
    let exact_name = format!("{username}.png");
    let skin_path = find_exact_skin_file(root, &exact_name)
        .or_else(|| find_exact_skin_file(root, "custom.png"))?;
    let bytes = fs::read(skin_path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    if w < 64 || h < 32 {
        return None;
    }

    let mut head_pixels = vec![Color32::TRANSPARENT; 64];
    for py in 0..8u32 {
        for px in 0..8u32 {
            let base = img.get_pixel(8 + px, 8 + py).0;
            let hat = img.get_pixel(40 + px, 8 + py).0;
            let ha = hat[3] as f32 / 255.0;
            let r = (hat[0] as f32 * ha + base[0] as f32 * (1.0 - ha)).round() as u8;
            let g = (hat[1] as f32 * ha + base[1] as f32 * (1.0 - ha)).round() as u8;
            let b = (hat[2] as f32 * ha + base[2] as f32 * (1.0 - ha)).round() as u8;
            let a = base[3].max(hat[3]);
            head_pixels[(py * 8 + px) as usize] = Color32::from_rgba_unmultiplied(r, g, b, a);
        }
    }

    let color_img = egui::ColorImage {
        size: [8, 8],
        pixels: head_pixels,
    };
    Some(ctx.load_texture(
        format!("skin-head-{username}"),
        color_img,
        egui::TextureOptions::NEAREST,
    ))
}

fn load_grass_icon_image() -> Option<egui::ColorImage> {
    let png_bytes = include_bytes!("../assets/grass-block.png");
    let img = image::load_from_memory(png_bytes).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

fn draw_grass_block_mark(
    p: &egui::Painter,
    rect: Rect,
    tex: Option<&egui::TextureHandle>,
    rounding: u8,
) {
    p.rect_filled(rect, CornerRadius::same(rounding), GLASS_SELECTED);
    if let Some(t) = tex {
        let pad = rect.width() * 0.16;
        let inner = rect.shrink(pad);
        p.image(
            t.id(),
            inner,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    let c = rect.center();
    let r = rect.width() * 0.30;
    let top = Pos2::new(c.x, c.y - r);
    let mid = Pos2::new(c.x, c.y);
    let bot = Pos2::new(c.x, c.y + r);
    let left_top = Pos2::new(c.x - r * 0.88, c.y - r * 0.48);
    let right_top = Pos2::new(c.x + r * 0.88, c.y - r * 0.48);
    let left_bot = Pos2::new(c.x - r * 0.88, c.y + r * 0.48);
    let right_bot = Pos2::new(c.x + r * 0.88, c.y + r * 0.48);

    p.add(egui::Shape::convex_polygon(
        vec![top, right_top, mid, left_top],
        Color32::from_rgb(0x5d, 0xb8, 0x46),
        Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        vec![left_top, mid, bot, left_bot],
        Color32::from_rgb(0x86, 0x60, 0x43),
        Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        vec![mid, right_top, right_bot, bot],
        Color32::from_rgb(0x6b, 0x4b, 0x33),
        Stroke::NONE,
    ));
}

fn apply_glass_visuals(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = GLASS_PAGE;
    v.window_fill = GLASS_PLATE;
    v.extreme_bg_color = GLASS_BASE;
    v.faint_bg_color = GLASS_PLATE;
    v.popup_shadow = egui::Shadow::NONE;

    v.widgets.noninteractive.bg_fill = GLASS_PLATE;
    v.widgets.noninteractive.weak_bg_fill = GLASS_PLATE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, GLASS_BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, INK_SOFT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    v.widgets.inactive.bg_fill = GLASS_BUTTON;
    v.widgets.inactive.weak_bg_fill = GLASS_BUTTON;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, GLASS_BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK_FULL);
    v.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    v.widgets.hovered.bg_fill = GLASS_HOVER;
    v.widgets.hovered.weak_bg_fill = GLASS_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, GLASS_BORDER);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, INK_FULL);
    v.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    v.widgets.active.bg_fill = GLASS_ACCENT_PRESSED;
    v.widgets.active.weak_bg_fill = GLASS_ACCENT_PRESSED;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, GLASS_ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    v.widgets.open.bg_fill = GLASS_HOVER;
    v.widgets.open.weak_bg_fill = GLASS_HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, GLASS_BORDER);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, INK_FULL);
    v.widgets.open.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    v.selection.bg_fill = GLASS_ACCENT.linear_multiply(0.32);
    v.selection.stroke = Stroke::new(1.0_f32, GLASS_ACCENT);
    ctx.set_visuals(v);
}

fn glass_switch(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }
    let bg = if *on {
        if resp.is_pointer_button_down_on() {
            GLASS_ACCENT_PRESSED
        } else if resp.hovered() {
            GLASS_ACCENT_HOVER
        } else {
            GLASS_ACCENT
        }
    } else if resp.hovered() {
        GLASS_HOVER
    } else {
        GLASS_BUTTON
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), bg);
    if !*on {
        p.rect_stroke(
            rect,
            CornerRadius::same(11),
            Stroke::new(1.0_f32, GLASS_BORDER),
            egui::StrokeKind::Inside,
        );
    }
    let kx = if *on { rect.right() - 11.0 } else { rect.left() + 11.0 };
    p.circle_filled(Pos2::new(kx, rect.center().y), 7.5, Color32::WHITE);
    changed
}

fn format_unix_month_day(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let month_name = match m {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    format!("{month_name} {d}")
}

fn format_played_line(total_secs: u64, last_played_unix: Option<u64>) -> String {
    let Some(last_unix) = last_played_unix else {
        return "Not played yet".to_string();
    };
    let dur = if total_secs >= 3600 {
        let hrs = total_secs / 3600;
        let mins = (total_secs % 3600) / 60;
        if mins > 0 {
            format!("{hrs} hr {mins} min")
        } else {
            format!("{hrs} hr")
        }
    } else {
        let mins = (total_secs / 60).max(1);
        format!("{mins} min")
    };
    format!("Played {dur} · Last played {}", format_unix_month_day(last_unix))
}

#[derive(Clone, Debug, Default)]
struct PrepState {
    active: bool,
    ver_id: String,
    message: String,
    is_error: bool,
    done_ok: bool,
}

struct FerriteGlassApp {
    root: PathBuf,
    store_path: PathBuf,
    store: ProfileStore,
    max_ram_mb: u32,
    selected_version: usize,
    selected_profile: Option<usize>,
    new_username: String,
    adding_profile: bool,
    status_msg: Option<(String, bool)>,
    running_child: Option<Receiver<io::Result<ExitStatus>>>,
    session_started: Option<(String, u64)>,
    sky_started: Instant,
    last_interaction: Instant,
    worlds_cache: Option<(PathBuf, Instant, Vec<(String, String)>)>,
    log_buf: Option<Arc<Mutex<LogBuffer>>>,
    page: Page,
    opening: Option<Opening>,
    discord: DiscordPresence,
    grass_tex: Option<egui::TextureHandle>,
    skin_heads: HashMap<String, Option<egui::TextureHandle>>,
    source_cache: HashMap<String, mc_sources::DetectionOutcome>,
    custom_dir_input: String,
    prep_state: Arc<Mutex<PrepState>>,
    bin_sync: Arc<Mutex<BinarySyncState>>,
}

impl FerriteGlassApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "bricolage_display".to_owned(),
            egui::FontData::from_static(include_bytes!(
                "../../crates/ferrite-theme/fonts/BricolageGrotesqueDisplay-Bold.ttf"
            ))
            .into(),
        );
        fonts.font_data.insert(
            "bricolage".to_owned(),
            egui::FontData::from_static(include_bytes!(
                "../../crates/ferrite-theme/fonts/BricolageGrotesque-Medium.ttf"
            ))
            .into(),
        );
        fonts.font_data.insert(
            "geist".to_owned(),
            egui::FontData::from_static(include_bytes!(
                "../../crates/ferrite-theme/fonts/Geist-Regular.ttf"
            ))
            .into(),
        );
        fonts.font_data.insert(
            "geist_mono".to_owned(),
            egui::FontData::from_static(include_bytes!(
                "../../crates/ferrite-theme/fonts/GeistMono-Regular.ttf"
            ))
            .into(),
        );

        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .insert(0, "geist".to_owned());
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .push("bricolage".to_owned());
        fonts
            .families
            .get_mut(&egui::FontFamily::Monospace)
            .unwrap()
            .insert(0, "geist_mono".to_owned());
        fonts.families.insert(
            egui::FontFamily::Name("display".into()),
            vec!["bricolage_display".to_owned()],
        );
        fonts.families.insert(
            egui::FontFamily::Name("heading".into()),
            vec!["bricolage".to_owned()],
        );

        cc.egui_ctx.set_fonts(fonts);
        apply_glass_visuals(&cc.egui_ctx);

        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(10.0, 10.0);
        style.spacing.button_padding = Vec2::new(14.0, 8.0);
        cc.egui_ctx.set_style(style);

        let root = root_dir().unwrap_or_else(|_| PathBuf::from("."));
        sweep_stale_tmp_files(&root);
        let store_path = root.join("profiles.json");
        let mut store = ProfileStore::load(&store_path).unwrap_or_default();
        let max_ram_mb = detect_max_ram_mb();
        store.allocated_ram_mb = store.allocated_ram_mb.clamp(MIN_RAM_MB, max_ram_mb);

        let selected_version = store
            .last_version
            .as_deref()
            .and_then(|id| VERSIONS.iter().position(|v| v.id == id))
            .unwrap_or(0);

        let selected_profile = store
            .last_selected
            .as_deref()
            .and_then(|name| store.index_of(name))
            .or_else(|| if store.profiles.is_empty() { None } else { Some(0) });

        let adding_profile = store.profiles.is_empty();
        let page = if store.profiles.is_empty() {
            Page::Profiles
        } else {
            Page::Play
        };
        #[cfg(target_os = "windows")]
        win_visibility::init_tray(&cc.egui_ctx);
        let discord = DiscordPresence::new(store.discord_rpc);
        let opening = store.opening_animation.then_some(Opening {
            started: None,
            reveal: None,
        });
        let grass_tex = load_grass_icon_image()
            .map(|img| cc.egui_ctx.load_texture("mc-grass-block", img, egui::TextureOptions::LINEAR));
        let skin_heads = HashMap::new();
        let _ = fs::create_dir_all(root.join("assets").join("skins"));

        let custom_dir_input = store.custom_minecraft_dir.clone().unwrap_or_default();
        let active_ver_id = VERSIONS[selected_version].id;
        let mut source_cache = HashMap::new();
        let env_roots = mc_sources::EnvRoots::from_env(store.custom_minecraft_dir.as_deref());
        let opts = mc_sources::ResolveOptions {
            refresh: false,
            prepare_verify: false,
            require_full_cache_check: true,
        };
        source_cache.insert(
            active_ver_id.to_string(),
            mc_sources::resolve_for_version(
                active_ver_id,
                &root.join("resources").join(active_ver_id),
                &env_roots,
                &opts,
            ),
        );

        let initial_client_ready = resolve_client_exe(&root, CLIENT_EXE_NAME).is_some();
        let bin_sync = Arc::new(Mutex::new(BinarySyncState {
            client_ready: initial_client_ready,
            ..Default::default()
        }));

        let app = Self {
            root,
            store_path,
            store,
            max_ram_mb,
            selected_version,
            selected_profile,
            new_username: String::new(),
            adding_profile,
            status_msg: None,
            running_child: None,
            session_started: None,
            sky_started: Instant::now(),
            last_interaction: Instant::now(),
            worlds_cache: None,
            log_buf: None,
            page,
            opening,
            discord,
            grass_tex,
            skin_heads,
            source_cache,
            custom_dir_input,
            prep_state: Arc::new(Mutex::new(PrepState::default())),
            bin_sync,
        };
        app.start_binary_sync(cc.egui_ctx.clone(), false);
        app
    }

    fn start_binary_sync(&self, ctx: egui::Context, manual_client_install: bool) {
        {
            let Ok(mut s) = self.bin_sync.lock() else {
                return;
            };
            if s.active {
                return;
            }
            s.active = true;
            s.failed = false;
            s.is_error = false;
            s.message = "Checking Ferrite updates...".to_string();
        }
        let root = self.root.clone();
        let no_self_update = env::var_os("FERRITE_NO_SELF_UPDATE").is_some();
        let state = Arc::clone(&self.bin_sync);
        thread::spawn(move || {
            run_binary_sync(root, manual_client_install, no_self_update, state, ctx);
        });
    }

    fn refresh_source(&mut self, ver_id: &str, refresh: bool) {
        let env_roots = mc_sources::EnvRoots::from_env(self.store.custom_minecraft_dir.as_deref());
        let opts = mc_sources::ResolveOptions {
            refresh,
            prepare_verify: refresh,
            require_full_cache_check: true,
        };
        let outcome = mc_sources::resolve_for_version(
            ver_id,
            &self.root.join("resources").join(ver_id),
            &env_roots,
            &opts,
        );
        self.source_cache.insert(ver_id.to_string(), outcome);
    }

    fn ensure_source_cached(&mut self, ver_id: &str) {
        if !self.source_cache.contains_key(ver_id) {
            self.refresh_source(ver_id, false);
        }
    }

    fn start_local_prepare(
        &self,
        ctx: egui::Context,
        ver_id: String,
        source: mc_sources::ResolvedSource,
    ) {
        {
            let Ok(mut p) = self.prep_state.lock() else {
                return;
            };
            if p.active {
                return;
            }
            p.active = true;
            p.ver_id = ver_id.clone();
            p.is_error = false;
            p.done_ok = false;
            p.message = format!("Preparing Minecraft {ver_id} locally...");
        }
        let res_dir = self.root.join("resources").join(&ver_id);
        let server_jar_env = env::var("FERRITE_SERVER_JAR").ok();
        let state = Arc::clone(&self.prep_state);
        thread::spawn(move || {
            let res = mc_sources::run_local_prepare(
                &ver_id,
                &source,
                &res_dir,
                server_jar_env.as_deref(),
            );
            if let Ok(mut p) = state.lock() {
                p.active = false;
                match res {
                    Ok(()) => {
                        p.is_error = false;
                        p.done_ok = true;
                        p.message = format!("Prepared Minecraft {ver_id} locally");
                    }
                    Err(e) => {
                        p.is_error = true;
                        p.done_ok = false;
                        p.message = format!("Prepare failed: {e}");
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    fn opening_phase(&mut self, ctx: &egui::Context) -> (f32, f32) {
        let Some(opening) = &mut self.opening else {
            return (1.0, 10.0);
        };
        let held = opening.started.get_or_insert_with(Instant::now).elapsed();
        if opening.reveal.is_none() && held >= OPENING_HOLD {
            opening.reveal = Some(Instant::now());
        }
        let reveal = opening
            .reveal
            .map_or(0.0, |at| at.elapsed().as_secs_f32() / OPENING_REVEAL.as_secs_f32());
        if reveal >= 1.0 {
            self.opening = None;
            return (1.0, 10.0);
        }
        ctx.request_repaint_after(Duration::from_millis(16));
        (reveal, held.as_secs_f32())
    }

    fn skip_opening(&mut self) {
        if let Some(opening) = &mut self.opening {
            opening.reveal.get_or_insert_with(Instant::now);
        }
    }

    fn version_status(&self, v: GameVersion) -> (bool, bool) {
        (
            resolve_client_exe(&self.root, v.exe).is_some(),
            resources_ready(&self.root.join(v.resources)),
        )
    }

    fn current_instance_dir(&self) -> Option<PathBuf> {
        let ver = VERSIONS[self.selected_version];
        Some(self.root.join("instances").join(ver.id))
    }

    fn cached_worlds(&mut self) -> Vec<(String, String)> {
        let Some(inst) = self.current_instance_dir() else {
            return Vec::new();
        };
        if let Some((cached_inst, at, worlds)) = &self.worlds_cache
            && cached_inst == &inst
            && at.elapsed() < Duration::from_secs(3)
        {
            return worlds.clone();
        }
        let worlds = self.scan_worlds();
        self.worlds_cache = Some((inst, Instant::now(), worlds.clone()));
        worlds
    }

    fn scan_worlds(&self) -> Vec<(String, String)> {
        let Some(inst) = self.current_instance_dir() else {
            return Vec::new();
        };
        let saves = inst.join("saves");
        let Ok(entries) = fs::read_dir(saves) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = entry.file_name().to_string_lossy().to_string();
                let modified = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| format_unix_month_day(d.as_secs()))
                    .unwrap_or_else(|| "Saved".to_string());
                out.push((name, modified));
            }
        }
        out
    }

    fn add_profile(&mut self) {
        match self.store.add(&self.new_username) {
            Ok(idx) => {
                self.selected_profile = Some(idx);
                self.new_username.clear();
                self.adding_profile = false;
                let _ = self.store.save(&self.store_path);
                self.status_msg = None;
            }
            Err(e) => {
                self.status_msg = Some((e.to_string(), true));
            }
        }
    }

    fn open_instances_folder(&self) {
        let dir = self.root.join("instances");
        let _ = fs::create_dir_all(&dir);
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer").arg(&dir).spawn();
        }
    }

    fn launch_game(&mut self, ctx: &egui::Context) {
        if self.running_child.is_some() {
            return;
        }
        let Some(p_idx) = self.selected_profile else {
            self.status_msg = Some(("Select or add a profile first".into(), true));
            return;
        };
        let profile = self.store.profiles[p_idx].clone();
        let version = VERSIONS[self.selected_version];

        let Some(exe_path) = resolve_client_exe(&self.root, version.exe) else {
            self.status_msg = Some((format!("Missing {}", version.exe), true));
            return;
        };
        let res_path = self.root.join(version.resources);
        if !resources_ready(&res_path) {
            self.status_msg = Some((format!("Missing {}", version.resources), true));
            return;
        }

        let instance = self.root.join("instances").join(version.id);
        if let Err(e) = fs::create_dir_all(&instance) {
            self.status_msg = Some((format!("Instance error: {e}"), true));
            return;
        }
        let gfx_path = instance.join("ferrite-graphics.txt");
        if !gfx_path.exists() {
            let _ = fs::write(
                &gfx_path,
                "preset:performance\ncaveCulling:true\ngpuCulling:true\nentityCulling:async\nentityCullingPrecheck:64\nparticleCulling:async\nleafCulling:hollow\nblockEntityCacheShulkerBoxes:true\nblockEntityCacheSigns:true\nblockEntityCacheDecoratedPots:true\nblockEntityCacheBells:true\nblockEntityCacheChests:true\nblockEntityCacheBanners:true\nblockEntityCacheCopperGolemStatues:true\nchunkUpdates:0\nuploadBudgetKiB:0\npresentMode:immediate\nframePacing:efficient\nworkers:0\nresolutionScale:100\nfxaa:false\ntaa:false\nupscaling:native\nframeGeneration:off\nhdr:off\nbatteryMode:false\nbatchTranslucent:true\nfog:false\ngraphicsApi:vulkan\n",
            );
        }
        let opts_path = instance.join("options.txt");
        if !opts_path.exists() {
            let _ = fs::write(
                &opts_path,
                "enableVsync:false\nmaxFps:260\nrenderDistance:12\nsimulationDistance:8\n",
            );
        }

        let logs_dir = self.root.join("logs");
        let _ = fs::create_dir_all(&logs_dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let log_path = logs_dir.join(format!(
            "{}-{}-{}.log",
            version.id,
            sanitize(&profile.username),
            stamp
        ));
        let Ok(log_file) = OpenOptions::new().create(true).append(true).open(&log_path) else {
            self.status_msg = Some(("Could not open log file".into(), true));
            return;
        };

        let (effective_ram_mb, extra_args) =
            parse_runtime_args(&self.store.jvm_args, self.store.allocated_ram_mb);

        let mut cmd = Command::new(&exe_path);
        cmd.arg("--home").arg(&instance);
        cmd.arg("--resources").arg(&res_path);
        cmd.arg("--name").arg(&profile.username);
        cmd.arg("--width").arg(DEFAULT_WIDTH.to_string());
        cmd.arg("--height").arg(DEFAULT_HEIGHT.to_string());
        if self.store.fullscreen {
            cmd.arg("--fullscreen");
        }
        for arg in &extra_args {
            cmd.arg(arg);
        }

        cmd.env_remove("FERRITE_SESSION_FILE");
        cmd.env("FERRITE_MAX_RAM_MB", effective_ram_mb.to_string());
        if !self.store.jvm_args.trim().is_empty() {
            cmd.env("FERRITE_JVM_ARGS", self.store.jvm_args.trim());
        }

        // Mirror root/parent assets/skins into the instance working directory so ferrite-client
        // loads the exact same custom skins and capes as the launcher.
        let inst_skins = instance.join("assets").join("skins");
        let mut has_local_skin = false;
        for src_dir in [
            self.root.join("assets").join("skins"),
            self.root.parent().map(|p| p.join("assets").join("skins")).unwrap_or_default(),
        ] {
            if let Ok(entries) = fs::read_dir(&src_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        let _ = fs::create_dir_all(&inst_skins);
                        let _ = fs::copy(&path, inst_skins.join(entry.file_name()));
                        has_local_skin = true;
                    }
                }
            }
        }
        if has_local_skin {
            let extras_path = instance.join("ferrite-extras.txt");
            let existing = fs::read_to_string(&extras_path).unwrap_or_default();
            if !existing.lines().any(|l| l.starts_with("custom_skin")) {
                let mut updated = existing;
                if !updated.is_empty() && !updated.ends_with('\n') {
                    updated.push('\n');
                }
                updated.push_str("custom_skin:true\n");
                let _ = fs::write(&extras_path, updated);
            }
        }

        cmd.current_dir(&instance);
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        match cmd.spawn() {
            Ok(mut child) => {
                let buf = Arc::new(Mutex::new(LogBuffer {
                    file: log_file,
                    lines: VecDeque::with_capacity(400),
                }));
                if let Ok(mut b) = buf.lock() {
                    b.push(
                        "launcher",
                        &format!(
                            "Started Minecraft {} as {} ({}x{}, {} MB)",
                            version.label,
                            profile.username,
                            DEFAULT_WIDTH,
                            DEFAULT_HEIGHT,
                            effective_ram_mb
                        ),
                    );
                }
                if let Some(out) = child.stdout.take() {
                    spawn_pump(out, Arc::clone(&buf), "out", ctx.clone());
                }
                if let Some(err) = child.stderr.take() {
                    spawn_pump(err, Arc::clone(&buf), "err", ctx.clone());
                }

                self.store.last_selected = Some(profile.username);
                self.store.last_version = Some(version.id.to_string());
                let _ = self.store.save(&self.store_path);

                self.log_buf = Some(buf);
                if self.store.discord_rpc {
                    self.discord.set(DiscordActivity::Playing {
                        version: version.label.to_string(),
                        started_unix: stamp,
                    });
                }
                let restore_on_exit = self.store.hide_on_launch;
                let (exit_tx, exit_rx) = mpsc::channel();
                self.running_child = Some(exit_rx);
                self.session_started = Some((version.label.to_string(), stamp));
                if restore_on_exit {
                    #[cfg(target_os = "windows")]
                    {
                        win_visibility::capture_launcher_hwnd();
                        win_visibility::set_launcher_visible(false);
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
                let wake_ctx = ctx.clone();
                let _ = thread::Builder::new()
                    .name("ferrite-child-wait".into())
                    .spawn(move || {
                        let res = child.wait();
                        let _ = exit_tx.send(res);
                        if restore_on_exit {
                            #[cfg(target_os = "windows")]
                            win_visibility::set_launcher_visible(true);
                            wake_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                            wake_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            wake_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        }
                        wake_ctx.request_repaint();
                    });
                self.status_msg = None;
            }
            Err(e) => {
                self.status_msg = Some((format!("Launch failed: {e}"), true));
            }
        }
    }
}

impl eframe::App for FerriteGlassApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "windows")]
        {
            win_visibility::capture_launcher_hwnd();
            if win_visibility::take_restore_requested() {
                win_visibility::set_launcher_visible(true);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.last_interaction = Instant::now();
            }
            if win_visibility::take_exit_requested() {
                win_visibility::set_tray_visible(false);
                self.discord.shutdown();
                std::process::exit(0);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            #[cfg(target_os = "windows")]
            win_visibility::set_tray_visible(false);
            self.discord.shutdown();
            std::process::exit(0);
        }

        let mut prepared_ver: Option<String> = None;
        if let Ok(mut p) = self.prep_state.lock()
            && p.done_ok
        {
            p.done_ok = false;
            prepared_ver = Some(p.ver_id.clone());
        }
        if let Some(ver_id) = prepared_ver {
            self.refresh_source(&ver_id, false);
        }

        let child_done = self.running_child.as_ref().map(|rx| rx.try_recv());
        if let Some(res) = child_done {
            match res {
                Ok(Ok(status)) => {
                    let code = status.code().unwrap_or(1);
                    self.status_msg = Some((
                        if code == 0 {
                            "".into()
                        } else {
                            format!("Exited with code {code}")
                        },
                        code != 0,
                    ));
                    self.running_child = None;
                    self.worlds_cache = None;
                    let now_unix = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    if let Some((ver_label, started)) = self.session_started.take() {
                        let stats = self.store.version_stats.entry(ver_label).or_default();
                        stats.total_play_secs = stats
                            .total_play_secs
                            .saturating_add(now_unix.saturating_sub(started));
                        if now_unix > 0 {
                            stats.last_played_unix = Some(now_unix);
                        }
                    }
                    let _ = self.store.save(&self.store_path);

                    if self.store.discord_rpc {
                        self.discord.set(DiscordActivity::InLauncher);
                    }
                    if self.store.hide_on_launch {
                        #[cfg(target_os = "windows")]
                        win_visibility::set_launcher_visible(true);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        self.last_interaction = Instant::now();
                    }
                }
                Ok(Err(e)) => {
                    self.status_msg = Some((format!("Process error: {e}"), true));
                    self.running_child = None;
                    self.session_started = None;
                    self.worlds_cache = None;
                    if self.store.discord_rpc {
                        self.discord.set(DiscordActivity::InLauncher);
                    }
                    if self.store.hide_on_launch {
                        #[cfg(target_os = "windows")]
                        win_visibility::set_launcher_visible(true);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        self.last_interaction = Instant::now();
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.running_child = None;
                    self.session_started = None;
                }
            }
        }

        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        #[cfg(target_os = "windows")]
        let hidden = minimized || win_visibility::is_launcher_hidden();
        #[cfg(not(target_os = "windows"))]
        let hidden = minimized;
        if hidden {
            return;
        }

        let had_events = ctx.input(|i| !i.events.is_empty());
        if had_events {
            self.last_interaction = Instant::now();
        }

        let (reveal, held) = self.opening_phase(ctx);

        let sky_time = self.sky_started.elapsed().as_secs_f32();
        paint_animated_sky(
            &ctx.layer_painter(egui::LayerId::background()),
            ctx.screen_rect(),
            sky_time,
        );
        if self.opening.is_none() && self.running_child.is_none() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        egui::SidePanel::left("ferrite_glass_rail")
            .resizable(false)
            .exact_width(232.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: 14,
                        right: 8,
                        top: 14,
                        bottom: 14,
                    }),
            )
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(GLASS_PLATE)
                    .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                    .corner_radius(CornerRadius::same(RADIUS_PANEL))
                    .inner_margin(egui::Margin::symmetric(14, 16))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(ui.available_height());

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Instances")
                                    .font(FontId::proportional(13.0))
                                    .color(INK_QUIET),
                            );
                        });

                        ui.add_space(8.0);

                        for (idx, ver) in VERSIONS.iter().enumerate() {
                            let selected = self.selected_version == idx && self.page == Page::Play;
                            let (has_exe, has_res) = self.version_status(*ver);
                            let ready = has_exe && has_res;

                            let (row_rect, row_resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 52.0),
                                Sense::click(),
                            );
                            let bg = if selected {
                                GLASS_SELECTED
                            } else if row_resp.hovered() {
                                GLASS_BUTTON
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter().rect_filled(
                                row_rect,
                                CornerRadius::same(RADIUS_ROW),
                                bg,
                            );

                            let icon_rect = Rect::from_min_size(
                                Pos2::new(row_rect.left() + 10.0, row_rect.center().y - 16.0),
                                Vec2::splat(32.0),
                            );
                            draw_grass_block_mark(
                                ui.painter(),
                                icon_rect,
                                self.grass_tex.as_ref(),
                                8,
                            );

                            ui.painter().text(
                                Pos2::new(icon_rect.right() + 12.0, row_rect.center().y - 8.0),
                                egui::Align2::LEFT_CENTER,
                                format!("Minecraft {}", ver.label),
                                FontId::new(14.0, egui::FontFamily::Name("heading".into())),
                                INK_FULL,
                            );

                            let dot_c = Pos2::new(
                                icon_rect.right() + 15.0,
                                row_rect.center().y + 8.0,
                            );
                            ui.painter().circle_filled(
                                dot_c,
                                3.2,
                                if ready { GLASS_LIVE } else { GLASS_WARN },
                            );
                            ui.painter().text(
                                Pos2::new(dot_c.x + 8.0, dot_c.y),
                                egui::Align2::LEFT_CENTER,
                                if ready {
                                    format!("Ready · {}", ver.label)
                                } else {
                                    "Missing files".to_string()
                                },
                                FontId::proportional(11.5),
                                INK_QUIET,
                            );

                            if row_resp.clicked() {
                                self.selected_version = idx;
                                self.page = Page::Play;
                                self.store.last_version = Some(ver.id.to_string());
                                let _ = self.store.save(&self.store_path);
                                self.ensure_source_cached(ver.id);
                            }
                            ui.add_space(4.0);
                        }

                        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                            ui.label(
                                RichText::new(concat!("Ferrite ", env!("CARGO_PKG_VERSION")))
                                    .font(FontId::proportional(11.5))
                                    .color(INK_DIM),
                            );
                            ui.add_space(8.0);

                            for (target_page, icon, label) in [
                                (Some(Page::Console), Icon::Terminal, "Console"),
                                (Some(Page::Settings), Icon::Sliders, "Settings"),
                                (None, Icon::Folder, "Game Folder"),
                            ] {
                                let active = target_page.is_some_and(|tp| self.page == tp);
                                let (r_rect, r_resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 36.0),
                                    Sense::click(),
                                );
                                if active || r_resp.hovered() {
                                    ui.painter().rect_filled(
                                        r_rect,
                                        CornerRadius::same(RADIUS_CONTROL),
                                        if active { GLASS_SELECTED } else { GLASS_BUTTON },
                                    );
                                }
                                let fg = if active {
                                    INK_FULL
                                } else if r_resp.hovered() {
                                    INK_STRONG
                                } else {
                                    INK_SOFT
                                };
                                draw_icon(
                                    ui.painter(),
                                    Pos2::new(r_rect.left() + 16.0, r_rect.center().y),
                                    icon,
                                    if active { GLASS_ACCENT_SOFT } else { fg },
                                );
                                ui.painter().text(
                                    Pos2::new(r_rect.left() + 34.0, r_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    label,
                                    FontId::proportional(13.0),
                                    fg,
                                );
                                if r_resp.clicked() {
                                    if let Some(tp) = target_page {
                                        self.page = tp;
                                    } else {
                                        self.open_instances_folder();
                                    }
                                }
                                ui.add_space(2.0);
                            }
                        });
                    });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin {
                        left: 24,
                        right: 28,
                        top: 14,
                        bottom: 20,
                    }),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(GLASS_PLATE)
                        .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                        .corner_radius(CornerRadius::same(RADIUS_LARGE))
                        .inner_margin(egui::Margin::symmetric(6, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (p, label) in [
                                    (Page::Play, "Home"),
                                    (Page::Profiles, "Profiles"),
                                    (Page::Settings, "Settings"),
                                    (Page::Console, "Console"),
                                ] {
                                    let active = self.page == p;
                                    let (pill_rect, pill_resp) = ui.allocate_exact_size(
                                        Vec2::new(72.0, 30.0),
                                        Sense::click(),
                                    );
                                    let fill = if active {
                                        GLASS_HOVER
                                    } else if pill_resp.hovered() {
                                        GLASS_SELECTED
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    ui.painter().rect_filled(
                                        pill_rect,
                                        CornerRadius::same(RADIUS_CONTROL),
                                        fill,
                                    );
                                    ui.painter().text(
                                        pill_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        label,
                                        FontId::proportional(13.0),
                                        if active { INK_FULL } else { INK_SOFT },
                                    );
                                    if pill_resp.clicked() {
                                        self.page = p;
                                    }
                                }
                            });
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let active_prof = self
                            .selected_profile
                            .and_then(|i| self.store.profiles.get(i));
                        let active_name = active_prof
                            .map(|p| p.username.clone())
                            .unwrap_or_else(|| "Select Profile".to_string());

                        let name_font = FontId::proportional(13.0);
                        let name_w = ui.fonts(|f| {
                            f.layout_no_wrap(active_name.clone(), name_font.clone(), INK_FULL)
                                .size()
                                .x
                        });
                        let chip_w = (8.0 + 24.0 + 10.0 + name_w + 14.0).max(126.0);

                        let (chip_rect, chip_resp) =
                            ui.allocate_exact_size(Vec2::new(chip_w, 40.0), Sense::click());
                        ui.painter().rect_filled(
                            chip_rect,
                            CornerRadius::same(RADIUS_LARGE),
                            if chip_resp.hovered() {
                                GLASS_HOVER
                            } else {
                                GLASS_PLATE
                            },
                        );
                        ui.painter().rect_stroke(
                            chip_rect,
                            CornerRadius::same(RADIUS_LARGE),
                            Stroke::new(1.0_f32, GLASS_BORDER),
                            egui::StrokeKind::Inside,
                        );
                        let av_rect = Rect::from_min_size(
                            Pos2::new(chip_rect.left() + 8.0, chip_rect.center().y - 12.0),
                            Vec2::splat(24.0),
                        );
                        let top_tex = active_prof.and_then(|p| {
                            self.skin_heads
                                .entry(p.username.clone())
                                .or_insert_with(|| {
                                    load_profile_skin_head(&self.root, &p.username, ctx)
                                })
                                .as_ref()
                        });
                        draw_profile_avatar(
                            ui.painter(),
                            av_rect,
                            &active_name,
                            top_tex,
                            7,
                        );
                        ui.painter().text(
                            Pos2::new(av_rect.right() + 10.0, chip_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            active_name,
                            name_font,
                            INK_FULL,
                        );
                        let popup_id = ui.make_persistent_id("profile_switcher_popup");
                        if chip_resp.clicked() {
                            ui.memory_mut(|mem| mem.toggle_popup(popup_id));
                        }
                        egui::popup::popup_below_widget(
                            ui,
                            popup_id,
                            &chip_resp,
                            egui::PopupCloseBehavior::CloseOnClickOutside,
                            |ui| {
                                ui.set_min_width(chip_w.max(180.0));
                                ui.visuals_mut().selection.bg_fill = GLASS_HOVER;
                                ui.visuals_mut().selection.stroke = Stroke::new(1.0_f32, INK_FULL);
                                if self.store.profiles.is_empty() {
                                    if ui.button("Create Profile...").clicked() {
                                        self.page = Page::Profiles;
                                        self.adding_profile = true;
                                        self.new_username.clear();
                                        ui.memory_mut(|mem| mem.close_popup());
                                    }
                                } else {
                                    for i in 0..self.store.profiles.len() {
                                        let username = self.store.profiles[i].username.clone();
                                        let is_selected = self.selected_profile == Some(i);
                                        if ui.selectable_label(is_selected, &username).clicked() {
                                            self.selected_profile = Some(i);
                                            self.store.last_selected = Some(username);
                                            let _ = self.store.save(&self.store_path);
                                            ui.memory_mut(|mem| mem.close_popup());
                                        }
                                    }
                                }
                            },
                        );
                    });
                });

                match self.page {
                    Page::Play => {
                        let active_ver = VERSIONS[self.selected_version];
                        let sync_snap = self.bin_sync.lock().map(|s| s.clone()).unwrap_or_default();
                        let (has_exe, has_res) = (
                            sync_snap.client_ready || resolve_client_exe(&self.root, active_ver.exe).is_some(),
                            resources_ready(&self.root.join(active_ver.resources)),
                        );
                        let installed = has_exe && has_res;
                        let prep_snap = self.prep_state.lock().map(|p| p.clone()).unwrap_or_default();
                        let is_preparing = prep_snap.active && prep_snap.ver_id == active_ver.id;
                        let cached_source = self.source_cache.get(active_ver.id).cloned();
                        let is_running = self.running_child.is_some();
                        let can_click_primary = if is_running || is_preparing || sync_snap.client_replacing {
                            false
                        } else if !has_exe {
                            !sync_snap.active
                        } else if !has_res {
                            !prep_snap.active
                        } else {
                            self.selected_profile.is_some()
                        };

                        ui.add_space(34.0);

                        ui.horizontal(|ui| {
                            let (logo_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(54.0), Sense::hover());
                            draw_grass_block_mark(
                                ui.painter(),
                                logo_rect,
                                self.grass_tex.as_ref(),
                                14,
                            );
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new(format!("Minecraft {}", active_ver.label))
                                    .font(FontId::new(
                                        42.0,
                                        egui::FontFamily::Name("display".into()),
                                    ))
                                    .color(INK_FULL),
                            );
                        });

                        ui.add_space(6.0);
                        let ver_stats = self
                            .store
                            .version_stats
                            .get(active_ver.label)
                            .copied()
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format_played_line(
                                ver_stats.total_play_secs,
                                ver_stats.last_played_unix,
                            ))
                            .font(FontId::proportional(14.0))
                            .color(INK_QUIET),
                        );

                        let source_text = match &cached_source {
                            Some(mc_sources::DetectionOutcome::PreparedCache { display, .. }) => {
                                format!("Source: {display}")
                            }
                            Some(mc_sources::DetectionOutcome::LocalSource(s)) => {
                                format!("Source: {}", s.display_label())
                            }
                            Some(mc_sources::DetectionOutcome::Missing { .. }) => {
                                "Source: Not found locally".to_string()
                            }
                            None => "Source: Not scanned".to_string(),
                        };
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(source_text)
                                    .font(FontId::proportional(12.0))
                                    .color(INK_DIM),
                            );
                            if ui.small_button("Refresh").clicked() && !prep_snap.active {
                                self.refresh_source(active_ver.id, true);
                                self.start_binary_sync(ctx.clone(), false);
                                self.status_msg = None;
                            }
                        });

                        ui.add_space(26.0);

                        ui.horizontal(|ui| {
                            let play_label = if is_running {
                                "Running..."
                            } else if sync_snap.client_replacing {
                                "Updating Client..."
                            } else if is_preparing {
                                "Preparing..."
                            } else if !has_exe {
                                if sync_snap.active {
                                    "Installing Client..."
                                } else if sync_snap.failed {
                                    "Retry Install"
                                } else {
                                    "Install Client"
                                }
                            } else if !installed {
                                if matches!(
                                    cached_source,
                                    Some(mc_sources::DetectionOutcome::LocalSource(_))
                                ) {
                                    "Prepare"
                                } else {
                                    "Local Files Needed"
                                }
                            } else {
                                "Play"
                            };
                            let sense = if can_click_primary {
                                Sense::click()
                            } else {
                                Sense::hover()
                            };
                            let (play_rect, play_resp) =
                                ui.allocate_exact_size(Vec2::new(172.0, 52.0), sense);
                            let play_fill = if !can_click_primary {
                                GLASS_BUTTON
                            } else if play_resp.is_pointer_button_down_on() {
                                GLASS_ACCENT_PRESSED
                            } else if play_resp.hovered() {
                                GLASS_ACCENT_HOVER
                            } else {
                                GLASS_ACCENT
                            };
                            ui.painter().rect_filled(
                                play_rect,
                                CornerRadius::same(RADIUS_LARGE),
                                play_fill,
                            );
                            if !can_click_primary {
                                ui.painter().rect_stroke(
                                    play_rect,
                                    CornerRadius::same(RADIUS_LARGE),
                                    Stroke::new(1.0_f32, GLASS_BORDER),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            ui.painter().text(
                                play_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                play_label,
                                FontId::new(16.0, egui::FontFamily::Name("heading".into())),
                                if can_click_primary {
                                    Color32::WHITE
                                } else {
                                    INK_DIM
                                },
                            );

                            if can_click_primary && play_resp.clicked() {
                                if !has_exe {
                                    self.start_binary_sync(ctx.clone(), true);
                                } else if !installed {
                                    match self.source_cache.get(active_ver.id).cloned() {
                                        Some(mc_sources::DetectionOutcome::LocalSource(src)) => {
                                            self.start_local_prepare(
                                                ctx.clone(),
                                                active_ver.id.to_string(),
                                                src,
                                            );
                                        }
                                        Some(mc_sources::DetectionOutcome::Missing { error, .. }) => {
                                            self.status_msg = Some((error, true));
                                        }
                                        _ => {
                                            self.refresh_source(active_ver.id, true);
                                            if let Some(mc_sources::DetectionOutcome::LocalSource(src)) =
                                                self.source_cache.get(active_ver.id).cloned()
                                            {
                                                self.start_local_prepare(
                                                    ctx.clone(),
                                                    active_ver.id.to_string(),
                                                    src,
                                                );
                                            } else if let Some(mc_sources::DetectionOutcome::Missing { error, .. }) =
                                                self.source_cache.get(active_ver.id)
                                            {
                                                self.status_msg = Some((error.clone(), true));
                                            }
                                        }
                                    }
                                } else {
                                    self.launch_game(ctx);
                                }
                            }

                            let (dir_rect, dir_resp) =
                                ui.allocate_exact_size(Vec2::splat(52.0), Sense::click());
                            ui.painter().rect_filled(
                                dir_rect,
                                CornerRadius::same(RADIUS_LARGE),
                                if dir_resp.hovered() {
                                    GLASS_HOVER
                                } else {
                                    GLASS_BUTTON
                                },
                            );
                            ui.painter().rect_stroke(
                                dir_rect,
                                CornerRadius::same(RADIUS_LARGE),
                                Stroke::new(1.0_f32, GLASS_BORDER),
                                egui::StrokeKind::Inside,
                            );
                            draw_icon(ui.painter(), dir_rect.center(), Icon::Folder, INK_STRONG);
                            if dir_resp.on_hover_text("Open Game Folder").clicked() {
                                self.open_instances_folder();
                            }
                        });

                        if !sync_snap.message.is_empty() && (sync_snap.active || sync_snap.is_error || !has_exe || prep_snap.message.is_empty()) {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(&sync_snap.message)
                                    .font(FontId::proportional(12.5))
                                    .color(if sync_snap.is_error {
                                        GLASS_DANGER
                                    } else {
                                        GLASS_ACCENT_SOFT
                                    }),
                            );
                        } else if !prep_snap.message.is_empty() && prep_snap.ver_id == active_ver.id {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(&prep_snap.message)
                                    .font(FontId::proportional(12.5))
                                    .color(if prep_snap.is_error {
                                        GLASS_DANGER
                                    } else {
                                        GLASS_LIVE
                                    }),
                            );
                        } else if let Some((msg, is_err)) = &self.status_msg {
                            if !msg.is_empty() {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(msg)
                                        .font(FontId::proportional(12.5))
                                        .color(if *is_err { GLASS_DANGER } else { GLASS_LIVE }),
                                );
                            }
                        }

                        ui.add_space(28.0);

                        let panel_h = (ui.available_height() - 4.0).max(150.0);
                        egui::Frame::new()
                            .fill(GLASS_PLATE)
                            .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                            .corner_radius(CornerRadius::same(RADIUS_PANEL))
                            .inner_margin(egui::Margin::symmetric(20, 16))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.set_min_height(panel_h - 32.0);

                                ui.label(
                                    RichText::new("Worlds")
                                        .font(FontId::new(
                                            15.0,
                                            egui::FontFamily::Name("heading".into()),
                                        ))
                                        .color(INK_FULL),
                                );

                                ui.add_space(10.0);

                                let worlds = self.cached_worlds();
                                if worlds.is_empty() {
                                    ui.label(
                                        RichText::new("No worlds saved in this instance yet.")
                                            .font(FontId::proportional(13.0))
                                            .color(INK_DIM),
                                    );
                                } else {
                                    egui::ScrollArea::vertical().show(ui, |ui| {
                                        for (wname, wdate) in &worlds {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(wname)
                                                        .font(FontId::proportional(13.5))
                                                        .color(INK_FULL),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(wdate)
                                                                .font(FontId::monospace(11.5))
                                                                .color(INK_DIM),
                                                        );
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                        }
                                    });
                                }
                            });
                    }

                    Page::Profiles => {
                        ui.add_space(18.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), 36.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    RichText::new("Profiles")
                                        .font(FontId::new(
                                            26.0,
                                            egui::FontFamily::Name("display".into()),
                                        ))
                                        .color(INK_FULL),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let label = if self.adding_profile
                                            && !self.store.profiles.is_empty()
                                        {
                                            "Cancel"
                                        } else {
                                            "+ New Profile"
                                        };
                                        let (np_rect, np_resp) = ui.allocate_exact_size(
                                            Vec2::new(112.0, 34.0),
                                            Sense::click(),
                                        );
                                        let np_fill = if np_resp.hovered() {
                                            GLASS_HOVER
                                        } else {
                                            GLASS_SELECTED
                                        };
                                        ui.painter().rect_filled(
                                            np_rect,
                                            CornerRadius::same(RADIUS_CONTROL),
                                            np_fill,
                                        );
                                        ui.painter().rect_stroke(
                                            np_rect,
                                            CornerRadius::same(RADIUS_CONTROL),
                                            Stroke::new(1.0_f32, GLASS_BORDER),
                                            egui::StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            np_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            label,
                                            FontId::proportional(13.0),
                                            INK_FULL,
                                        );
                                        if np_resp.clicked() {
                                            self.adding_profile = !self.adding_profile;
                                            self.new_username.clear();
                                            self.status_msg = None;
                                        }
                                    },
                                );
                            },
                        );

                        ui.add_space(14.0);

                        if self.adding_profile {
                            egui::Frame::new()
                                .fill(GLASS_PLATE)
                                .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                                .corner_radius(CornerRadius::same(RADIUS_ROW))
                                .inner_margin(egui::Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(ui.available_width(), 34.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let input_w = (ui.available_width() - 88.0).max(160.0);
                                            let edit = egui::TextEdit::singleline(
                                                &mut self.new_username,
                                            )
                                            .hint_text("Enter username...")
                                            .font(FontId::proportional(14.0))
                                            .vertical_align(egui::Align::Center)
                                            .frame(false)
                                            .desired_width(input_w);
                                            let resp = ui.add_sized(Vec2::new(input_w, 34.0), edit);
                                            if resp.has_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                            {
                                                self.add_profile();
                                            }

                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let create_btn = egui::Button::new(
                                                        RichText::new("Create")
                                                            .font(FontId::proportional(13.0))
                                                            .color(INK_FULL),
                                                    )
                                                    .fill(GLASS_BUTTON)
                                                    .stroke(Stroke::NONE)
                                                    .corner_radius(CornerRadius::same(
                                                        RADIUS_CONTROL,
                                                    ))
                                                    .min_size(Vec2::new(76.0, 34.0));
                                                    if ui.add(create_btn).clicked() {
                                                        self.add_profile();
                                                    }
                                                },
                                            );
                                        },
                                    );
                                });

                            if let Some((msg, true)) = &self.status_msg {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(msg)
                                        .font(FontId::proportional(12.0))
                                        .color(GLASS_DANGER),
                                );
                            }

                            ui.add_space(10.0);
                        }

                        let mut newly_selected = None;
                        let mut to_remove = None;
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (i, prof) in self.store.profiles.iter().enumerate() {
                                let active = self.selected_profile == Some(i);
                                egui::Frame::new()
                                    .fill(if active { GLASS_SELECTED } else { GLASS_PLATE })
                                    .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                                    .corner_radius(CornerRadius::same(RADIUS_ROW))
                                    .inner_margin(egui::Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(ui.available_width(), 32.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                let (rect, resp) = ui.allocate_exact_size(
                                                    Vec2::new(
                                                        (ui.available_width() - 36.0).max(160.0),
                                                        32.0,
                                                    ),
                                                    Sense::click(),
                                                );
                                                let av_rect = Rect::from_min_size(
                                                    Pos2::new(
                                                        rect.left(),
                                                        rect.center().y - 14.0,
                                                    ),
                                                    Vec2::splat(28.0),
                                                );
                                                let row_tex = self
                                                    .skin_heads
                                                    .entry(prof.username.clone())
                                                    .or_insert_with(|| {
                                                        load_profile_skin_head(
                                                            &self.root,
                                                            &prof.username,
                                                            ctx,
                                                        )
                                                    })
                                                    .as_ref();
                                                draw_profile_avatar(
                                                    ui.painter(),
                                                    av_rect,
                                                    &prof.username,
                                                    row_tex,
                                                    7,
                                                );
                                                ui.painter().text(
                                                    Pos2::new(
                                                        av_rect.right() + 12.0,
                                                        rect.center().y,
                                                    ),
                                                    egui::Align2::LEFT_CENTER,
                                                    &prof.username,
                                                    FontId::proportional(14.0),
                                                    INK_FULL,
                                                );
                                                if active {
                                                    ui.painter().text(
                                                        Pos2::new(
                                                            rect.right() - 10.0,
                                                            rect.center().y,
                                                        ),
                                                        egui::Align2::RIGHT_CENTER,
                                                        "Active",
                                                        FontId::proportional(12.0),
                                                        GLASS_ACCENT_SOFT,
                                                    );
                                                }
                                                if resp.clicked() {
                                                    newly_selected = Some(i);
                                                }

                                                let (t_rect, t_resp) = ui.allocate_exact_size(
                                                    Vec2::splat(32.0),
                                                    Sense::click(),
                                                );
                                                draw_icon(
                                                    ui.painter(),
                                                    t_rect.center(),
                                                    Icon::Trash,
                                                    if t_resp.hovered() {
                                                        GLASS_DANGER
                                                    } else {
                                                        INK_DIM
                                                    },
                                                );
                                                if t_resp.clicked() {
                                                    to_remove = Some(i);
                                                }
                                            },
                                        );
                                    });
                                ui.add_space(6.0);
                            }
                        });
                        if let Some(idx) = newly_selected {
                            self.selected_profile = Some(idx);
                            if let Some(p) = self.store.profiles.get(idx) {
                                self.store.last_selected = Some(p.username.clone());
                            }
                            let _ = self.store.save(&self.store_path);
                        }
                        if let Some(idx) = to_remove {
                            self.store.remove_at(idx);
                            let _ = self.store.save(&self.store_path);
                            self.selected_profile = if self.store.profiles.is_empty() {
                                self.adding_profile = true;
                                None
                            } else {
                                Some(idx.min(self.store.profiles.len() - 1))
                            };
                        }
                    }
                    Page::Settings => {
                        ui.add_space(18.0);
                        ui.label(
                            RichText::new("Settings")
                                .font(FontId::new(26.0, egui::FontFamily::Name("display".into())))
                                .color(INK_FULL),
                        );
                        ui.add_space(14.0);

                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                egui::Frame::new()
                                    .fill(GLASS_PLATE)
                                    .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                                    .corner_radius(CornerRadius::same(RADIUS_PANEL))
                                    .inner_margin(egui::Margin::symmetric(20, 18))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Hide window on launch")
                                            .font(FontId::proportional(14.0))
                                            .color(INK_FULL),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if glass_switch(ui, &mut self.store.hide_on_launch) {
                                                let _ = self.store.save(&self.store_path);
                                            }
                                        },
                                    );
                                });
                                ui.add_space(12.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Discord Rich Presence")
                                            .font(FontId::proportional(14.0))
                                            .color(INK_FULL),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if glass_switch(ui, &mut self.store.discord_rpc) {
                                                self.discord.set(if self.store.discord_rpc {
                                                    DiscordActivity::InLauncher
                                                } else {
                                                    DiscordActivity::Off
                                                });
                                                let _ = self.store.save(&self.store_path);
                                            }
                                        },
                                    );
                                });
                                ui.add_space(12.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Launch in fullscreen")
                                            .font(FontId::proportional(14.0))
                                            .color(INK_FULL),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if glass_switch(ui, &mut self.store.fullscreen) {
                                                let _ = self.store.save(&self.store_path);
                                            }
                                        },
                                    );
                                });
                                ui.add_space(12.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Opening animation")
                                            .font(FontId::proportional(14.0))
                                            .color(INK_FULL),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if glass_switch(ui, &mut self.store.opening_animation) {
                                                let _ = self.store.save(&self.store_path);
                                            }
                                        },
                                    );
                                });
                                ui.add_space(18.0);
                                ui.separator();
                                ui.add_space(14.0);

                                let active_ver = VERSIONS[self.selected_version];
                                let env_override = env::var("FERRITE_MINECRAFT_DIR")
                                    .ok()
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty());

                                ui.label(
                                    RichText::new("Minecraft Files (Offline)")
                                        .font(FontId::new(
                                            15.0,
                                            egui::FontFamily::Name("heading".into()),
                                        ))
                                        .color(INK_FULL),
                                );
                                ui.add_space(6.0);

                                if let Some(val) = &env_override {
                                    ui.label(
                                        RichText::new(format!(
                                            "Overridden by FERRITE_MINECRAFT_DIR: {val}"
                                        ))
                                        .font(FontId::proportional(12.0))
                                        .color(GLASS_WARN),
                                    );
                                    ui.add_space(4.0);
                                }

                                let (status_line, diag_lines) = match self.source_cache.get(active_ver.id) {
                                    Some(mc_sources::DetectionOutcome::PreparedCache {
                                        state,
                                        display,
                                        diagnostics,
                                    }) => {
                                        let kind_tag = match state {
                                            mc_sources::CacheState::Marked(_) => "verified",
                                            mc_sources::CacheState::Unmarked => "unmarked",
                                        };
                                        (
                                            format!("{} source ({kind_tag}): {display}", active_ver.label),
                                            diagnostics.clone(),
                                        )
                                    }
                                    Some(mc_sources::DetectionOutcome::LocalSource(s)) => (
                                        format!("{} source: {}", active_ver.label, s.display_label()),
                                        s.diagnostics.clone(),
                                    ),
                                    Some(mc_sources::DetectionOutcome::Missing {
                                        error,
                                        checked,
                                        diagnostics,
                                    }) => {
                                        let mut lines = diagnostics.clone();
                                        if !checked.is_empty() {
                                            lines.insert(0, format!("Checked {} folder(s)", checked.len()));
                                        }
                                        (error.clone(), lines)
                                    }
                                    None => (format!("{} source: Not scanned", active_ver.label), Vec::new()),
                                };
                                ui.label(
                                    RichText::new(status_line)
                                        .font(FontId::proportional(12.0))
                                        .color(INK_QUIET),
                                );
                                for d in diag_lines.iter().take(2) {
                                    ui.label(
                                        RichText::new(d)
                                            .font(FontId::proportional(11.0))
                                            .color(INK_DIM),
                                    );
                                }
                                ui.add_space(8.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Custom folder:")
                                            .font(FontId::proportional(13.0))
                                            .color(INK_SOFT),
                                    );
                                    let edit_w = (ui.available_width() - 4.0).max(160.0);
                                    let edit = egui::TextEdit::singleline(&mut self.custom_dir_input)
                                        .hint_text("Auto-detect installed launchers...")
                                        .desired_width(edit_w);
                                    ui.add(edit);
                                });
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button("Apply").clicked() {
                                        let trimmed = self.custom_dir_input.trim();
                                        self.store.custom_minecraft_dir =
                                            (!trimmed.is_empty()).then(|| trimmed.to_string());
                                        let _ = self.store.save(&self.store_path);
                                        self.source_cache.clear();
                                        self.refresh_source(active_ver.id, false);
                                    }
                                    if ui.button("Clear / Auto-Detect").clicked() {
                                        self.custom_dir_input.clear();
                                        self.store.custom_minecraft_dir = None;
                                        let _ = self.store.save(&self.store_path);
                                        self.source_cache.clear();
                                        self.refresh_source(active_ver.id, true);
                                    }
                                    if ui.button("Refresh").clicked() {
                                        self.refresh_source(active_ver.id, true);
                                    }
                                });
                            });

                        ui.add_space(12.0);
                        egui::Frame::new()
                            .fill(GLASS_PLATE)
                            .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                            .corner_radius(CornerRadius::same(RADIUS_PANEL))
                            .inner_margin(egui::Margin::symmetric(16, 14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let (sync_active, sync_msg, sync_err) = self
                                    .bin_sync
                                    .lock()
                                    .map(|s| (s.active, s.message.clone(), s.is_error))
                                    .unwrap_or((false, String::new(), false));
                                let upd = manual_update_state()
                                    .lock()
                                    .map(|s| s.clone())
                                    .unwrap_or_default();
                                let busy = sync_active || upd.checking || upd.updating;
                                let has_updates = upd.has_launcher_update
                                    || upd.has_client_update
                                    || upd.has_prepare_update;

                                ui.label(
                                    RichText::new("Updates")
                                        .font(FontId::proportional(14.0))
                                        .color(INK_FULL),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let check_label = if upd.checking {
                                        "Checking..."
                                    } else {
                                        "Check for updates"
                                    };
                                    if ui
                                        .add_enabled(!busy, egui::Button::new(check_label))
                                        .clicked()
                                    {
                                        start_manual_update_check(
                                            self.root.clone(),
                                            ui.ctx().clone(),
                                        );
                                    }
                                    if has_updates {
                                        let apply_label = if upd.updating {
                                            "Updating..."
                                        } else {
                                            "Update now"
                                        };
                                        if ui
                                            .add_enabled(!busy, egui::Button::new(apply_label))
                                            .clicked()
                                        {
                                            start_manual_update_apply(
                                                self.root.clone(),
                                                Arc::clone(&self.bin_sync),
                                                ui.ctx().clone(),
                                            );
                                        }
                                    }
                                });

                                let (status_text, status_color) =
                                    if upd.updating && sync_active && !sync_msg.is_empty() {
                                        (
                                            sync_msg,
                                            if sync_err {
                                                egui::Color32::from_rgb(248, 113, 113)
                                            } else {
                                                INK_QUIET
                                            },
                                        )
                                    } else if !upd.status.is_empty() {
                                        let color = if upd.is_error {
                                            egui::Color32::from_rgb(248, 113, 113)
                                        } else if has_updates {
                                            egui::Color32::from_rgb(251, 191, 36)
                                        } else if !upd.checking && !upd.updating {
                                            egui::Color32::from_rgb(134, 239, 172)
                                        } else {
                                            INK_QUIET
                                        };
                                        (upd.status, color)
                                    } else {
                                        ("Not checked yet.".to_string(), INK_DIM)
                                    };
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(status_text)
                                        .font(FontId::proportional(12.0))
                                        .color(status_color),
                                );
                            });
                        ui.add_space(16.0);
                        });
                    }

                    Page::Console => {
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Console")
                                    .font(FontId::new(
                                        26.0,
                                        egui::FontFamily::Name("display".into()),
                                    ))
                                    .color(INK_FULL),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Clear").clicked()
                                    && let Some(buf) = &self.log_buf
                                    && let Ok(mut b) = buf.lock()
                                {
                                    b.lines.clear();
                                }
                            });
                        });
                        ui.add_space(12.0);
                        egui::Frame::new()
                            .fill(GLASS_PLATE)
                            .stroke(Stroke::new(1.0_f32, GLASS_BORDER))
                            .corner_radius(CornerRadius::same(RADIUS_PANEL))
                            .inner_margin(egui::Margin::symmetric(16, 14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.set_min_height((ui.available_height() - 16.0).max(260.0));
                                egui::ScrollArea::vertical()
                                    .stick_to_bottom(true)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        if let Some(buf) = &self.log_buf
                                            && let Ok(b) = buf.lock()
                                            && !b.lines.is_empty()
                                        {
                                            for line in &b.lines {
                                                ui.label(
                                                    RichText::new(line)
                                                        .font(FontId::monospace(12.0))
                                                        .color(INK_SOFT),
                                                );
                                            }
                                        } else {
                                            ui.label(
                                                RichText::new("No logs recorded yet.")
                                                    .font(FontId::monospace(12.0))
                                                    .color(INK_DIM),
                                            );
                                        }
                                    });
                            });
                    }
                }
            });

        if self.opening.is_some() {
            let t = reveal.clamp(0.0, 1.0);
            // Smooth cubic ease-out dissolve
            let ease = 1.0 - (1.0 - t).powi(3);
            let gone = 1.0 - ease;
            let bg_alpha = (gone * 255.0_f32).round() as u8;
            let splash_bg = Color32::from_rgba_unmultiplied(0x14, 0x16, 0x1d, bg_alpha);

            egui::Area::new(egui::Id::new("ferrite_opening_overlay"))
                .order(egui::Order::Foreground)
                .fixed_pos(Pos2::ZERO)
                .show(ctx, |ui| {
                    let screen = ctx.screen_rect();
                    let resp = ui.allocate_rect(screen, Sense::click());
                    if resp.clicked() || ctx.input(|i| !i.keys_down.is_empty()) {
                        self.skip_opening();
                    }

                    let p = ui.painter();
                    p.rect_filled(screen, CornerRadius::ZERO, splash_bg);

                    let c = screen.center();
                    let burst = 1.0 - (1.0 - (held / 0.95).clamp(0.0, 1.0)).powi(4);
                    // Rings expand smoothly outward as the splash dissolves
                    let ring_scale = 1.0 + ease * 0.45;
                    let ring_alpha = ((burst * gone) * 52.0_f32).round() as u8;
                    let ring_stroke = Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(0xe6, 0x56, 0x20, ring_alpha),
                    );
                    for base_r in [120.0_f32, 185.0_f32] {
                        let r = base_r * (0.72 + 0.28 * burst) * ring_scale;
                        p.line_segment([Pos2::new(c.x, c.y - r * 0.58), Pos2::new(c.x + r, c.y)], ring_stroke);
                        p.line_segment([Pos2::new(c.x + r, c.y), Pos2::new(c.x, c.y + r * 0.58)], ring_stroke);
                        p.line_segment([Pos2::new(c.x, c.y + r * 0.58), Pos2::new(c.x - r, c.y)], ring_stroke);
                        p.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x, c.y - r * 0.58)], ring_stroke);
                    }

                    let tick_alpha = ((burst * gone) * 95.0_f32).round() as u8;
                    let tick_stroke = Stroke::new(
                        1.5_f32,
                        Color32::from_rgba_unmultiplied(0xe6, 0x56, 0x20, tick_alpha),
                    );
                    let inset = 34.0;
                    let len = 14.0;
                    let tl = Pos2::new(screen.left() + inset, screen.top() + inset);
                    let tr = Pos2::new(screen.right() - inset, screen.top() + inset);
                    let bl = Pos2::new(screen.left() + inset, screen.bottom() - inset);
                    let br = Pos2::new(screen.right() - inset, screen.bottom() - inset);
                    p.line_segment([tl, Pos2::new(tl.x + len, tl.y)], tick_stroke);
                    p.line_segment([tl, Pos2::new(tl.x, tl.y + len)], tick_stroke);
                    p.line_segment([tr, Pos2::new(tr.x - len, tr.y)], tick_stroke);
                    p.line_segment([tr, Pos2::new(tr.x, tr.y + len)], tick_stroke);
                    p.line_segment([bl, Pos2::new(bl.x + len, bl.y)], tick_stroke);
                    p.line_segment([bl, Pos2::new(bl.x, bl.y - len)], tick_stroke);
                    p.line_segment([br, Pos2::new(br.x - len, br.y)], tick_stroke);
                    p.line_segment([br, Pos2::new(br.x, br.y - len)], tick_stroke);

                    let letters = ["F", "E", "R", "R", "I", "T", "E"];
                    let font = FontId::new(72.0_f32 * (1.0 + ease * 0.08), egui::FontFamily::Name("display".into()));
                    let tracking = 6.0_f32 + ease * 8.0_f32;
                    let widths: Vec<f32> = ui.fonts(|f| {
                        letters
                            .iter()
                            .map(|ch| {
                                f.layout_no_wrap((*ch).to_owned(), font.clone(), Color32::WHITE)
                                    .size()
                                    .x
                            })
                            .collect()
                    });
                    let total_w: f32 =
                        widths.iter().sum::<f32>() + tracking * (letters.len() as f32 - 1.0_f32);
                    let mut cursor_x = c.x - total_w * 0.5_f32;
                    let base_y = c.y;

                    for (i, (ch, &w)) in letters.iter().zip(widths.iter()).enumerate() {
                        let at = held - (i as f32) * STAGGER_SEC;
                        let prog = 1.0 - (1.0 - (at / ENTER_SEC).clamp(0.0, 1.0)).powi(5);
                        let alpha = ((prog * gone) * 255.0_f32).round() as u8;
                        let rise = 14.0_f32 * (1.0_f32 - prog);

                        let shadow =
                            Color32::from_rgba_unmultiplied(0xc4, 0x36, 0x16, alpha / 3);
                        p.text(
                            Pos2::new(cursor_x + w * 0.5_f32 + 1.5, base_y + rise + 2.0),
                            egui::Align2::CENTER_CENTER,
                            *ch,
                            font.clone(),
                            shadow,
                        );

                        let color = Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, alpha);
                        p.text(
                            Pos2::new(cursor_x + w * 0.5_f32, base_y + rise),
                            egui::Align2::CENTER_CENTER,
                            *ch,
                            font.clone(),
                            color,
                        );
                        cursor_x += w + tracking;
                    }
                });
        }
    }
}

fn self_update_if_needed() {
    let Ok(current_exe) = env::current_exe() else {
        return;
    };

    let mut old_os = current_exe.clone().into_os_string();
    old_os.push(".old");
    let old_exe = PathBuf::from(old_os);
    let _ = fs::remove_file(&old_exe);

    if env::var_os("FERRITE_NO_SELF_UPDATE").is_some() {
        return;
    }

    let Ok(manifest) = fetch_remote_manifest() else {
        return;
    };
    let Some(launcher) = manifest.launcher else {
        return;
    };
    let Ok(expected) = validate_sha256_hex(&launcher.sha256) else {
        return;
    };
    let Ok(local_hash) = file_sha256_hex(&current_exe) else {
        return;
    };
    if local_hash.eq_ignore_ascii_case(&expected) {
        return;
    }
    if validate_download_url(&launcher.url, TRUSTED_MANIFEST_HOST).is_err() {
        return;
    }

    let Ok(tmp_exe) = unique_tmp_path_beside(&current_exe) else {
        return;
    };
    let mut guard = DownloadTempGuard::new(tmp_exe.clone());
    let dl_agent = make_ureq_agent(10, 60);
    let Ok(dl_resp) = dl_agent.get(&launcher.url).call() else {
        return;
    };
    if validate_download_url(dl_resp.get_url(), TRUSTED_MANIFEST_HOST).is_err() {
        return;
    }
    let content_length = dl_resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    let staged_target = tmp_exe.with_extension("staged");
    if stream_verify_and_install(
        dl_resp.into_reader(),
        &staged_target,
        &expected,
        launcher.size,
        content_length,
        |_, _| {},
    )
    .is_err()
    {
        let _ = fs::remove_file(&staged_target);
        return;
    }
    guard.disarm();

    if fs::rename(&current_exe, &old_exe).is_err() {
        let _ = fs::remove_file(&staged_target);
        return;
    }
    if fs::rename(&staged_target, &current_exe).is_err() {
        let _ = fs::rename(&old_exe, &current_exe);
        let _ = fs::remove_file(&staged_target);
        return;
    }

    if Command::new(&current_exe)
        .args(env::args_os().skip(1))
        .spawn()
        .is_ok()
    {
        std::process::exit(0);
    }
}

fn main() -> eframe::Result {
    self_update_if_needed();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Ferrite")
        .with_inner_size([920.0, 560.0])
        .with_min_inner_size([720.0, 460.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "Ferrite",
        options,
        Box::new(|cc| Ok(Box::new(FerriteGlassApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_ignores_legacy_remote_fields() {
        let raw = r#"{
            "launcher": { "url": "https://example.com/launcher.exe", "sha256": "aa" },
            "client": { "url": "https://example.com/client.exe", "sha256": "bb", "size": 123 },
            "prepare": { "url": "https://example.com/prepare.exe", "sha256": "dd" },
            "resources": {
                "26.3": { "url": "https://example.com/resources-26.3.zip", "sha256": "cc" }
            }
        }"#;
        let parsed: RemoteManifest = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.launcher.unwrap().sha256, "aa");
        let client = parsed.client.unwrap();
        assert_eq!(client.sha256, "bb");
        assert_eq!(client.size, Some(123));
        assert_eq!(parsed.prepare.unwrap().sha256, "dd");

        let minimal = r#"{}"#;
        let parsed_empty: RemoteManifest = serde_json::from_str(minimal).unwrap();
        assert!(parsed_empty.launcher.is_none());
        assert!(parsed_empty.client.is_none());
        assert!(parsed_empty.prepare.is_none());
    }

    #[test]
    fn url_and_sha256_validators() {
        assert!(
            validate_download_url(
                "https://ferritecloudmc.blob.core.windows.net/ferrite/ferrite-client.exe",
                TRUSTED_MANIFEST_HOST
            )
            .is_ok()
        );
        assert!(
            validate_download_url(
                "https://FERRITECLOUDMC.BLOB.CORE.WINDOWS.NET:443/ferrite/ferrite-client.exe",
                TRUSTED_MANIFEST_HOST
            )
            .is_ok()
        );
        for bad in [
            "http://ferritecloudmc.blob.core.windows.net/ferrite/ferrite-client.exe",
            "https://evil.example.com/ferrite/ferrite-client.exe",
            "https://user@ferritecloudmc.blob.core.windows.net/ferrite/ferrite-client.exe",
            "https://ferritecloudmc.blob.core.windows.net:8443/ferrite/ferrite-client.exe",
            "https:///missing-host",
        ] {
            assert!(
                validate_download_url(bad, TRUSTED_MANIFEST_HOST).is_err(),
                "should reject {bad}"
            );
        }

        let good_upper = "A".repeat(64);
        assert_eq!(validate_sha256_hex(&good_upper).unwrap(), "a".repeat(64));
        assert!(validate_sha256_hex(&"a".repeat(63)).is_err());
        assert!(validate_sha256_hex(&"g".repeat(64)).is_err());
        assert!(validate_sha256_hex("").is_err());
    }

    #[test]
    fn stream_verify_and_install_atomic_and_rejects_bad_streams() {
        use sha2::{Digest, Sha256};

        struct TestDir(PathBuf);
        impl Drop for TestDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir = TestDir(env::temp_dir().join(format!(
            "ferrite-launcher-stream-test-{}",
            uuid::Uuid::new_v4()
        )));
        fs::create_dir_all(&dir.0).unwrap();
        let dest = dir.0.join("ferrite-client.exe");

        let payload = b"hello ferrite binary";
        let payload_hash = format!("{:x}", Sha256::digest(payload));
        let mut progress_seen = 0u64;
        stream_verify_and_install(
            io::Cursor::new(payload),
            &dest,
            &payload_hash.to_ascii_uppercase(),
            Some(payload.len() as u64),
            Some(payload.len() as u64),
            |done, _| progress_seen = done,
        )
        .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), payload);
        assert_eq!(progress_seen, payload.len() as u64);
        assert!(
            fs::read_dir(&dir.0)
                .unwrap()
                .flatten()
                .all(|e| e.path().extension().and_then(|x| x.to_str()) != Some("tmp"))
        );

        // Replacement succeeds atomically.
        let payload2 = b"updated ferrite binary v2";
        let payload2_hash = format!("{:x}", Sha256::digest(payload2));
        stream_verify_and_install(
            io::Cursor::new(payload2),
            &dest,
            &payload2_hash,
            Some(payload2.len() as u64),
            None,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(fs::read(&dest).unwrap(), payload2);

        // Mismatched SHA-256 leaves existing file intact and deletes temp file.
        assert!(
            stream_verify_and_install(
                io::Cursor::new(b"corrupt"),
                &dest,
                &payload2_hash,
                None,
                None,
                |_, _| {},
            )
            .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), payload2);

        // Truncated (size mismatch) rejected.
        let short = b"short";
        let short_hash = format!("{:x}", Sha256::digest(short));
        assert!(
            stream_verify_and_install(
                io::Cursor::new(short),
                &dest,
                &short_hash,
                Some(100),
                None,
                |_, _| {},
            )
            .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), payload2);

        // Oversized rejected immediately.
        let long = vec![0x42u8; 1024];
        let long_hash = format!("{:x}", Sha256::digest(&long));
        assert!(
            stream_verify_and_install(
                io::Cursor::new(long),
                &dest,
                &long_hash,
                Some(10),
                None,
                |_, _| {},
            )
            .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), payload2);

        // 0-byte stream rejected.
        let empty_hash = format!("{:x}", Sha256::digest(b""));
        assert!(
            stream_verify_and_install(
                io::Cursor::new(b""),
                &dest,
                &empty_hash,
                Some(0),
                None,
                |_, _| {},
            )
            .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), payload2);

        // Zero leftover .tmp files.
        assert!(
            fs::read_dir(&dir.0)
                .unwrap()
                .flatten()
                .all(|e| e.path().extension().and_then(|x| x.to_str()) != Some("tmp"))
        );
    }

    #[test]
    fn default_version_is_26_4() {
        assert_eq!(VERSIONS[0].id, "26.4");
        assert!(VERSIONS.iter().any(|v| v.id == "26.2"));
        assert!(VERSIONS.iter().any(|v| v.id == "26.4"));
    }

    #[test]
    fn resources_ready_requires_ferrite_resources_json() {
        let dir = env::temp_dir().join(format!(
            "ferrite-launcher-test-ready-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert!(!resources_ready(&dir));
        fs::write(dir.join(".sha256"), "deadbeef").unwrap();
        assert!(!resources_ready(&dir));
        fs::write(dir.join("ferrite-resources.json"), r#"{"schema":7}"#).unwrap();
        assert!(resources_ready(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_store_loads_legacy_json_without_custom_dir() {
        let raw = r#"{"profiles":[],"last_version":"26.3","allocated_ram_mb":4096}"#;
        let parsed: ProfileStore = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.last_version.as_deref(), Some("26.3"));
        assert!(parsed.custom_minecraft_dir.is_none());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resolve_launcher_hwnd_ignores_foreign_windows() {
        assert_eq!(win_visibility::resolve_launcher_hwnd(), 0);
    }
}
