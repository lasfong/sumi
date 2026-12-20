//! Deep-Link (`sumi://inspect?symbol=FPT&as_of=2026-11-26&tf=1D`) parser and
//! Authenticated Single-Instance Loopback IPC (`<SUMI_DATA_DIR>/runtime.lock` `0600`).
//!
//! Allows upstream **Yumeko.app** (or terminal / macOS LaunchServices / Windows `HKCU\...\sumi`)
//! to focus an already-running Sumi Desktop window and switch directly to the requested symbol,
//! timeframe, and Point-in-Time `as_of` date without spawning duplicate instances.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sumi_data::{
    infer_vn_exchange_for_ticker, sumi_data_dir, write_private_file_0600, yumeko_data_dir,
};
use tauri::{AppHandle, Emitter, Manager};
use url::Url;
use uuid::Uuid;

use crate::state::AppState;

pub const DEEPLINK_EVENT_NAME: &str = "sumi:deeplink";
const RUNTIME_LOCK_FILE: &str = "runtime.lock";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeepLinkPayload {
    pub raw_url: String,
    pub action: String,
    pub ticker: String,
    pub symbol: String,
    pub as_of: Option<String>,
    pub interval: Option<String>,
    pub tab: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RuntimeLockRecord {
    pid: u32,
    port: u16,
    nonce: String,
    started_at_ms: i64,
}

/// Parses `sumi://inspect?symbol=FPT&as_of=2026-11-26&tf=1D` (or `HOSE:FPT`, `interval=...`, `tab=...`).
#[must_use]
pub fn parse_sumi_deeplink(raw: &str) -> Option<DeepLinkPayload> {
    let trimmed = raw.trim();
    if !trimmed.to_ascii_lowercase().starts_with("sumi://") {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    let action = parsed
        .host_str()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "inspect".to_owned());

    let mut raw_sym: Option<String> = None;
    let mut as_of: Option<String> = None;
    let mut interval: Option<String> = None;
    let mut tab: Option<String> = None;

    for (k, v) in parsed.query_pairs() {
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match k.to_ascii_lowercase().as_str() {
            "symbol" | "ticker" | "sym" => raw_sym = Some(val.to_ascii_uppercase()),
            "as_of" | "asof" | "date" => {
                if val.len() == 10 && chrono::NaiveDate::parse_from_str(val, "%Y-%m-%d").is_ok() {
                    as_of = Some(val.to_owned());
                }
            }
            "tf" | "interval" | "timeframe" => interval = Some(normalize_interval_param(val)),
            "tab" | "panel" => tab = Some(val.to_ascii_lowercase()),
            _ => {}
        }
    }

    // Fallback: `sumi://inspect/FPT`
    if raw_sym.is_none() {
        let seg = parsed.path().trim_matches('/');
        if !seg.is_empty() {
            raw_sym = Some(seg.to_ascii_uppercase());
        }
    }

    let raw_sym = raw_sym?;
    let (ticker, symbol) = if let Some((ex, sym)) = raw_sym.split_once(':') {
        (format!("{ex}:{sym}"), sym.to_owned())
    } else {
        let is_idx = matches!(
            raw_sym.as_str(),
            "VNINDEX" | "VN30" | "HNXINDEX" | "HNX30" | "UPCOMINDEX" | "VNXALL"
        );
        let ex = infer_vn_exchange_for_ticker(&raw_sym, is_idx);
        (format!("{ex}:{raw_sym}"), raw_sym)
    };

    Some(DeepLinkPayload {
        raw_url: trimmed.to_owned(),
        action,
        ticker,
        symbol,
        as_of,
        interval,
        tab,
    })
}

fn normalize_interval_param(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1m" | "m1" => "1m".to_owned(),
        "5m" | "m5" => "5m".to_owned(),
        "15m" | "m15" => "15m".to_owned(),
        "30m" | "m30" => "30m".to_owned(),
        "1h" | "h1" | "60m" => "1h".to_owned(),
        "4h" | "h4" | "240m" => "4h".to_owned(),
        "1w" | "w1" | "w" => "1W".to_owned(),
        "1mo" | "mn1" | "month" => "1M".to_owned(),
        _ if raw.trim() == "1M" => "1M".to_owned(),
        _ => "1D".to_owned(),
    }
}

/// Scans process CLI arguments for a `sumi://...` URI.
#[must_use]
pub fn extract_deeplink_from_args(args: &[String]) -> Option<String> {
    args.iter()
        .skip(1)
        .find(|a| a.trim().to_ascii_lowercase().starts_with("sumi://"))
        .cloned()
}

fn lock_path_for(data_dir: &Path) -> PathBuf {
    data_dir.join(RUNTIME_LOCK_FILE)
}

/// Checks whether a local OS process `pid` is still alive so stale `runtime.lock` files left behind
/// after a crash never misidentify a reused ephemeral TCP port as Sumi/Yumeko (`MED-03`).
#[must_use]
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(
                dw_desired_access: u32,
                b_inherit_handle: i32,
                dw_process_id: u32,
            ) -> *mut core::ffi::c_void;
            fn GetExitCodeProcess(h_process: *mut core::ffi::c_void, lp_exit_code: *mut u32)
            -> i32;
            fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            false
        } else {
            let mut exit_code: u32 = 0;
            let ok = unsafe { GetExitCodeProcess(handle, &mut exit_code) != 0 };
            unsafe {
                let _ = CloseHandle(handle);
            }
            ok && exit_code == STILL_ACTIVE
        }
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        true
    }
}

/// Removes `<data_dir>/runtime.lock` on clean shutdown if and only if owned by the current PID.
pub fn cleanup_runtime_lock_if_owned(data_dir: &Path) {
    let lp = lock_path_for(data_dir);
    if let Ok(raw) = fs::read_to_string(&lp)
        && let Ok(rec) = serde_json::from_str::<RuntimeLockRecord>(&raw)
        && rec.pid == std::process::id()
    {
        let _ = fs::remove_file(&lp);
    }
}

/// Attempts to forward a `sumi://` URI to an already-running Sumi Desktop instance over loopback.
/// Returns `true` if delivered and acknowledged (`200 OK` + Sumi ACK), meaning the secondary process can exit.
pub fn try_forward_to_running_instance(raw_url: &str, data_dir: Option<&Path>) -> bool {
    let dir = data_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(sumi_data_dir);
    let lp = lock_path_for(&dir);
    let Ok(raw) = fs::read_to_string(&lp) else {
        return false;
    };
    let Ok(rec) = serde_json::from_str::<RuntimeLockRecord>(&raw) else {
        return false;
    };
    if !is_pid_alive(rec.pid) {
        let _ = fs::remove_file(&lp);
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], rec.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(450)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));

    let body = serde_json::json!({ "url": raw_url }).to_string();
    let req = format!(
        "POST /deeplink HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Sumi-Nonce: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        rec.port,
        rec.nonce,
        body.len(),
        body
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    resp.starts_with("HTTP/1.1 200")
        && (resp.contains("\"app\":\"sumi\"") || resp.ends_with("\r\n\r\nOK"))
}

/// Starts the authenticated loopback listener on `127.0.0.1:0`, writes `runtime.lock` (`0600`),
/// and forwards valid `sumi://` invocations to the Tauri main window as `"sumi:deeplink"`.
pub fn start_single_instance_ipc_listener(app: AppHandle, data_dir: PathBuf) {
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return;
    };
    let Ok(local_addr) = listener.local_addr() else {
        return;
    };
    let nonce = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let lock = RuntimeLockRecord {
        pid: std::process::id(),
        port: local_addr.port(),
        nonce: nonce.clone(),
        started_at_ms: chrono::Utc::now().timestamp_millis(),
    };
    if let Ok(bytes) = serde_json::to_vec_pretty(&lock) {
        let _ = write_private_file_0600(&lock_path_for(&data_dir), &bytes);
    }

    std::thread::Builder::new()
        .name("sumi-ipc-loopback".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let nonce_cl = nonce.clone();
                let app_cl = app.clone();
                let _ = std::thread::spawn(move || {
                    handle_ipc_connection(stream, &nonce_cl, &app_cl);
                });
            }
        })
        .ok();
}

/// Delivers a parsed deep-link payload to the running frontend (or queues it in `pending_deeplink`
/// when received during cold-start before React attaches its event listener) and focuses `"main"`.
pub fn dispatch_deeplink_payload(app: &AppHandle, payload: DeepLinkPayload) {
    if let Some(state) = app.try_state::<AppState>() {
        if state.frontend_ready.load(Ordering::Acquire) {
            let _ = app.emit(DEEPLINK_EVENT_NAME, &payload);
        } else if let Ok(mut pending) = state.pending_deeplink.lock() {
            *pending = Some(payload);
        }
    } else {
        let _ = app.emit(DEEPLINK_EVENT_NAME, &payload);
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[must_use]
fn constant_time_eq_str(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() || ab.is_empty() {
        return false;
    }
    let mut diff = 0_u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn handle_ipc_connection(mut stream: TcpStream, expected_nonce: &str, app: &AppHandle) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).is_err() {
        return;
    }
    let mut content_len: usize = 0;
    let mut provided_nonce = String::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    break;
                }
                if let Some((k, v)) = trimmed.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0).min(8_192);
                    } else if k.eq_ignore_ascii_case("x-sumi-nonce") {
                        provided_nonce = v.trim().to_owned();
                    }
                }
            }
        }
    }

    if !constant_time_eq_str(&provided_nonce, expected_nonce) {
        let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    }

    let mut body = vec![0_u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body).is_err() {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    }

    let url_str = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("url").and_then(|u| u.as_str()).map(ToOwned::to_owned));

    if let Some(raw_url) = url_str
        && let Some(payload) = parse_sumi_deeplink(&raw_url)
    {
        dispatch_deeplink_payload(app, payload);
        let ack = b"{\"ok\":true,\"app\":\"sumi\"}";
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            ack.len()
        );
        let _ = stream.write_all(hdr.as_bytes());
        let _ = stream.write_all(ack);
    } else {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
    }
}

// ============================================================================
// Companion Bridge (Sumi -> Yumeko.app): `yumeko://ask?...` & Loopback IPC
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YumekoLaunchResultDto {
    pub launched: bool,
    pub delivery: String,
    pub url: String,
    pub symbol: String,
    pub timeframe: String,
    pub as_of: Option<String>,
    pub evidence_path: Option<String>,
    pub message: String,
}

/// Extracts a clean primary symbol from either a standard ticker (`"HOSE:FPT"`) or a synthetic
/// spread/ratio expression (`"(HOSE:FPT / HOSE:VCB) * 100"` -> `"FPT"`, `LOW-01`).
#[must_use]
pub fn normalize_plain_symbol(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_uppercase();
    for token in
        trimmed.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '/' | '*' | '+' | ','))
    {
        let tok = token.trim();
        if tok.is_empty() {
            continue;
        }
        let candidate = if let Some((_, sym)) = tok.split_once(':') {
            sym.trim()
        } else {
            tok
        };
        if candidate.chars().any(|c| c.is_ascii_alphabetic()) {
            return candidate.to_owned();
        }
    }
    if let Some((_, sym)) = trimmed.split_once(':') {
        sym.trim().to_owned()
    } else {
        trimmed
    }
}

/// Builds a canonical `yumeko://ask?symbol=FPT&tf=1D&as_of=...&evidence=...` URI.
#[must_use]
pub fn build_yumeko_ask_url(
    symbol: &str,
    timeframe: &str,
    as_of: Option<&str>,
    evidence_path: Option<&str>,
) -> String {
    let clean_sym = normalize_plain_symbol(symbol);
    let clean_tf = timeframe.trim();
    let eff_tf = if clean_tf.is_empty() { "1D" } else { clean_tf };
    let mut u = Url::parse("yumeko://ask").expect("static valid url");
    {
        let mut qp = u.query_pairs_mut();
        qp.append_pair("symbol", &clean_sym);
        qp.append_pair("tf", eff_tf);
        if let Some(d) = as_of.map(str::trim).filter(|s| !s.is_empty()) {
            qp.append_pair("as_of", d);
        }
        if let Some(ev) = evidence_path.map(str::trim).filter(|s| !s.is_empty()) {
            qp.append_pair("evidence", ev);
        }
    }
    u.to_string()
}

/// Attempts to deliver a `yumeko://ask?...` command directly to an already-running Yumeko Desktop
/// loopback listener (`<YUMEKO_DATA_DIR>/runtime.lock` with `X-Yumeko-Nonce`, `< 10ms`).
pub fn try_forward_to_running_yumeko(
    raw_url: &str,
    symbol: &str,
    timeframe: &str,
    as_of: Option<&str>,
    evidence_path: Option<&str>,
    yumeko_data_dir_override: Option<&Path>,
) -> bool {
    let dir = yumeko_data_dir_override
        .map(Path::to_path_buf)
        .unwrap_or_else(yumeko_data_dir);
    let lp = lock_path_for(&dir);
    let Ok(raw) = fs::read_to_string(&lp) else {
        return false;
    };
    let Ok(rec) = serde_json::from_str::<RuntimeLockRecord>(&raw) else {
        return false;
    };
    if !is_pid_alive(rec.pid) {
        let _ = fs::remove_file(&lp);
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], rec.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));

    let body = serde_json::json!({
        "url": raw_url,
        "symbol": normalize_plain_symbol(symbol),
        "timeframe": timeframe,
        "as_of": as_of,
        "evidence_path": evidence_path,
    })
    .to_string();
    let req = format!(
        "POST /deeplink HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Yumeko-Nonce: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        rec.port,
        rec.nonce,
        body.len(),
        body
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    resp.starts_with("HTTP/1.1 200")
        && (resp.contains("\"app\":\"yumeko\"") || resp.ends_with("\r\n\r\nOK"))
}

#[cfg(target_os = "macos")]
fn try_spawn_yumeko_os(raw_url: &str) -> Result<String, String> {
    let home = sumi_data::user_home_dir();
    let candidates = [
        home.join("Applications").join("Yumeko.app"),
        PathBuf::from("/Applications/Yumeko.app"),
    ];
    for app_path in candidates {
        if app_path.exists() {
            let status = std::process::Command::new("/usr/bin/open")
                .arg("-a")
                .arg(&app_path)
                .arg("--args")
                .arg(raw_url)
                .status()
                .map_err(|e| format!("Không thể khởi chạy {}: {e}", app_path.display()))?;
            if status.success() {
                return Ok(format!("macos_bundle:{}", app_path.display()));
            }
        }
    }
    // Fallback to LaunchServices `yumeko://` scheme
    let status = std::process::Command::new("/usr/bin/open")
        .arg(raw_url)
        .status()
        .map_err(|e| format!("Không thể mở yumeko:// qua LaunchServices: {e}"))?;
    if status.success() {
        Ok("macos_url_scheme".to_owned())
    } else {
        Err(
            "Chưa tìm thấy ~/Applications/Yumeko.app. Hãy cài đặt Yumeko (chạy ./scripts/build-macos-app.sh bên kho yumeko).".to_owned(),
        )
    }
}

#[cfg(target_os = "windows")]
fn try_spawn_yumeko_os(raw_url: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(local_appdata).join("Programs").join("Yumeko");
        for exe_name in ["yumeko-desktop.exe", "Yumeko.exe"] {
            let exe = base.join(exe_name);
            if exe.is_file() {
                std::process::Command::new(&exe)
                    .arg(raw_url)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| format!("Không thể khởi chạy {}: {e}", exe.display()))?;
                return Ok(format!("windows_exe:{}", exe.display()));
            }
        }
    }

    let status = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", raw_url])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Không thể mở yumeko:// trên Windows: {e}"))?;
    if status.success() {
        Ok("windows_url_scheme".to_owned())
    } else {
        Err(
            "Chưa tìm thấy %LOCALAPPDATA%\\Programs\\Yumeko\\yumeko-desktop.exe. Hãy cài đặt Yumeko bằng build-windows-app.ps1.".to_owned(),
        )
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn try_spawn_yumeko_os(raw_url: &str) -> Result<String, String> {
    if std::process::Command::new("yumeko-desktop")
        .arg(raw_url)
        .spawn()
        .is_ok()
    {
        return Ok("linux_bin".to_owned());
    }
    let status = std::process::Command::new("xdg-open")
        .arg(raw_url)
        .status()
        .map_err(|e| format!("Không thể mở yumeko://: {e}"))?;
    if status.success() {
        Ok("linux_url_scheme".to_owned())
    } else {
        Err("Không tìm thấy yumeko-desktop trên máy.".to_owned())
    }
}

/// Focuses an already-running `Yumeko.app` / `yumeko-desktop.exe` over authenticated loopback IPC
/// (`<YUMEKO_DATA_DIR>/runtime.lock` + `X-Yumeko-Nonce`), or launches the installed bundle if stopped.
pub fn launch_or_focus_yumeko(
    symbol: &str,
    timeframe: &str,
    as_of: Option<&str>,
    verdict_path_opt: Option<&str>,
    yumeko_data_dir_override: Option<&Path>,
) -> Result<YumekoLaunchResultDto, String> {
    let clean_sym = normalize_plain_symbol(symbol);
    if clean_sym.is_empty() {
        return Err("Thiếu mã cổ phiếu để gửi sang Yumeko AI.".to_owned());
    }
    let clean_tf = if timeframe.trim().is_empty() {
        "1D".to_owned()
    } else {
        timeframe.trim().to_owned()
    };
    let clean_as_of = as_of
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let clean_ev = verdict_path_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let url = build_yumeko_ask_url(
        &clean_sym,
        &clean_tf,
        clean_as_of.as_deref(),
        clean_ev.as_deref(),
    );

    if try_forward_to_running_yumeko(
        &url,
        &clean_sym,
        &clean_tf,
        clean_as_of.as_deref(),
        clean_ev.as_deref(),
        yumeko_data_dir_override,
    ) {
        return Ok(YumekoLaunchResultDto {
            launched: true,
            delivery: "loopback".to_owned(),
            url,
            symbol: clean_sym.clone(),
            timeframe: clean_tf,
            as_of: clean_as_of,
            evidence_path: clean_ev,
            message: format!(
                "Đã gửi luận điểm KT01 @{clean_sym} và bật cửa sổ Yumeko AI lên tiền cảnh."
            ),
        });
    }

    let delivery = try_spawn_yumeko_os(&url)?;
    Ok(YumekoLaunchResultDto {
        launched: true,
        delivery,
        url,
        symbol: clean_sym.clone(),
        timeframe: clean_tf,
        as_of: clean_as_of,
        evidence_path: clean_ev,
        message: format!("Đã khởi chạy Yumeko.app với luận điểm KT01 @{clean_sym}."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sumi_inspect_deeplinks_with_exchange_inference_and_as_of() {
        let p = parse_sumi_deeplink("sumi://inspect?symbol=fpt&as_of=2026-11-26&tf=1h&tab=yumeko")
            .expect("valid deeplink");
        assert_eq!(p.action, "inspect");
        assert_eq!(p.ticker, "HOSE:FPT");
        assert_eq!(p.symbol, "FPT");
        assert_eq!(p.as_of.as_deref(), Some("2026-11-26"));
        assert_eq!(p.interval.as_deref(), Some("1h"));
        assert_eq!(p.tab.as_deref(), Some("yumeko"));

        let p2 = parse_sumi_deeplink("sumi://inspect?ticker=HNX:PVS&tf=1W").unwrap();
        assert_eq!(p2.ticker, "HNX:PVS");
        assert_eq!(p2.interval.as_deref(), Some("1W"));
        assert!(p2.as_of.is_none());

        assert!(parse_sumi_deeplink("https://example.com").is_none());
    }

    #[test]
    fn launch_or_focus_yumeko_forwards_authenticated_loopback_request_with_nonce() {
        let tmp = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let nonce = "test_yumeko_nonce_abcdef123456";

        let lock = RuntimeLockRecord {
            pid: std::process::id(),
            port,
            nonce: nonce.to_owned(),
            started_at_ms: 1_764_300_000_000,
        };
        fs::write(
            tmp.path().join(RUNTIME_LOCK_FILE),
            serde_json::to_vec_pretty(&lock).unwrap(),
        )
        .unwrap();

        let srv_handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let mut content_len = 0usize;
            let mut got_nonce = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let t = line.trim();
                if t.is_empty() {
                    break;
                }
                if let Some((k, v)) = t.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    } else if k.eq_ignore_ascii_case("x-yumeko-nonce") {
                        got_nonce = v.trim().to_owned();
                    }
                }
            }
            let mut body = vec![0u8; content_len];
            reader.read_exact(&mut body).unwrap();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK");
            (req_line, got_nonce, String::from_utf8(body).unwrap())
        });

        let res = launch_or_focus_yumeko(
            "HOSE:FPT",
            "1D",
            Some("2026-11-28"),
            Some("/tmp/kt01_verdicts/2026-11-28/FPT_12345678.json"),
            Some(tmp.path()),
        )
        .expect("loopback delivery must succeed");

        assert!(res.launched);
        assert_eq!(res.delivery, "loopback");
        assert_eq!(res.symbol, "FPT");
        assert!(res.url.starts_with("yumeko://ask?"));

        let (req_line, got_nonce, body_str) = srv_handle.join().unwrap();
        assert!(req_line.starts_with("POST /deeplink HTTP/1.1"));
        assert_eq!(got_nonce, nonce);
        let parsed: serde_json::Value = serde_json::from_str(&body_str).unwrap();
        assert_eq!(parsed["symbol"], "FPT");
        assert_eq!(parsed["timeframe"], "1D");
        assert_eq!(parsed["as_of"], "2026-11-28");
        assert_eq!(
            parsed["evidence_path"],
            "/tmp/kt01_verdicts/2026-11-28/FPT_12345678.json"
        );
    }

    #[test]
    fn constant_time_nonce_eq_rejects_empty_and_mismatch() {
        assert!(!constant_time_eq_str("", ""));
        assert!(!constant_time_eq_str("short", "longer"));
        assert!(!constant_time_eq_str("sumi_nonce_111", "sumi_nonce_112"));
        assert!(constant_time_eq_str(
            "sumi_nonce_verify_998877",
            "sumi_nonce_verify_998877"
        ));
    }

    #[test]
    fn normalize_plain_symbol_extracts_primary_leg_and_dead_pid_lock_is_cleaned() {
        assert_eq!(normalize_plain_symbol("HOSE:FPT"), "FPT");
        assert_eq!(normalize_plain_symbol("HOSE:FPT / HOSE:VCB"), "FPT");
        assert_eq!(normalize_plain_symbol("(HNX:PVS / HOSE:GAS) * 100"), "PVS");

        let tmp = tempfile::tempdir().unwrap();
        let lp = tmp.path().join(RUNTIME_LOCK_FILE);
        let stale = RuntimeLockRecord {
            pid: 999_999_999,
            port: 65_432,
            nonce: "dead_nonce".to_owned(),
            started_at_ms: 1,
        };
        fs::write(&lp, serde_json::to_vec_pretty(&stale).unwrap()).unwrap();
        assert!(!try_forward_to_running_instance(
            "sumi://inspect?symbol=FPT",
            Some(tmp.path())
        ));
        assert!(
            !lp.exists(),
            "stale runtime.lock with dead PID must be removed automatically"
        );
    }
}
