//! Read-Only First-Party Bridge to Doraemi `/personal/v1/*` (`Sumi v3.4.0` Wave 1).
//!
//! Architectural & Security Invariants (`AGENTS.md`):
//! 1. **100% Read-Only (`Method::GET` exclusively):** Zero `POST`/`PUT`/`PATCH`/`DELETE` methods
//!    exist in this module, and Sumi NEVER requests `"personal:write"`.
//! 2. **Scope-Aware `0-Login` Shared `VaultEnvelopeV1`:** Reads `creds.scope` (`split_whitespace()`)
//!    unioned with `creds.granted_scopes`. Automatically borrows Yumeko's shared `VaultEnvelopeV1`
//!    session (`<YUMEKO_CONFIG_DIR>/doraemi_sync.json`) when Sumi's standalone session lacks
//!    `"personal:read"` (preventing `Session Shadowing`), while preserving the 16s PID-checked
//!    cross-process `RefreshFileLockGuard`.
//! 3. **Exact `VND` Decimal Normalization:** Scales legacy `kVND` (`0 < price < 1000`) fills by
//!    `* 1000` on decimal digits without floating-point drift, classifies `Equity` / `ETF` /
//!    `CoveredWarrant (CW)`, resolves `UPCOM/HNX -> HOSE` exchange migrations, and backfills
//!    missing `1D` (`Splits` & `Unadjusted`) candles for historical `2021–2025` symbols.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use reqwest::Method;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::cafef_importer::{is_vn_covered_warrant_ticker, is_vn_etf_or_fund_ticker};
use crate::paths::{sumi_config_dir, write_private_file_0600, yumeko_config_dir};
use crate::provider::MarketDataProvider;
use crate::storage::SqliteMarketStore;
use crate::types::{
    Adjustment, BarQueryMode, Interval, OhlcvBar, SeriesKey, SymbolKey,
    infer_vn_exchange_for_ticker,
};

pub const DORAEMI_VAULT_AAD: &str = "doraemi_sync";
pub const PERSONAL_READ_SCOPE: &str = "personal:read";
pub const PORTFOLIO_READ_SCOPE: &str = "portfolio:read";
pub const PERSONAL_IPC_ERROR_PREFIX: &str = "PERSONAL_GATEWAY_ERROR:";
pub const YUMEKO_VAULT_ENVELOPE_VERSION: u8 = 1;

const REFRESH_FILE_LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(16);
const REFRESH_FILE_LOCK_SAFETY_CEILING: Duration = Duration::from_secs(45);

// ============================================================================
// Shared `VaultEnvelopeV1` + PID-Checked 16s OAuth Refresh Lock
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultEnvelopeV1 {
    yumeko_vault_v: u8,
    alg: String,
    aad: String,
    nonce_b64: String,
    ciphertext_b64: String,
}

#[must_use]
pub fn is_temp_vault_path(path: &Path) -> bool {
    let sys_tmp = std::env::temp_dir();
    if path.starts_with(&sys_tmp) {
        return true;
    }
    let normalized = path.to_string_lossy().replace('\\', "/");
    normalized.starts_with("/tmp/")
        || normalized.starts_with("/private/tmp/")
        || normalized.starts_with("/var/folders/")
        || normalized.starts_with("/private/var/folders/")
        || normalized.contains("/AppData/Local/Temp/")
}

#[must_use]
pub fn is_os_pid_alive(pid: u32) -> bool {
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

fn generate_random_32() -> std::io::Result<[u8; 32]> {
    let rng = SystemRandom::new();
    let mut key = [0u8; 32];
    rng.fill(&mut key)
        .map_err(|_| std::io::Error::other("csprng_fill_failed"))?;
    Ok(key)
}

fn generate_random_12() -> std::io::Result<[u8; 12]> {
    let rng = SystemRandom::new();
    let mut nonce = [0u8; 12];
    rng.fill(&mut nonce)
        .map_err(|_| std::io::Error::other("csprng_nonce_failed"))?;
    Ok(nonce)
}

fn try_read_file_key(key_path: &Path) -> Option<[u8; 32]> {
    let raw = fs::read_to_string(key_path).ok()?;
    let decoded = URL_SAFE_NO_PAD
        .decode(raw.trim().trim_end_matches('='))
        .ok()?;
    if decoded.len() != 32 {
        return None;
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&decoded);
    Some(out)
}

fn load_or_create_file_key(key_path: &Path) -> std::io::Result<[u8; 32]> {
    if let Some(existing) = try_read_file_key(key_path) {
        return Ok(existing);
    }
    let fresh = generate_random_32()?;
    let encoded = URL_SAFE_NO_PAD.encode(fresh);
    write_private_file_0600(key_path, encoded.as_bytes())
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(fresh)
}

#[cfg(target_os = "windows")]
fn load_or_create_windows_dpapi_key(
    config_dir: &Path,
    create_if_missing: bool,
) -> Option<[u8; 32]> {
    #[repr(C)]
    struct CryptoApiBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            p_data_in: *const CryptoApiBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const CryptoApiBlob,
            pv_reserved: *mut core::ffi::c_void,
            p_prompt_struct: *const core::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut CryptoApiBlob,
        ) -> i32;
        fn CryptUnprotectData(
            p_data_in: *const CryptoApiBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const CryptoApiBlob,
            pv_reserved: *mut core::ffi::c_void,
            p_prompt_struct: *const core::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut CryptoApiBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    let dpapi_path = config_dir.join("vault_master_v1.dpapi");
    let mut entropy_bytes = b"vn.qmv.yumeko.vault.v1".to_vec();
    let entropy_blob = CryptoApiBlob {
        cb_data: entropy_bytes.len() as u32,
        pb_data: entropy_bytes.as_mut_ptr(),
    };

    if dpapi_path.is_file()
        && let Ok(mut enc) = fs::read(&dpapi_path)
        && !enc.is_empty()
    {
        let in_blob = CryptoApiBlob {
            cb_data: enc.len() as u32,
            pb_data: enc.as_mut_ptr(),
        };
        let mut out_blob = CryptoApiBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                std::ptr::null_mut(),
                &entropy_blob,
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok != 0 && !out_blob.pb_data.is_null() {
            let slice =
                unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
            let res = if slice.len() == 32 {
                let mut k = [0u8; 32];
                k.copy_from_slice(slice);
                Some(k)
            } else {
                None
            };
            unsafe {
                let _ = LocalFree(out_blob.pb_data as *mut _);
            }
            if res.is_some() {
                return res;
            }
        }
    }

    if !create_if_missing {
        return None;
    }

    let mut fresh = generate_random_32().ok()?;
    let in_blob = CryptoApiBlob {
        cb_data: fresh.len() as u32,
        pb_data: fresh.as_mut_ptr(),
    };
    let mut out_blob = CryptoApiBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            &entropy_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok != 0 && !out_blob.pb_data.is_null() {
        let enc_slice =
            unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize) };
        let wrote = write_private_file_0600(&dpapi_path, enc_slice).is_ok();
        unsafe {
            let _ = LocalFree(out_blob.pb_data as *mut _);
        }
        if wrote {
            return Some(fresh);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn try_load_macos_yumeko_keychain_key() -> Option<[u8; 32]> {
    let use_keychain = std::env::var("YUMEKO_MACOS_KEYCHAIN")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes"));
    if !use_keychain {
        return None;
    }
    let out = std::process::Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            "vn.qmv.yumeko.vault",
            "-a",
            "master-key-v1",
            "-w",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8(out.stdout).ok()?;
    let decoded = URL_SAFE_NO_PAD
        .decode(raw.trim().trim_end_matches('='))
        .ok()?;
    if decoded.len() == 32 {
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&decoded);
        return Some(arr);
    }
    None
}

#[cfg(not(target_os = "macos"))]
fn try_load_macos_yumeko_keychain_key() -> Option<[u8; 32]> {
    None
}

#[cfg(not(target_os = "windows"))]
fn load_or_create_windows_dpapi_key(
    _config_dir: &Path,
    _create_if_missing: bool,
) -> Option<[u8; 32]> {
    None
}

fn resolve_shared_vault_key_for_path(
    target_path: &Path,
    create_if_missing: bool,
) -> std::io::Result<[u8; 32]> {
    let yumeko_cfg = yumeko_config_dir();
    let sumi_cfg = sumi_config_dir();
    let in_yumeko_cfg = target_path.starts_with(&yumeko_cfg);
    let in_sumi_cfg = target_path.starts_with(&sumi_cfg);

    let force_ephemeral = std::env::var("YUMEKO_VAULT_EPHEMERAL")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes"))
        || std::env::var_os("CI").is_some()
        || std::env::var_os("GITHUB_ACTIONS").is_some()
        || (!in_yumeko_cfg && !in_sumi_cfg);

    if force_ephemeral || is_temp_vault_path(target_path) {
        let dir = target_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir);
        let eph_path = dir.join(".yumeko_vault_ephemeral.key");
        if create_if_missing {
            return load_or_create_file_key(&eph_path);
        }
        if let Some(k) = try_read_file_key(&eph_path) {
            return Ok(k);
        }
        let master_path = dir.join(".vault_master_v1.key");
        if let Some(k) = try_read_file_key(&master_path) {
            return Ok(k);
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "vault_master_key_not_found",
        ));
    }

    let owner_cfg_dir = if in_yumeko_cfg { yumeko_cfg } else { sumi_cfg };

    static CACHED_YUMEKO_KEY: OnceLock<[u8; 32]> = OnceLock::new();
    static CACHED_SUMI_KEY: OnceLock<[u8; 32]> = OnceLock::new();
    if in_yumeko_cfg {
        if let Some(k) = CACHED_YUMEKO_KEY.get() {
            return Ok(*k);
        }
    } else if let Some(k) = CACHED_SUMI_KEY.get() {
        return Ok(*k);
    }

    let resolved =
        if let Some(os_key) = load_or_create_windows_dpapi_key(&owner_cfg_dir, create_if_missing) {
            os_key
        } else if in_yumeko_cfg && let Some(kc_key) = try_load_macos_yumeko_keychain_key() {
            kc_key
        } else {
            let key_path: PathBuf = owner_cfg_dir.join(".vault_master_v1.key");
            if create_if_missing {
                load_or_create_file_key(&key_path)?
            } else {
                try_read_file_key(&key_path).ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::NotFound, "vault_master_key_not_found")
                })?
            }
        };

    if in_yumeko_cfg {
        let _ = CACHED_YUMEKO_KEY.set(resolved);
    } else {
        let _ = CACHED_SUMI_KEY.set(resolved);
    }
    Ok(resolved)
}

pub fn write_shared_vault_json<T: Serialize>(
    path: &Path,
    aad_context: &str,
    payload: &T,
) -> std::io::Result<()> {
    let key_bytes = resolve_shared_vault_key_for_path(path, true)?;
    let nonce_bytes = generate_random_12()?;
    let mut in_out = serde_json::to_vec(payload).map_err(std::io::Error::other)?;

    let unbound =
        UnboundKey::new(&AES_256_GCM, &key_bytes).map_err(|_| std::io::Error::other("aead_key"))?;
    let sealing_key = LessSafeKey::new(unbound);
    sealing_key
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(aad_context.as_bytes()),
            &mut in_out,
        )
        .map_err(|_| std::io::Error::other("aead_seal_failed"))?;

    let env = VaultEnvelopeV1 {
        yumeko_vault_v: YUMEKO_VAULT_ENVELOPE_VERSION,
        alg: "AES-256-GCM".to_owned(),
        aad: aad_context.to_owned(),
        nonce_b64: URL_SAFE_NO_PAD.encode(nonce_bytes),
        ciphertext_b64: URL_SAFE_NO_PAD.encode(&in_out),
    };
    let outer_bytes = serde_json::to_vec_pretty(&env).map_err(std::io::Error::other)?;
    write_private_file_0600(path, &outer_bytes).map_err(|e| std::io::Error::other(e.to_string()))
}

pub fn read_shared_vault_json_readonly<T: DeserializeOwned>(
    path: &Path,
    aad_context: &str,
) -> std::io::Result<(T, bool)> {
    let raw_bytes = fs::read(path)?;
    let raw_val: Value = serde_json::from_slice(&raw_bytes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    if raw_val.get("yumeko_vault_v").and_then(Value::as_u64)
        == Some(u64::from(YUMEKO_VAULT_ENVELOPE_VERSION))
    {
        let env: VaultEnvelopeV1 = serde_json::from_value(raw_val)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if env.alg != "AES-256-GCM" || env.aad != aad_context {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "vault_envelope_aad_or_alg_mismatch",
            ));
        }
        let nonce_vec = URL_SAFE_NO_PAD
            .decode(env.nonce_b64.trim().trim_end_matches('='))
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "vault_invalid_nonce")
            })?;
        if nonce_vec.len() != 12 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "vault_nonce_len",
            ));
        }
        let mut nonce_arr = [0u8; 12];
        nonce_arr.copy_from_slice(&nonce_vec);

        let mut ct_buf = URL_SAFE_NO_PAD
            .decode(env.ciphertext_b64.trim().trim_end_matches('='))
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "vault_invalid_ciphertext")
            })?;

        let key_bytes = resolve_shared_vault_key_for_path(path, false)?;
        let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
            .map_err(|_| std::io::Error::other("aead_key"))?;
        let opening_key = LessSafeKey::new(unbound);
        let plain_slice = opening_key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce_arr),
                Aad::from(aad_context.as_bytes()),
                &mut ct_buf,
            )
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "vault_aead_decrypt_failed",
                )
            })?;

        let parsed: T = serde_json::from_slice(plain_slice)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        return Ok((parsed, true));
    }

    let parsed: T = serde_json::from_value(raw_val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok((parsed, false))
}

// ============================================================================
// Scope-Aware Doraemi Session Resolution (CLI + Desktop Shared)
// ============================================================================

fn default_auth_mode_str() -> String {
    "oauth_pkce".to_owned()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SharedDoraemiCredentials {
    pub base_url: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default = "default_auth_mode_str")]
    pub auth_mode: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_scopes: Vec<String>,
}

impl std::fmt::Debug for SharedDoraemiCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedDoraemiCredentials")
            .field("base_url", &self.base_url)
            .field("device_id", &self.device_id)
            .field("auth_mode", &self.auth_mode)
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("scope", &self.scope)
            .finish()
    }
}

impl SharedDoraemiCredentials {
    /// Computes the deduplicated lowercase scope set combining `scope.split_whitespace()`
    /// (Yumeko's RFC 6749 space-delimited format) and `granted_scopes`.
    #[must_use]
    pub fn effective_scopes(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        if let Some(ref raw_scope) = self.scope {
            for tok in raw_scope.split(|c: char| c.is_whitespace() || c == ',') {
                let s = tok.trim().to_ascii_lowercase();
                if !s.is_empty() {
                    set.insert(s);
                }
            }
        }
        for g in &self.granted_scopes {
            for tok in g.split(|c: char| c.is_whitespace() || c == ',') {
                let s = tok.trim().to_ascii_lowercase();
                if !s.is_empty() {
                    set.insert(s);
                }
            }
        }
        set.into_iter().collect()
    }

    #[must_use]
    pub fn has_all_scopes(&self, required: &[&str]) -> bool {
        if required.is_empty() {
            return true;
        }
        let granted = self.effective_scopes();
        if granted.iter().any(|s| s == "*") {
            return true;
        }
        required.iter().all(|req| {
            let target = req.trim().to_ascii_lowercase();
            granted.iter().any(|g| g == &target)
        })
    }
}

#[derive(Debug, Clone)]
pub struct SharedResolvedSession {
    pub creds: SharedDoraemiCredentials,
    pub source_path: PathBuf,
    pub borrowed_from_yumeko: bool,
    pub vault_encrypted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalScopeStatusDto {
    pub configured: bool,
    pub base_url: Option<String>,
    pub source_file: Option<String>,
    pub borrowed_from_yumeko: bool,
    pub vault_encrypted: bool,
    pub has_refresh_token: bool,
    pub granted_scopes: Vec<String>,
    pub has_portfolio_read: bool,
    pub has_personal_read: bool,
    pub missing_scopes: Vec<String>,
    pub upgrade_required: bool,
    pub status_note_vi: String,
}

fn parse_rfc3339_utc(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(trimmed)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn access_token_strictly_expired(creds: &SharedDoraemiCredentials) -> bool {
    if creds.access_token.trim().is_empty() {
        return true;
    }
    if let Some(ref exp_raw) = creds.expires_at {
        match parse_rfc3339_utc(exp_raw) {
            Some(exp) => exp <= Utc::now(),
            None => true,
        }
    } else {
        false
    }
}

fn credentials_have_active_auth(creds: &SharedDoraemiCredentials) -> bool {
    let has_url = !creds.base_url.trim().is_empty();
    let has_at_usable =
        !creds.access_token.trim().is_empty() && !access_token_strictly_expired(creds);
    let has_rt = creds
        .refresh_token
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    has_url && (has_at_usable || has_rt) && creds.auth_mode.trim() != "logged_out"
}

fn token_needs_refresh(creds: &SharedDoraemiCredentials) -> bool {
    let has_rt = creds
        .refresh_token
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if !has_rt {
        return false;
    }
    if creds.access_token.trim().is_empty() {
        return true;
    }
    if let Some(ref exp_raw) = creds.expires_at {
        match parse_rfc3339_utc(exp_raw) {
            Some(exp) => (exp - TimeDelta::seconds(60)) <= Utc::now(),
            None => true,
        }
    } else {
        false
    }
}

pub fn default_doraemi_credential_paths() -> (PathBuf, PathBuf) {
    if let Ok(custom) = std::env::var("DORAEMI_SYNC_CREDENTIALS_PATH")
        && !custom.trim().is_empty()
    {
        let p = PathBuf::from(custom.trim());
        return (p.clone(), p);
    }
    (
        sumi_config_dir().join("doraemi_sync.json"),
        yumeko_config_dir().join("doraemi_sync.json"),
    )
}

pub fn normalize_doraemi_gateway_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let stripped = trimmed
        .strip_suffix("/mcp")
        .or_else(|| trimmed.strip_suffix("/sync/v1"))
        .or_else(|| trimmed.strip_suffix("/personal/v1"))
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if !(stripped.starts_with("http://") || stripped.starts_with("https://")) {
        return Err("URL Doraemi phải bắt đầu bằng http:// hoặc https://".to_owned());
    }
    Ok(stripped.to_owned())
}

pub fn redact_token_secrets(text: &str, token: Option<&str>) -> String {
    let mut out = text.to_owned();
    if let Some(tok) = token.map(str::trim).filter(|t| t.len() >= 6) {
        out = out.replace(tok, "[REDACTED_BEARER]");
    }
    out
}

/// Scope-aware session resolver preventing `Session Shadowing`:
/// When `required_scopes` is non-empty (e.g. `&["personal:read"]`), if Sumi's standalone vault
/// holds an older session lacking `"personal:read"` while Yumeko's shared `VaultEnvelopeV1` holds
/// `"personal:read"`, Yumeko's 0-Login session is strictly preferred!
#[must_use]
pub fn resolve_shared_doraemi_session_with_paths(
    sumi_path: &Path,
    yumeko_path: &Path,
    required_scopes: &[&str],
) -> Option<SharedResolvedSession> {
    let sumi_session = if sumi_path.is_file() {
        read_shared_vault_json_readonly::<SharedDoraemiCredentials>(sumi_path, DORAEMI_VAULT_AAD)
            .ok()
            .filter(|(creds, _)| credentials_have_active_auth(creds))
            .map(|(creds, vault_encrypted)| SharedResolvedSession {
                creds,
                source_path: sumi_path.to_path_buf(),
                borrowed_from_yumeko: false,
                vault_encrypted,
            })
    } else {
        None
    };

    let yumeko_session = if yumeko_path != sumi_path && yumeko_path.is_file() {
        read_shared_vault_json_readonly::<SharedDoraemiCredentials>(yumeko_path, DORAEMI_VAULT_AAD)
            .ok()
            .filter(|(creds, _)| credentials_have_active_auth(creds))
            .map(|(creds, vault_encrypted)| SharedResolvedSession {
                creds,
                source_path: yumeko_path.to_path_buf(),
                borrowed_from_yumeko: true,
                vault_encrypted,
            })
    } else {
        None
    };

    match (sumi_session, yumeko_session) {
        (Some(sumi_s), Some(yk_s)) => {
            let sumi_scope_ok = sumi_s.creds.has_all_scopes(required_scopes);
            let yk_scope_ok = yk_s.creds.has_all_scopes(required_scopes);
            if !sumi_scope_ok && yk_scope_ok {
                return Some(yk_s);
            }
            if sumi_scope_ok && !yk_scope_ok {
                return Some(sumi_s);
            }
            if !sumi_scope_ok && !yk_scope_ok && !required_scopes.is_empty() {
                return None;
            }
            let sumi_needs = token_needs_refresh(&sumi_s.creds);
            let yk_needs = token_needs_refresh(&yk_s.creds);
            if sumi_needs && !yk_needs {
                return Some(yk_s);
            }
            if sumi_needs {
                let sumi_upd = sumi_s
                    .creds
                    .updated_at
                    .as_deref()
                    .and_then(parse_rfc3339_utc);
                let yk_upd = yk_s.creds.updated_at.as_deref().and_then(parse_rfc3339_utc);
                if let (Some(su), Some(yu)) = (sumi_upd, yk_upd)
                    && yu > su
                {
                    return Some(yk_s);
                }
            }
            Some(sumi_s)
        }
        (Some(sumi_s), None) => sumi_s
            .creds
            .has_all_scopes(required_scopes)
            .then_some(sumi_s),
        (None, Some(yk_s)) => yk_s.creds.has_all_scopes(required_scopes).then_some(yk_s),
        (None, None) => None,
    }
}

#[must_use]
pub fn inspect_personal_scope_status_with_paths(
    sumi_path: &Path,
    yumeko_path: &Path,
) -> PersonalScopeStatusDto {
    if let Some(scoped) =
        resolve_shared_doraemi_session_with_paths(sumi_path, yumeko_path, &[PERSONAL_READ_SCOPE])
    {
        let scopes = scoped.creds.effective_scopes();
        let has_portfolio_read = scoped.creds.has_all_scopes(&[PORTFOLIO_READ_SCOPE]);
        let has_rt = scoped
            .creds
            .refresh_token
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let note = if scoped.borrowed_from_yumeko {
            "Đã mượn phiên 0-Login từ Kho Phiên Chung Yumeko có đủ quyền personal:read (100% Chỉ Đọc).".to_owned()
        } else {
            "Phiên Sumi OAuth 2.1 đã có đủ quyền personal:read (100% Chỉ Đọc).".to_owned()
        };
        return PersonalScopeStatusDto {
            configured: true,
            base_url: Some(scoped.creds.base_url),
            source_file: Some(scoped.source_path.display().to_string()),
            borrowed_from_yumeko: scoped.borrowed_from_yumeko,
            vault_encrypted: scoped.vault_encrypted,
            has_refresh_token: has_rt,
            granted_scopes: scopes,
            has_portfolio_read,
            has_personal_read: true,
            missing_scopes: Vec::new(),
            upgrade_required: false,
            status_note_vi: note,
        };
    }

    // Check if an unscoped legacy session exists in either vault -> `upgrade_required = true`
    if let Some(any_sess) = resolve_shared_doraemi_session_with_paths(sumi_path, yumeko_path, &[]) {
        let scopes = any_sess.creds.effective_scopes();
        let has_portfolio_read = any_sess.creds.has_all_scopes(&[PORTFOLIO_READ_SCOPE]);
        let has_rt = any_sess
            .creds
            .refresh_token
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let mut missing = vec![PERSONAL_READ_SCOPE.to_owned()];
        if !has_portfolio_read {
            missing.push(PORTFOLIO_READ_SCOPE.to_owned());
        }
        return PersonalScopeStatusDto {
            configured: true,
            base_url: Some(any_sess.creds.base_url),
            source_file: Some(any_sess.source_path.display().to_string()),
            borrowed_from_yumeko: any_sess.borrowed_from_yumeko,
            vault_encrypted: any_sess.vault_encrypted,
            has_refresh_token: has_rt,
            granted_scopes: scopes,
            has_portfolio_read,
            has_personal_read: false,
            missing_scopes: missing,
            upgrade_required: true,
            status_note_vi: "Phiên đăng nhập hiện tại chưa có quyền chỉ đọc `personal:read`. Bấm 'Nâng Cấp Quyền Đọc Danh Mục (1 Chạm)' để đồng bộ lịch sử 2021–2026.".to_owned(),
        };
    }

    PersonalScopeStatusDto {
        configured: false,
        base_url: None,
        source_file: None,
        borrowed_from_yumeko: false,
        vault_encrypted: false,
        has_refresh_token: false,
        granted_scopes: Vec::new(),
        has_portfolio_read: false,
        has_personal_read: false,
        missing_scopes: vec![PERSONAL_READ_SCOPE.to_owned(), PORTFOLIO_READ_SCOPE.to_owned()],
        upgrade_required: false,
        status_note_vi: "Chưa tìm thấy phiên đăng nhập Doraemi/Yumeko. Hãy đăng nhập trên Yumeko.app (0-Login) hoặc bấm Đăng nhập Google SSO trong Sumi.".to_owned(),
    }
}

#[must_use]
pub fn inspect_personal_scope_status() -> PersonalScopeStatusDto {
    let (sumi_p, yumeko_p) = default_doraemi_credential_paths();
    inspect_personal_scope_status_with_paths(&sumi_p, &yumeko_p)
}

fn shared_refresh_mutex() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

struct SharedRefreshFileLockGuard {
    lock_path: PathBuf,
    owner_pid: u32,
}

impl SharedRefreshFileLockGuard {
    async fn acquire(cred_path: &Path) -> Result<Self, PersonalGatewayError> {
        let lock_path = cred_path.with_extension("json.refresh.lock");
        if let Some(parent) = lock_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let self_pid = std::process::id();
        let deadline = tokio::time::Instant::now() + REFRESH_FILE_LOCK_WAIT_TIMEOUT;

        loop {
            if let Ok(meta) = fs::metadata(&lock_path) {
                let age = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.elapsed().ok())
                    .unwrap_or_default();
                let lock_pid = fs::read_to_string(&lock_path)
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u32>().ok());
                let should_evict = match lock_pid {
                    Some(pid) => !is_os_pid_alive(pid) || age > REFRESH_FILE_LOCK_SAFETY_CEILING,
                    None => age > Duration::from_secs(5),
                };
                if should_evict {
                    let _ = fs::remove_file(&lock_path);
                }
            }

            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(mut f) => {
                    let _ = std::io::Write::write_all(&mut f, format!("{self_pid}").as_bytes());
                    let _ = f.sync_all();
                    return Ok(Self {
                        lock_path,
                        owner_pid: self_pid,
                    });
                }
                Err(_) => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(PersonalGatewayError::simple(
                            423,
                            "REFRESH_LOCK_BUSY",
                            "Khóa làm mới phiên Doraemi đang bận bởi tiến trình song sinh quá 16 giây (fail-closed chống refresh_token replay).",
                        ));
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    }
}

impl Drop for SharedRefreshFileLockGuard {
    fn drop(&mut self) {
        let can_remove = match fs::read_to_string(&self.lock_path) {
            Ok(raw) => raw
                .trim()
                .parse::<u32>()
                .map_or(true, |pid| pid == self.owner_pid),
            Err(_) => true,
        };
        if can_remove {
            let _ = fs::remove_file(&self.lock_path);
        }
    }
}

async fn perform_shared_oauth_refresh_locked(
    session: &SharedResolvedSession,
) -> Result<SharedResolvedSession, PersonalGatewayError> {
    let rt = session
        .creds
        .refresh_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            PersonalGatewayError::simple(
                401,
                "MISSING_REFRESH_TOKEN",
                "Phiên OAuth Doraemi đã hết hạn và thiếu refresh_token. Vui lòng đăng nhập lại.",
            )
        })?;
    let cid = session
        .creds
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            PersonalGatewayError::simple(
                401,
                "MISSING_CLIENT_ID",
                "Thiếu client_id để tự làm mới phiên Doraemi. Vui lòng đăng nhập lại.",
            )
        })?;

    let base_url = normalize_doraemi_gateway_url(&session.creds.base_url)
        .map_err(|m| PersonalGatewayError::simple(400, "INVALID_BASE_URL", m))?;
    let token_url = format!("{base_url}/oauth/token");
    let form_body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "refresh_token")
        .append_pair("client_id", cid)
        .append_pair("refresh_token", rt)
        .finish();

    crate::ensure_rustls_crypto_provider();
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none());
    if base_url.starts_with("http://127.0.0.1")
        || base_url.starts_with("http://localhost")
        || base_url.starts_with("http://[::1]")
    {
        builder = builder.no_proxy();
    }
    let http = builder
        .build()
        .map_err(|e| PersonalGatewayError::simple(500, "HTTP_CLIENT_INIT", e.to_string()))?;

    let resp = http
        .post(&token_url)
        .header(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        )
        .header(ACCEPT, HeaderValue::from_static("application/json"))
        .body(form_body)
        .send()
        .await
        .map_err(|e| {
            PersonalGatewayError::simple(
                503,
                "OAUTH_REFRESH_NETWORK_ERROR",
                redact_token_secrets(&e.to_string(), Some(rt)),
            )
        })?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| PersonalGatewayError::simple(502, "OAUTH_REFRESH_READ", e.to_string()))?;
    if !status.is_success() {
        if let Ok((reloaded, enc)) = read_shared_vault_json_readonly::<SharedDoraemiCredentials>(
            &session.source_path,
            DORAEMI_VAULT_AAD,
        ) && reloaded.access_token.trim() != session.creds.access_token.trim()
            && !reloaded.access_token.trim().is_empty()
            && !token_needs_refresh(&reloaded)
        {
            return Ok(SharedResolvedSession {
                creds: reloaded,
                source_path: session.source_path.clone(),
                borrowed_from_yumeko: session.borrowed_from_yumeko,
                vault_encrypted: enc,
            });
        }
        return Err(PersonalGatewayError::simple(
            status.as_u16(),
            "OAUTH_REFRESH_FAILED",
            format!(
                "Tự làm mới phiên Doraemi thất bại (HTTP {}). Vui lòng đăng nhập lại trên Yumeko hoặc Sumi.",
                status.as_u16()
            ),
        ));
    }

    let tok_json: Value = serde_json::from_str(&body)
        .map_err(|e| PersonalGatewayError::simple(502, "OAUTH_REFRESH_JSON", e.to_string()))?;
    let new_at = tok_json
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            PersonalGatewayError::simple(502, "MISSING_ACCESS_TOKEN", "Thiếu access_token")
        })?;
    let new_rt = tok_json
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| session.creds.refresh_token.clone());
    let expires_in = tok_json
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(900)
        .max(30);
    let expires_at = Some((Utc::now() + TimeDelta::seconds(expires_in)).to_rfc3339());
    let new_scope = tok_json
        .get("scope")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| session.creds.scope.clone());

    let updated = SharedDoraemiCredentials {
        base_url,
        access_token: new_at,
        refresh_token: new_rt,
        client_id: session.creds.client_id.clone(),
        expires_at,
        scope: new_scope,
        auth_mode: if session.creds.auth_mode.trim().is_empty() {
            "oauth_pkce".to_owned()
        } else {
            session.creds.auth_mode.clone()
        },
        device_id: session.creds.device_id.clone(),
        updated_at: Some(Utc::now().to_rfc3339()),
        granted_scopes: session.creds.granted_scopes.clone(),
    };
    write_shared_vault_json(&session.source_path, DORAEMI_VAULT_AAD, &updated)
        .map_err(|e| PersonalGatewayError::simple(500, "VAULT_WRITE_FAILED", e.to_string()))?;

    Ok(SharedResolvedSession {
        creds: updated,
        source_path: session.source_path.clone(),
        borrowed_from_yumeko: session.borrowed_from_yumeko,
        vault_encrypted: true,
    })
}

pub async fn ensure_fresh_personal_session(
    explicit_paths: Option<(&Path, &Path)>,
    force_refresh: bool,
    failed_access_token: Option<&str>,
) -> Result<SharedResolvedSession, PersonalGatewayError> {
    let (def_sumi, def_yumeko) = default_doraemi_credential_paths();
    let (sumi_p, yumeko_p) = explicit_paths.unwrap_or((&def_sumi, &def_yumeko));

    let Some(initial) =
        resolve_shared_doraemi_session_with_paths(sumi_p, yumeko_p, &[PERSONAL_READ_SCOPE])
    else {
        let st = inspect_personal_scope_status_with_paths(sumi_p, yumeko_p);
        if st.upgrade_required {
            return Err(PersonalGatewayError {
                required_scopes: vec![PERSONAL_READ_SCOPE.to_owned()].into_boxed_slice(),
                missing_scopes: st.missing_scopes.into_boxed_slice(),
                granted_scopes: st.granted_scopes.into_boxed_slice(),
                ..PersonalGatewayError::simple(403, "SCOPE_REQUIRED", st.status_note_vi)
            });
        }
        return Err(PersonalGatewayError {
            required_scopes: vec![PERSONAL_READ_SCOPE.to_owned()].into_boxed_slice(),
            missing_scopes: vec![PERSONAL_READ_SCOPE.to_owned()].into_boxed_slice(),
            ..PersonalGatewayError::simple(401, "NOT_CONFIGURED", st.status_note_vi)
        });
    };

    if !force_refresh && !token_needs_refresh(&initial.creds) {
        return Ok(initial);
    }

    let eff_failed = failed_access_token
        .map(ToOwned::to_owned)
        .or_else(|| force_refresh.then(|| initial.creds.access_token.clone()));

    let _guard = shared_refresh_mutex().lock().await;
    let target_path = initial.source_path.clone();
    let is_borrowed = initial.borrowed_from_yumeko;

    let refresh_res = {
        let _file_lock = SharedRefreshFileLockGuard::acquire(&target_path).await?;
        let latest = match read_shared_vault_json_readonly::<SharedDoraemiCredentials>(
            &target_path,
            DORAEMI_VAULT_AAD,
        ) {
            Ok((reloaded, enc)) if credentials_have_active_auth(&reloaded) => {
                SharedResolvedSession {
                    creds: reloaded,
                    source_path: target_path.clone(),
                    borrowed_from_yumeko: is_borrowed,
                    vault_encrypted: enc,
                }
            }
            _ => initial,
        };
        if !latest.creds.access_token.trim().is_empty() && !token_needs_refresh(&latest.creds) {
            if !force_refresh {
                return Ok(latest);
            }
            if let Some(ft) = eff_failed
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && latest.creds.access_token.trim() != ft
            {
                return Ok(latest);
            }
        }
        perform_shared_oauth_refresh_locked(&latest).await
    };

    match refresh_res {
        Ok(s) => Ok(s),
        Err(primary_err) => {
            if !is_borrowed
                && sumi_p != yumeko_p
                && matches!(primary_err.status, 400 | 401 | 403)
                && yumeko_p.is_file()
                && let Ok((yk_creds, yk_enc)) = read_shared_vault_json_readonly::<
                    SharedDoraemiCredentials,
                >(yumeko_p, DORAEMI_VAULT_AAD)
                && credentials_have_active_auth(&yk_creds)
                && yk_creds.has_all_scopes(&[PERSONAL_READ_SCOPE])
            {
                let yk_init = SharedResolvedSession {
                    creds: yk_creds,
                    source_path: yumeko_p.to_path_buf(),
                    borrowed_from_yumeko: true,
                    vault_encrypted: yk_enc,
                };
                let yk_res = if !token_needs_refresh(&yk_init.creds) {
                    Ok(yk_init)
                } else {
                    let _yk_lock = SharedRefreshFileLockGuard::acquire(yumeko_p).await?;
                    perform_shared_oauth_refresh_locked(&yk_init).await
                };
                if let Ok(adopted) = yk_res {
                    let _ = fs::remove_file(sumi_p);
                    return Ok(adopted);
                }
            }
            Err(primary_err)
        }
    }
}

// ============================================================================
// Structured Error & Read-Only HTTP Gateway Client
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalGatewayError {
    pub status: u16,
    pub code: Box<str>,
    pub message: Box<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Box<str>>,
    #[serde(default, skip_serializing_if = "is_empty_box_slice")]
    pub required_scopes: Box<[String]>,
    #[serde(default, skip_serializing_if = "is_empty_box_slice")]
    pub missing_scopes: Box<[String]>,
    #[serde(default, skip_serializing_if = "is_empty_box_slice")]
    pub granted_scopes: Box<[String]>,
}

fn is_empty_box_slice(s: &[String]) -> bool {
    s.is_empty()
}

impl PersonalGatewayError {
    #[must_use]
    pub fn simple(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into().into_boxed_str(),
            message: message.into().into_boxed_str(),
            detail: None,
            required_scopes: Vec::new().into_boxed_slice(),
            missing_scopes: Vec::new().into_boxed_slice(),
            granted_scopes: Vec::new().into_boxed_slice(),
        }
    }

    #[must_use]
    pub fn is_scope_required(&self) -> bool {
        self.status == 403 && self.code.eq_ignore_ascii_case("SCOPE_REQUIRED")
    }

    #[must_use]
    pub fn is_unauthorized(&self) -> bool {
        self.status == 401
    }

    #[must_use]
    pub fn to_ipc_error_string(&self) -> String {
        match serde_json::to_string(self) {
            Ok(encoded) => format!("{PERSONAL_IPC_ERROR_PREFIX}{encoded}"),
            Err(_) => format!("{}: {}", self.code, self.message),
        }
    }

    #[must_use]
    pub fn from_gateway_response(status: u16, raw_body: &str) -> Self {
        let parsed = serde_json::from_str::<Value>(raw_body).ok();
        let code = parsed
            .as_ref()
            .and_then(|v| v.get("code").or_else(|| v.get("error")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| match status {
                401 => "UNAUTHORIZED".to_owned(),
                403 => "FORBIDDEN".to_owned(),
                404 => "NOT_FOUND".to_owned(),
                503 => "UPSTREAM_UNAVAILABLE".to_owned(),
                _ if status >= 500 => "GATEWAY_ERROR".to_owned(),
                _ => format!("HTTP_{status}"),
            });
        let message = parsed
            .as_ref()
            .and_then(|v| v.get("message").or_else(|| v.get("error_description")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let snippet = raw_body.trim();
                if snippet.is_empty() {
                    format!("Doraemi /personal/v1 trả về HTTP {status}")
                } else {
                    snippet.chars().take(240).collect()
                }
            });
        let str_slice = |key: &str| -> Box<[String]> {
            parsed
                .as_ref()
                .and_then(|v| v.get(key))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
                .into_boxed_slice()
        };
        Self {
            status,
            code: code.into_boxed_str(),
            message: message.into_boxed_str(),
            detail: None,
            required_scopes: str_slice("required_scopes"),
            missing_scopes: str_slice("missing_scopes"),
            granted_scopes: str_slice("granted_scopes"),
        }
    }
}

impl std::fmt::Display for PersonalGatewayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[HTTP {} {}] {}", self.status, self.code, self.message)
    }
}

impl std::error::Error for PersonalGatewayError {}

/// Strictly Read-Only (`GET`-only) Doraemi `/personal/v1/*` client.
#[derive(Clone)]
pub struct SumiPersonalGatewayClient {
    base_url: String,
    bearer_token: String,
    http: reqwest::Client,
}

impl std::fmt::Debug for SumiPersonalGatewayClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SumiPersonalGatewayClient")
            .field("base_url", &self.base_url)
            .field("bearer_token", &"[REDACTED]")
            .finish()
    }
}

impl SumiPersonalGatewayClient {
    pub fn new(
        base_url: &str,
        bearer_token: &str,
        timeout: Duration,
    ) -> Result<Self, PersonalGatewayError> {
        let token = bearer_token.trim().to_owned();
        if token.is_empty() {
            return Err(PersonalGatewayError::simple(
                401,
                "NOT_CONFIGURED",
                "Thiếu Bearer token Doraemi OAuth 2.1.",
            ));
        }
        let normalized = normalize_doraemi_gateway_url(base_url).map_err(|e| {
            PersonalGatewayError::simple(
                400,
                "INVALID_BASE_URL",
                redact_token_secrets(&e, Some(&token)),
            )
        })?;
        crate::ensure_rustls_crypto_provider();
        let mut builder = reqwest::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none());
        if normalized.starts_with("http://127.0.0.1")
            || normalized.starts_with("http://localhost")
            || normalized.starts_with("http://[::1]")
        {
            builder = builder.no_proxy();
        }
        let http = builder.build().map_err(|e| {
            PersonalGatewayError::simple(
                500,
                "HTTP_CLIENT_INIT_FAILED",
                redact_token_secrets(&e.to_string(), Some(&token)),
            )
        })?;
        Ok(Self {
            base_url: normalized,
            bearer_token: token,
            http,
        })
    }

    /// Executes a strictly Read-Only `GET` request under `/personal/v1/*`.
    pub async fn get_readonly_json(
        &self,
        path_and_query: &str,
    ) -> Result<Value, PersonalGatewayError> {
        if !path_and_query.starts_with("/personal/v1/") {
            return Err(PersonalGatewayError::simple(
                400,
                "INVALID_PERSONAL_PATH",
                "Đường dẫn chỉ đọc phải thuộc nhánh /personal/v1/.",
            ));
        }
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let auth_val =
            HeaderValue::from_str(&format!("Bearer {}", self.bearer_token)).map_err(|_| {
                PersonalGatewayError::simple(400, "INVALID_BEARER", "Bearer token không hợp lệ")
            })?;
        headers.insert(AUTHORIZATION, auth_val);

        let url = format!("{}{}", self.base_url, path_and_query);
        let resp = self
            .http
            .request(Method::GET, &url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| {
                let safe = redact_token_secrets(&e.to_string(), Some(&self.bearer_token));
                PersonalGatewayError::simple(
                    if e.is_timeout() { 504 } else { 503 },
                    if e.is_timeout() {
                        "REQUEST_TIMEOUT"
                    } else {
                        "NETWORK_ERROR"
                    },
                    format!("Không thể kết nối Doraemi /personal/v1: {safe}"),
                )
            })?;

        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| {
            let safe = redact_token_secrets(&e.to_string(), Some(&self.bearer_token));
            PersonalGatewayError::simple(502, "RESPONSE_READ_ERROR", safe)
        })?;

        if !(200..300).contains(&status) {
            let safe_body = redact_token_secrets(&text, Some(&self.bearer_token));
            return Err(PersonalGatewayError::from_gateway_response(
                status, &safe_body,
            ));
        }
        serde_json::from_str::<Value>(&text).map_err(|e| {
            PersonalGatewayError::simple(
                502,
                "INVALID_GATEWAY_JSON",
                format!("JSON từ Doraemi /personal/v1 không hợp lệ: {e}"),
            )
        })
    }
}

pub async fn get_personal_json_with_auto_refresh(
    explicit_cred_paths: Option<(&Path, &Path)>,
    path_and_query: &str,
    timeout: Duration,
) -> Result<(Value, bool), PersonalGatewayError> {
    let sess = ensure_fresh_personal_session(explicit_cred_paths, false, None).await?;
    let client =
        SumiPersonalGatewayClient::new(&sess.creds.base_url, &sess.creds.access_token, timeout)?;
    match client.get_readonly_json(path_and_query).await {
        Ok(val) => Ok((val, sess.borrowed_from_yumeko)),
        Err(err)
            if err.is_unauthorized()
                && sess
                    .creds
                    .refresh_token
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()) =>
        {
            let refreshed = ensure_fresh_personal_session(
                explicit_cred_paths,
                true,
                Some(&sess.creds.access_token),
            )
            .await?;
            let retry_client = SumiPersonalGatewayClient::new(
                &refreshed.creds.base_url,
                &refreshed.creds.access_token,
                timeout,
            )?;
            let val = retry_client.get_readonly_json(path_and_query).await?;
            Ok((val, refreshed.borrowed_from_yumeko))
        }
        Err(err) => Err(err),
    }
}

// ============================================================================
// Exact Decimal Normalization, Instrument Classification & Exchange Migration
// ============================================================================

/// Scales legacy `kVND` prices (`0 < raw < 1000`, e.g. `66.6` -> `66_600.0`) on exact decimal
/// digits while preserving `VND` (`>= 1000`, e.g. `66_600` -> `66_600.0`) untouched.
#[must_use]
pub fn normalize_personal_price_to_vnd(val: &Value) -> Option<f64> {
    let raw_str = match val {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if raw_str.is_empty() {
        return None;
    }
    let unsigned = raw_str.strip_prefix('+').unwrap_or(&raw_str).trim();
    if unsigned.starts_with('-') || unsigned.is_empty() {
        return raw_str.parse::<f64>().ok().filter(|f| f.is_finite());
    }
    let mut parts = unsigned.split('.');
    let whole = parts.next().unwrap_or("");
    let frac = parts.next().unwrap_or("");
    if parts.next().is_some()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return raw_str.parse::<f64>().ok().filter(|f| f.is_finite());
    }
    let clean_whole = whole.trim_start_matches('0');
    let is_zero = clean_whole.is_empty() && frac.bytes().all(|b| b == b'0');
    if is_zero {
        return Some(0.0);
    }
    if clean_whole.len() <= 3 {
        // Strictly `< 1000` -> legacy kVND -> shift decimal right by 3 digits!
        let mut combined = String::with_capacity(whole.len() + frac.len() + 4);
        combined.push_str(whole);
        if frac.len() <= 3 {
            combined.push_str(frac);
            for _ in 0..(3 - frac.len()) {
                combined.push('0');
            }
            let stripped = combined.trim_start_matches('0');
            let out = if stripped.is_empty() { "0" } else { stripped };
            return out.parse::<f64>().ok().filter(|f| f.is_finite());
        }
        combined.push_str(&frac[..3]);
        let rem = frac[3..].trim_end_matches('0');
        let stripped = combined.trim_start_matches('0');
        let int_part = if stripped.is_empty() { "0" } else { stripped };
        let formatted = if rem.is_empty() {
            int_part.to_owned()
        } else {
            format!("{int_part}.{rem}")
        };
        formatted.parse::<f64>().ok().filter(|f| f.is_finite())
    } else {
        raw_str.parse::<f64>().ok().filter(|f| f.is_finite())
    }
}

fn parse_finite_json_f64(val: Option<&Value>) -> Option<f64> {
    match val? {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
    }
}

/// Normalizes `price_val` to VND while preventing `1,000x` inflation on `< 1,000 VND` instruments
/// (such as HOSE Covered Warrants trading at `10..990 VND`), handling both:
/// - Doraemon direct VND (`raw_px < 1,000`, e.g. `price = 450` with `amount ≈ 450 * qty`), and
/// - Doraemi `drawer_stats.rs` pre-scaled `1,000x` CW (`raw_px >= 1,000`, e.g. `price = 450000`
///   while `amount` remains `450 * qty`, `[L1]`).
fn resolve_personal_price_to_vnd_with_hint(
    price_val: Option<&Value>,
    qty: f64,
    expected_total_vnd: Option<f64>,
) -> Option<f64> {
    let scaled = price_val.and_then(normalize_personal_price_to_vnd)?;
    if let Some(raw_px) = parse_finite_json_f64(price_val)
        && raw_px > 0.0
        && qty > 0.0
        && let Some(exp_tot) = expected_total_vnd.filter(|&v| v > 0.0)
    {
        if raw_px < 1_000.0 {
            let raw_gross = raw_px * qty;
            let scaled_gross = scaled * qty;
            if (raw_gross - exp_tot).abs() <= exp_tot * 0.25
                && (scaled_gross - exp_tot).abs() > exp_tot * 10.0
            {
                return Some(raw_px);
            }
        } else {
            let unscaled = raw_px / 1_000.0;
            if unscaled < 1_000.0
                && (unscaled * qty - exp_tot).abs() <= exp_tot * 0.25
                && (raw_px * qty - exp_tot).abs() > exp_tot * 10.0
            {
                return Some(unscaled);
            }
        }
    }
    Some(scaled)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RealInstrumentKind {
    Equity,
    Etf,
    CoveredWarrant,
}

impl RealInstrumentKind {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Equity => "equity",
            Self::Etf => "etf",
            Self::CoveredWarrant => "covered_warrant",
        }
    }

    #[must_use]
    pub fn from_code(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "covered_warrant" | "cw" => Self::CoveredWarrant,
            "etf" | "fund" => Self::Etf,
            _ => Self::Equity,
        }
    }
}

#[must_use]
pub fn classify_vn_personal_instrument(raw_symbol: &str) -> RealInstrumentKind {
    let clean = raw_symbol
        .trim()
        .split(':')
        .next_back()
        .unwrap_or(raw_symbol)
        .trim()
        .to_ascii_uppercase();
    if is_vn_covered_warrant_ticker(&clean) {
        RealInstrumentKind::CoveredWarrant
    } else if is_vn_etf_or_fund_ticker(&clean) {
        RealInstrumentKind::Etf
    } else {
        RealInstrumentKind::Equity
    }
}

/// Canonical Vietnam stock exchange migration table (`UPCOM/HNX -> HOSE`, `2020..2026`).
pub const KNOWN_HOSE_MIGRATED_TICKERS: &[&str] = &[
    "ACB", "BCM", "BSR", "BWE", "CTR", "DSC", "EVF", "HDB", "LPB", "MSB", "NAB", "NTC", "OCB",
    "ORS", "POW", "SAB", "SHB", "SIP", "SSB", "TCB", "TPB", "VCI", "VIB", "VPB", "VRE",
];

#[inline]
fn bar_ict_civil_day(ts_ms: i64) -> i64 {
    (ts_ms + 7 * 3_600_000).div_euclid(86_400_000)
}

/// Resolves a bare or prefixed Vietnam symbol (including historical `UPCOM/HNX -> HOSE` migrated
/// tickers) to its canonical `SymbolKey` in `SqliteMarketStore` with **0-byte DB writes**.
///
/// Selection priority across exchanges with local `1D` history:
/// 1. Newest latest bar timestamp (`bars.last().timestamp`)
/// 2. Match against `KNOWN_HOSE_MIGRATED_TICKERS` / `fallback_ex`
/// 3. Total bar count (`bars.len()`)
pub fn resolve_and_stitch_migrated_vn_symbol(
    raw_symbol: &str,
    store: Option<&SqliteMarketStore>,
) -> SymbolKey {
    let bare = raw_symbol
        .trim()
        .split(':')
        .next_back()
        .unwrap_or(raw_symbol)
        .trim()
        .to_ascii_uppercase();
    let fallback_ex = if KNOWN_HOSE_MIGRATED_TICKERS.contains(&bare.as_str()) {
        "HOSE"
    } else {
        infer_vn_exchange_for_ticker(&bare, false)
    };

    let Some(st) = store else {
        return SymbolKey::new(fallback_ex, &bare)
            .unwrap_or_else(|_| SymbolKey::new("HOSE", "FPT").expect("valid"));
    };

    let mut best_ex = fallback_ex;
    let mut best_rank: Option<(i64, u8, usize)> = None;
    for ex in ["HOSE", "HNX", "UPCOM"] {
        let Ok(sym_k) = SymbolKey::new(ex, &bare) else {
            continue;
        };
        let meta_opt = st
            .series_meta(&SeriesKey::new(&sym_k, Interval::D1, Adjustment::Splits))
            .ok()
            .flatten()
            .filter(|m| m.bar_count > 0)
            .or_else(|| {
                st.series_meta(&SeriesKey::new(
                    &sym_k,
                    Interval::D1,
                    Adjustment::Unadjusted,
                ))
                .ok()
                .flatten()
                .filter(|m| m.bar_count > 0)
            });
        if let Some(meta) = meta_opt {
            let rank = (
                meta.latest_ms,
                u8::from(ex == fallback_ex),
                meta.bar_count.min(5_000),
            );
            if best_rank.is_none_or(|cur| rank > cur) {
                best_rank = Some(rank);
                best_ex = ex;
            }
        }
    }
    if best_rank.is_none() {
        for ex in ["HOSE", "HNX", "UPCOM"] {
            let Ok(sym_k) = SymbolKey::new(ex, &bare) else {
                continue;
            };
            let bars = st
                .query_bars(
                    &SeriesKey::new(&sym_k, Interval::D1, Adjustment::Splits),
                    BarQueryMode::Init,
                    5_000,
                )
                .ok()
                .filter(|p| !p.bars.is_empty())
                .or_else(|| {
                    st.query_bars(
                        &SeriesKey::new(&sym_k, Interval::D1, Adjustment::Unadjusted),
                        BarQueryMode::Init,
                        5_000,
                    )
                    .ok()
                    .filter(|p| !p.bars.is_empty())
                })
                .map(|p| p.bars)
                .unwrap_or_default();
            if let Some(last_bar) = bars.last() {
                let rank = (last_bar.timestamp, u8::from(ex == fallback_ex), bars.len());
                if best_rank.is_none_or(|cur| rank > cur) {
                    best_rank = Some(rank);
                    best_ex = ex;
                }
            }
        }
    }

    SymbolKey::new(best_ex, &bare).unwrap_or_else(|_| SymbolKey::new("HOSE", "FPT").expect("valid"))
}

/// Pure Read-Only (`0-byte` SQLite write) helper that queries `canonical`'s `1D` series and
/// seamlessly prepends pre-migration historical bars from legacy exchanges (`UPCOM`/`HNX`/`HOSE`)
/// in memory, chaining reverse-chronological boundary adjustments (`HOSE <- HNX <- UPCOM`) so
/// corporate splits on intermediate or final exchanges never create a false price cliff.
pub fn query_stitched_d1_bars_readonly(
    store: &SqliteMarketStore,
    canonical: &SymbolKey,
    adj: Adjustment,
    limit: usize,
) -> Vec<OhlcvBar> {
    let fetch_cap = limit.max(5_000);
    let canon_key = SeriesKey::new(canonical, Interval::D1, adj);
    let mut accumulated = store
        .query_bars(&canon_key, BarQueryMode::Init, fetch_cap)
        .map(|p| p.bars)
        .unwrap_or_default();
    if accumulated.is_empty() {
        return Vec::new();
    }

    let mut unadj_by_day: BTreeMap<i64, f64> = if adj == Adjustment::Splits {
        store
            .query_bars(
                &SeriesKey::new(canonical, Interval::D1, Adjustment::Unadjusted),
                BarQueryMode::Init,
                fetch_cap,
            )
            .ok()
            .map(|p| {
                p.bars
                    .into_iter()
                    .filter(|u| u.close > 1e-6)
                    .map(|u| (bar_ict_civil_day(u.timestamp), u.close))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        BTreeMap::new()
    };

    // Gather non-empty legacy exchange segments and sort reverse-chronologically by latest bar timestamp
    // so multi-hop migrations (e.g. `UPCOM -> HNX -> HOSE`) chain boundary factors right-to-left!
    let mut legacy_segments: Vec<(SymbolKey, Vec<OhlcvBar>, i64)> = Vec::new();
    for ex in ["HNX", "UPCOM", "HOSE"] {
        if ex == canonical.exchange {
            continue;
        }
        let Ok(other_sym) = SymbolKey::new(ex, &canonical.symbol) else {
            continue;
        };
        let Ok(other_page) = store.query_bars(
            &SeriesKey::new(&other_sym, Interval::D1, adj),
            BarQueryMode::Init,
            fetch_cap,
        ) else {
            continue;
        };
        if let Some(last_ts) = other_page.bars.last().map(|b| b.timestamp) {
            legacy_segments.push((other_sym, other_page.bars, last_ts));
        }
    }
    legacy_segments.sort_by_key(|a| std::cmp::Reverse(a.2));

    for (other_sym, other_bars, _) in legacy_segments {
        let earliest_cur = &accumulated[0];
        let earliest_cur_ts = earliest_cur.timestamp;
        let earliest_cur_day = bar_ict_civil_day(earliest_cur_ts);

        let cur_days_map: BTreeMap<i64, f64> = if adj == Adjustment::Splits {
            accumulated
                .iter()
                .take(60)
                .filter(|b| b.close > 1e-6)
                .map(|b| (bar_ict_civil_day(b.timestamp), b.close))
                .collect()
        } else {
            BTreeMap::new()
        };
        let k_cur_boundary: Option<f64> = if adj == Adjustment::Splits && earliest_cur.close > 1e-6
        {
            unadj_by_day
                .get(&earliest_cur_day)
                .map(|&u_close| earliest_cur.close / u_close)
                .filter(|k| k.is_finite() && (0.005..=50.0).contains(k))
        } else {
            None
        };
        let other_unadj_map: BTreeMap<i64, f64> = if adj == Adjustment::Splits {
            store
                .query_bars(
                    &SeriesKey::new(&other_sym, Interval::D1, Adjustment::Unadjusted),
                    BarQueryMode::Init,
                    fetch_cap,
                )
                .ok()
                .map(|p| {
                    p.bars
                        .into_iter()
                        .filter(|u| u.close > 1e-6)
                        .map(|u| (bar_ict_civil_day(u.timestamp), u.close))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            BTreeMap::new()
        };

        let mut scale = 1.0_f64;
        if adj == Adjustment::Splits {
            // 1. Exact overlap day between legacy segment and current accumulated series
            let overlap_scale = other_bars.iter().rev().find_map(|b| {
                if b.close <= 1e-6 {
                    return None;
                }
                let d = bar_ict_civil_day(b.timestamp);
                cur_days_map.get(&d).map(|&c_close| c_close / b.close)
            });

            if let Some(ov) = overlap_scale.filter(|s| s.is_finite() && (0.01..=100.0).contains(s))
            {
                scale = ov;
            } else if let Some(last_pre) = other_bars
                .iter()
                .rfind(|b| bar_ict_civil_day(b.timestamp) < earliest_cur_day && b.close > 1e-6)
            {
                let last_pre_day = bar_ict_civil_day(last_pre.timestamp);
                // 2. Chained Dual-Plane split-factor handoff (`k_cur_boundary / k_legacy`)
                let dual_k_scale = k_cur_boundary.and_then(|k_cur| {
                    other_unadj_map.get(&last_pre_day).map(|&u_close| {
                        let k_leg = last_pre.close / u_close;
                        if k_leg > 1e-6 { k_cur / k_leg } else { 1.0 }
                    })
                });

                if let Some(dk) =
                    dual_k_scale.filter(|s| s.is_finite() && (0.01..=100.0).contains(s))
                {
                    scale = dk;
                } else if (earliest_cur_day - last_pre_day) <= 45 && earliest_cur.open > 1e-6 {
                    // 3. Adjacent handoff fallback when Unadjusted is absent
                    let r = earliest_cur.open / last_pre.close;
                    if r.is_finite() && (0.02..=50.0).contains(&r) && !(0.78..=1.28).contains(&r) {
                        scale = r;
                    }
                }
            }
        }

        let apply_scale = (scale - 1.0).abs() > 1e-4 && scale > 0.0;
        let mut prepended: Vec<OhlcvBar> = Vec::new();
        for mut b in other_bars {
            let b_day = bar_ict_civil_day(b.timestamp);
            if b.timestamp < earliest_cur_ts && b_day < earliest_cur_day {
                if apply_scale {
                    b.open *= scale;
                    b.high *= scale;
                    b.low *= scale;
                    b.close *= scale;
                    b.volume /= scale;
                }
                if let Some(&u_c) = other_unadj_map.get(&b_day) {
                    unadj_by_day.entry(b_day).or_insert(u_c);
                }
                prepended.push(b);
            }
        }
        if !prepended.is_empty() {
            prepended.sort_by_key(|b| b.timestamp);
            prepended.dedup_by_key(|b| bar_ict_civil_day(b.timestamp));
            prepended.extend(accumulated);
            accumulated = prepended;
        }
    }

    if accumulated.len() > limit {
        accumulated = accumulated.split_off(accumulated.len() - limit);
    }
    accumulated
}

// ============================================================================
// Synced Portfolio, Transactions, Dividends & Advisor Profile DTOs
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealOpeningPositionDto {
    pub symbol: String,
    pub canonical_ticker: String,
    pub quantity: f64,
    pub basis_vnd: Option<f64>,
    pub avg_cost_vnd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealHoldingItemDto {
    pub symbol: String,
    pub canonical_ticker: String,
    pub instrument_kind: RealInstrumentKind,
    pub state: String,
    pub quantity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sellable_qty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_t2_qty: Option<f64>,
    pub avg_cost_vnd: f64,
    pub cost_basis_vnd: f64,
    pub market_price_vnd: f64,
    pub market_value_vnd: f64,
    pub unrealized_pnl_vnd: Option<f64>,
    pub unrealized_pnl_pct: Option<f64>,
    pub realized_pnl_vnd: Option<f64>,
    pub nav_weight_pct: Option<f64>,
}

/// Point-in-Time (`<= as_of`) Read-Only open-holdings & Weighted-Average-Cost (`WAC`) reconstructor
/// enforcing Guardrail #6 on single-row `real_portfolio_workspace_state`:
/// - When `as_of` is `None` or `as_of >= ws.as_of`, returns `(ws.as_of, ws.holdings)` directly;
/// - When `as_of < ws.as_of`, strictly reconstructs open positions and `avg_cost_vnd` in `VND`
///   from `ws.opening_positions + real_broker_transactions (<= as_of) + real_broker_dividends (<= as_of)`
///   so post-`as_of` buys/sells/dividends NEVER leak backward into historical shield/chart/KT01/basket views!
#[must_use]
pub fn reconstruct_pit_holdings_from_ledger_as_of(
    ws: &RealPortfolioWorkspaceSnapshotDto,
    transactions: &[RealBrokerTransactionRecord],
    dividends: &[RealBrokerDividendRecord],
    market_store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
) -> (String, Vec<RealHoldingItemDto>) {
    let as_of_clean = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());
    let Some(cutoff) = as_of_clean else {
        let mut live: Vec<RealHoldingItemDto> = ws
            .holdings
            .iter()
            .filter(|h| h.quantity > 1e-6)
            .cloned()
            .collect();
        if live
            .iter()
            .any(|h| h.sellable_qty.is_none() || h.locked_t2_qty.is_none())
        {
            refresh_pit_vsd_t2_split_for_holdings(ws, &mut live, transactions, &ws.as_of);
        }
        return (ws.as_of.clone(), live);
    };
    if cutoff >= ws.as_of.as_str() {
        let mut live: Vec<RealHoldingItemDto> = ws
            .holdings
            .iter()
            .filter(|h| h.quantity > 1e-6)
            .cloned()
            .collect();
        if cutoff > ws.as_of.as_str()
            || live
                .iter()
                .any(|h| h.sellable_qty.is_none() || h.locked_t2_qty.is_none())
        {
            refresh_pit_vsd_t2_split_for_holdings(ws, &mut live, transactions, cutoff);
        }
        return (ws.as_of.clone(), live);
    }

    #[derive(Clone)]
    struct PitAcc {
        symbol: String,
        canonical_ticker: String,
        instrument_kind: RealInstrumentKind,
        qty: f64,
        cost_basis_vnd: f64,
        realized_pnl_vnd: f64,
        entry_date: String,
    }

    let open_dt = ws.opening_date.as_deref().unwrap_or("2021-01-01");
    let mut acc_map: BTreeMap<String, PitAcc> = BTreeMap::new();
    if cutoff >= open_dt {
        for op in &ws.opening_positions {
            if op.quantity <= 1e-6 {
                continue;
            }
            let sym = op.symbol.trim().to_ascii_uppercase();
            if sym.is_empty() {
                continue;
            }
            let basis = op
                .basis_vnd
                .or_else(|| op.avg_cost_vnd.map(|a| a * op.quantity))
                .unwrap_or(0.0)
                .max(0.0);
            acc_map.insert(
                sym.clone(),
                PitAcc {
                    symbol: sym.clone(),
                    canonical_ticker: if op.canonical_ticker.trim().is_empty() {
                        format!("HOSE:{sym}")
                    } else {
                        op.canonical_ticker.clone()
                    },
                    instrument_kind: classify_vn_personal_instrument(&sym),
                    qty: op.quantity,
                    cost_basis_vnd: basis,
                    realized_pnl_vnd: 0.0,
                    entry_date: open_dt.to_owned(),
                },
            );
        }
    }

    #[derive(Clone)]
    enum LedgerEvent<'a> {
        StockDiv(&'a RealBrokerDividendRecord),
        Tx(&'a RealBrokerTransactionRecord),
    }
    let mut events: Vec<(&str, u8, LedgerEvent<'_>)> = Vec::new();
    let has_open_seed = !ws.opening_positions.is_empty();
    for d in dividends {
        let dt = d.ex_or_pay_date.trim();
        if d.stock_shares > 0 && dt <= cutoff && (!has_open_seed || dt >= open_dt) {
            events.push((dt, 0, LedgerEvent::StockDiv(d)));
        }
    }
    for t in transactions {
        let dt = t.trade_date.trim();
        if t.quantity > 1e-6 && dt <= cutoff && (!has_open_seed || dt >= open_dt) {
            events.push((dt, 1, LedgerEvent::Tx(t)));
        }
    }
    events.sort_by(|a, b| a.0.cmp(b.0).then_with(|| a.1.cmp(&b.1)));

    for (_, _, ev) in events {
        match ev {
            LedgerEvent::StockDiv(d) => {
                let sym = d.symbol.trim().to_ascii_uppercase();
                if let Some(acc) = acc_map.get_mut(&sym)
                    && acc.qty > 1e-6
                    && d.ex_or_pay_date.as_str() >= acc.entry_date.as_str()
                {
                    acc.qty += d.stock_shares as f64;
                }
            }
            LedgerEvent::Tx(t) => {
                let sym = t.symbol.trim().to_ascii_uppercase();
                if sym.is_empty() {
                    continue;
                }
                let side = t.order_side.trim().to_ascii_uppercase();
                if side == "BUY" || side == "TRANSFER_IN" {
                    let entry = acc_map.entry(sym.clone()).or_insert_with(|| PitAcc {
                        symbol: sym.clone(),
                        canonical_ticker: if t.canonical_ticker.trim().is_empty() {
                            format!("HOSE:{sym}")
                        } else {
                            t.canonical_ticker.clone()
                        },
                        instrument_kind: t.instrument_kind,
                        qty: 0.0,
                        cost_basis_vnd: 0.0,
                        realized_pnl_vnd: 0.0,
                        entry_date: t.trade_date.clone(),
                    });
                    if entry.qty <= 1e-6 {
                        entry.qty = 0.0;
                        entry.cost_basis_vnd = 0.0;
                        entry.entry_date = t.trade_date.clone();
                    }
                    let leg_cost = if side == "TRANSFER_IN" {
                        t.external_value_vnd
                            .unwrap_or(if t.gross_amount_vnd > 0.0 {
                                t.gross_amount_vnd
                            } else {
                                t.quantity * t.price_vnd
                            })
                            .max(0.0)
                    } else {
                        let gross = if t.gross_amount_vnd > 0.0 {
                            t.gross_amount_vnd
                        } else {
                            t.quantity * t.price_vnd
                        };
                        (gross + t.fee_vnd.max(0.0)).max(0.0)
                    };
                    entry.qty += t.quantity;
                    entry.cost_basis_vnd += leg_cost;
                } else if (side == "SELL" || side == "TRANSFER_OUT")
                    && let Some(acc) = acc_map.get_mut(&sym)
                    && acc.qty > 1e-6
                {
                    let sold = t.quantity.min(acc.qty);
                    let avg_before = acc.cost_basis_vnd / acc.qty;
                    let cost_removed = avg_before * sold;
                    let gross = if t.gross_amount_vnd > 0.0 {
                        t.gross_amount_vnd
                    } else {
                        sold * t.price_vnd
                    };
                    let net_proceeds =
                        (gross - t.fee_vnd.max(0.0) - t.tax_pit_vnd.max(0.0)).max(0.0);
                    acc.realized_pnl_vnd += net_proceeds - cost_removed;
                    acc.qty = (acc.qty - sold).max(0.0);
                    acc.cost_basis_vnd = if acc.qty <= 1e-6 {
                        0.0
                    } else {
                        (acc.cost_basis_vnd - cost_removed).max(0.0)
                    };
                }
            }
        }
    }

    let cutoff_eod_ms = NaiveDate::parse_from_str(cutoff, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_milli_opt(23, 59, 59, 999))
        .map(|dt| dt.and_utc().timestamp_millis());
    let unadj_close_map = market_store
        .and_then(|st| st.load_vn_unadjusted_close_map(cutoff_eod_ms).ok())
        .unwrap_or_default();
    let ref_nav = if ws.nav_vnd > 0.0 {
        ws.nav_vnd
    } else {
        ws.advisor_profile.nav_vnd.unwrap_or(1.0)
    }
    .max(1.0);

    let mut out = Vec::new();
    for acc in acc_map.into_values() {
        if acc.qty <= 1e-6 {
            continue;
        }
        let avg_cost_vnd = acc.cost_basis_vnd / acc.qty;
        let market_price_vnd = unadj_close_map
            .get(&acc.canonical_ticker)
            .or_else(|| unadj_close_map.get(&acc.symbol))
            .copied()
            .filter(|p| p.is_finite() && *p > 0.0)
            .unwrap_or(avg_cost_vnd);
        let market_value_vnd = acc.qty * market_price_vnd;
        let unrealized_pnl_vnd = market_value_vnd - acc.cost_basis_vnd;
        let unrealized_pnl_pct = if acc.cost_basis_vnd > 1e-6 {
            Some((unrealized_pnl_vnd / acc.cost_basis_vnd) * 100.0)
        } else {
            None
        };
        let unsettled_buy_vol = compute_unsettled_vsd_t2_buy_volume_as_of(
            &acc.symbol,
            &acc.canonical_ticker,
            transactions,
            open_dt,
            cutoff,
        );
        let locked_t2_qty = acc.qty.min(unsettled_buy_vol.max(0.0));
        let sellable_qty = (acc.qty - locked_t2_qty).max(0.0);

        out.push(RealHoldingItemDto {
            symbol: acc.symbol,
            canonical_ticker: acc.canonical_ticker,
            instrument_kind: acc.instrument_kind,
            state: "pit_reconstructed".to_owned(),
            quantity: acc.qty,
            sellable_qty: Some(sellable_qty),
            locked_t2_qty: Some(locked_t2_qty),
            avg_cost_vnd,
            cost_basis_vnd: acc.cost_basis_vnd,
            market_price_vnd,
            market_value_vnd,
            unrealized_pnl_vnd: Some(unrealized_pnl_vnd),
            unrealized_pnl_pct,
            realized_pnl_vnd: Some(acc.realized_pnl_vnd),
            nav_weight_pct: Some(((market_value_vnd / ref_nav) * 100.0).clamp(0.0, 100.0)),
        });
    }
    out.sort_by(|a, b| {
        b.market_value_vnd
            .partial_cmp(&a.market_value_vnd)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    (cutoff.to_owned(), out)
}

/// Computes unsettled VSD `T+2.5` buy volume strictly `<= cutoff` using `VIETNAM_HOLIDAYS_V1`.
#[must_use]
pub fn compute_unsettled_vsd_t2_buy_volume_as_of(
    symbol: &str,
    canonical_ticker: &str,
    transactions: &[RealBrokerTransactionRecord],
    open_dt: &str,
    cutoff: &str,
) -> f64 {
    let Ok(cut_dt) = NaiveDate::parse_from_str(cutoff.trim(), "%Y-%m-%d") else {
        return 0.0;
    };
    use chrono::Datelike;
    let is_vn_trading_day = |d: NaiveDate| -> bool {
        let wd = d.weekday().number_from_monday();
        wd < 6 && !sumi_core::journal::is_vn_exchange_holiday_ymd(d.year(), d.month(), d.day())
    };
    let sym_up = symbol.trim().to_ascii_uppercase();
    let canon_up = canonical_ticker.trim().to_ascii_uppercase();
    let mut sum_unsettled = 0.0_f64;
    for t in transactions {
        if !t.order_side.trim().eq_ignore_ascii_case("BUY") || t.quantity <= 0.0 {
            continue;
        }
        let t_sym = t.symbol.trim().to_ascii_uppercase();
        if t_sym != sym_up && t_sym != canon_up {
            continue;
        }
        let t_dt_str = t.trade_date.trim();
        if t_dt_str > cutoff || t_dt_str < open_dt {
            continue;
        }
        let Ok(mut eff) = NaiveDate::parse_from_str(t_dt_str, "%Y-%m-%d") else {
            continue;
        };
        if (cut_dt - eff).num_days() > 45 {
            continue;
        }
        for _ in 0..20 {
            if is_vn_trading_day(eff) || eff > cut_dt {
                break;
            }
            eff += chrono::Duration::days(1);
        }
        if eff > cut_dt {
            sum_unsettled += t.quantity;
            continue;
        }
        let mut elapsed = 0_u32;
        let mut cur = eff + chrono::Duration::days(1);
        while cur <= cut_dt && elapsed < 2 {
            if is_vn_trading_day(cur) {
                elapsed += 1;
            }
            cur += chrono::Duration::days(1);
        }
        if elapsed < 2 {
            sum_unsettled += t.quantity;
        }
    }
    sum_unsettled
}

/// Refreshes `(sellable_qty, locked_t2_qty)` in-place on live holdings when `as_of > ws.as_of`
/// or when upstream snapshot omitted `sellable_qty` / `locked_t2_qty`, strictly respecting
/// `real_broker_transactions <= cutoff` and `VIETNAM_HOLIDAYS_V1`.
pub fn refresh_pit_vsd_t2_split_for_holdings(
    ws: &RealPortfolioWorkspaceSnapshotDto,
    holdings: &mut [RealHoldingItemDto],
    transactions: &[RealBrokerTransactionRecord],
    cutoff: &str,
) {
    let open_dt = ws.opening_date.as_deref().unwrap_or("2021-01-01");
    let force_recompute = cutoff > ws.as_of.as_str();
    for h in holdings.iter_mut() {
        if !force_recompute && h.sellable_qty.is_some() && h.locked_t2_qty.is_some() {
            continue;
        }
        let unsettled = compute_unsettled_vsd_t2_buy_volume_as_of(
            &h.symbol,
            &h.canonical_ticker,
            transactions,
            open_dt,
            cutoff,
        );
        let locked = h.quantity.max(0.0).min(unsettled.max(0.0));
        let sellable = (h.quantity.max(0.0) - locked).max(0.0);
        h.sellable_qty = Some(sellable);
        h.locked_t2_qty = Some(locked);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealAnnualPerformanceRowDto {
    pub year: i32,
    pub state: String,
    pub nav_open_vnd: Option<f64>,
    pub nav_end_vnd: Option<f64>,
    pub external_flow_vnd: f64,
    pub pnl_vnd: Option<f64>,
    pub realized_pnl_vnd: Option<f64>,
    pub cash_dividends_vnd: Option<f64>,
    pub broker_costs_vnd: Option<f64>,
    pub twr_pct: Option<f64>,
    pub mwr_pct: Option<f64>,
    pub benchmark_pct: Option<f64>,
    pub excess_pp: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealSymbolContributionRowDto {
    pub symbol: String,
    pub pnl_vnd: Option<f64>,
    pub realized_pnl_vnd: Option<f64>,
    pub unrealized_pnl_delta_vnd: Option<f64>,
    pub cash_dividends_vnd: Option<f64>,
    pub broker_costs_vnd: Option<f64>,
    pub trade_fees_vnd: Option<f64>,
    pub trade_pit_vnd: Option<f64>,
    pub net_buy_vnd: Option<f64>,
    pub net_sell_vnd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvisorProfileSyncDto {
    pub state: String,
    pub risk_profile: String,
    pub investment_goal: String,
    pub time_horizon: String,
    pub style_lock: Option<String>,
    pub nav_vnd: Option<f64>,
    pub max_symbol_allocation_pct: f64,
    pub min_cash_buffer_pct: f64,
    pub staged_order_fraction: f64,
    pub averaging_down_policy: String,
}

impl Default for AdvisorProfileSyncDto {
    fn default() -> Self {
        Self {
            state: "default_trader_profile".to_owned(),
            risk_profile: "balanced".to_owned(),
            investment_goal: "balanced_growth".to_owned(),
            time_horizon: "medium_term".to_owned(),
            style_lock: Some("trading".to_owned()),
            nav_vnd: None,
            // Matches `agent_pack/TRADER_PROFILE.md` (`20% NAV` cap per symbol, 3-tranche `1/3` staging, no averaging down)
            max_symbol_allocation_pct: 20.0,
            min_cash_buffer_pct: 10.0,
            staged_order_fraction: 1.0 / 3.0,
            averaging_down_policy: "disabled".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealPortfolioWorkspaceSnapshotDto {
    pub workspace_revision: String,
    pub as_of: String,
    pub nav_vnd: f64,
    pub cash_vnd: f64,
    pub market_value_vnd: f64,
    pub opening_date: Option<String>,
    pub opening_cash_vnd: Option<f64>,
    #[serde(default)]
    pub performance_start: Option<String>,
    #[serde(default)]
    pub period_start: Option<String>,
    pub opening_positions: Vec<RealOpeningPositionDto>,
    pub holdings: Vec<RealHoldingItemDto>,
    pub annual_table: Vec<RealAnnualPerformanceRowDto>,
    pub contributions: Vec<RealSymbolContributionRowDto>,
    pub advisor_profile: AdvisorProfileSyncDto,
    pub synced_at_ms: i64,
    pub borrowed_from_yumeko: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealBrokerTransactionRecord {
    pub tx_uid: String,
    pub upstream_id: Option<i64>,
    pub trade_date: String,
    pub symbol: String,
    pub canonical_ticker: String,
    pub instrument_kind: RealInstrumentKind,
    /// `"BUY"` | `"SELL"` | `"TRANSFER_IN"` | `"TRANSFER_OUT"`
    pub order_side: String,
    pub quantity: f64,
    pub price_vnd: f64,
    pub gross_amount_vnd: f64,
    pub fee_vnd: f64,
    pub tax_pit_vnd: f64,
    pub external_value_vnd: Option<f64>,
    pub synced_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealBrokerDividendRecord {
    pub div_uid: String,
    pub upstream_id: Option<i64>,
    pub ex_or_pay_date: String,
    pub symbol: String,
    pub stock_shares: i64,
    pub cash_vnd: f64,
    pub synced_at_ms: i64,
}

fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullPersonalGatewayBundle {
    pub workspace: RealPortfolioWorkspaceSnapshotDto,
    pub transactions: Vec<RealBrokerTransactionRecord>,
    pub dividends: Vec<RealBrokerDividendRecord>,
    #[serde(default = "default_true_bool")]
    pub dividends_fetched_ok: bool,
    pub full_resync_performed: bool,
    pub pages_fetched: usize,
    pub backfilled_symbols: Vec<String>,
}

// ============================================================================
// Wire Parsers for the 4 Canonical `/personal/v1/*` Endpoints
// ============================================================================

fn unwrap_gateway_data(raw: &Value) -> &Value {
    if let Some(d) = raw.get("data").filter(|v| v.is_object() || v.is_array()) {
        if let Some(ws) = d.get("workspace").filter(|v| v.is_object()) {
            return ws;
        }
        if let Some(pf) = d.get("portfolio").filter(|v| {
            v.is_object()
                && (v.get("overview").is_some()
                    || v.get("policy").is_some()
                    || v.get("contributions").is_some())
        }) {
            return pf;
        }
        return d;
    }
    if let Some(ws) = raw.get("workspace").filter(|v| v.is_object()) {
        return ws;
    }
    if let Some(pf) = raw.get("portfolio").filter(|v| {
        v.is_object()
            && (v.get("overview").is_some()
                || v.get("policy").is_some()
                || v.get("contributions").is_some())
    }) {
        return pf;
    }
    raw
}

pub fn parse_portfolio_workspace_payload(
    raw: &Value,
    advisor_profile: AdvisorProfileSyncDto,
    borrowed_from_yumeko: bool,
    store: Option<&SqliteMarketStore>,
) -> Result<RealPortfolioWorkspaceSnapshotDto, PersonalGatewayError> {
    let ws = unwrap_gateway_data(raw);
    let obj = ws.as_object().ok_or_else(|| {
        PersonalGatewayError::simple(
            502,
            "INVALID_WORKSPACE_PAYLOAD",
            "Payload /personal/v1/portfolio/workspace không phải object.",
        )
    })?;

    let revision = obj
        .get("revision")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            let mut h = Sha256::new();
            h.update(ws.to_string().as_bytes());
            hex::encode(h.finalize())
        });

    let overview = obj.get("overview").and_then(Value::as_object);
    let as_of = overview
        .and_then(|ov| ov.get("as_of"))
        .and_then(Value::as_str)
        .or_else(|| {
            obj.get("coverage")
                .and_then(|c| c.get("today").or_else(|| c.get("latest_valuation")))
                .and_then(Value::as_str)
        })
        .unwrap_or("2026-12-31")
        .to_owned();

    let nav_vnd = overview
        .and_then(|ov| parse_finite_json_f64(ov.get("nav")))
        .or_else(|| {
            overview
                .and_then(|ov| ov.get("reference"))
                .and_then(|r| parse_finite_json_f64(r.get("nav")))
        })
        .or(advisor_profile.nav_vnd)
        .unwrap_or(0.0);
    let cash_vnd = overview
        .and_then(|ov| parse_finite_json_f64(ov.get("cash")))
        .unwrap_or(0.0);
    let market_value_vnd = overview
        .and_then(|ov| parse_finite_json_f64(ov.get("market_value")))
        .unwrap_or_else(|| (nav_vnd - cash_vnd).max(0.0));

    let policy = obj.get("policy").and_then(Value::as_object);
    let opening_date = policy
        .and_then(|p| p.get("opening_date"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| {
            obj.get("legacy_opening")
                .and_then(|l| l.get("date"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        });
    let opening_cash_vnd = policy.and_then(|p| parse_finite_json_f64(p.get("opening_cash")));
    let performance_start = ws
        .pointer("/coverage/performance_start")
        .and_then(Value::as_str)
        .or_else(|| {
            raw.pointer("/data/coverage/performance_start")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            raw.pointer("/coverage/performance_start")
                .and_then(Value::as_str)
        })
        .map(|s| s.trim().chars().take(10).collect::<String>())
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
        .or_else(|| {
            opening_date
                .as_deref()
                .map(|s| s.trim().chars().take(10).collect::<String>())
                .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
                .map(|d| (d + TimeDelta::days(1)).format("%Y-%m-%d").to_string())
        });
    let period_start = obj
        .get("period")
        .and_then(|p| p.get("start").or_else(|| p.get("from")))
        .and_then(Value::as_str)
        .or_else(|| {
            obj.get("contributions")
                .and_then(|c| c.get("period"))
                .and_then(|p| p.get("start").or_else(|| p.get("from")))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            raw.get("data")
                .and_then(|d| d.get("period"))
                .and_then(|p| p.get("start").or_else(|| p.get("from")))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            raw.get("period")
                .and_then(|p| p.get("start").or_else(|| p.get("from")))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            raw.pointer("/data/resolved_period/from")
                .and_then(Value::as_str)
        })
        .or_else(|| raw.pointer("/resolved_period/from").and_then(Value::as_str))
        .map(|s| s.trim().chars().take(10).collect::<String>())
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

    let mut opening_positions = Vec::new();
    if let Some(open_map) = policy
        .and_then(|p| p.get("opening_positions"))
        .and_then(Value::as_object)
    {
        for (raw_sym, pv) in open_map {
            let sym = raw_sym.trim().to_ascii_uppercase();
            let qty = parse_finite_json_f64(pv.get("quantity")).unwrap_or(0.0);
            if sym.is_empty() || qty <= 0.0 {
                continue;
            }
            let basis = parse_finite_json_f64(pv.get("basis"));
            let avg_cost = basis.filter(|&b| b > 0.0).map(|b| b / qty);
            let canon = resolve_and_stitch_migrated_vn_symbol(&sym, store);
            opening_positions.push(RealOpeningPositionDto {
                symbol: sym,
                canonical_ticker: canon.ticker(),
                quantity: qty,
                basis_vnd: basis,
                avg_cost_vnd: avg_cost,
            });
        }
    }
    opening_positions.sort_by(|a, b| a.symbol.cmp(&b.symbol));

    let mut holdings = Vec::new();
    if let Some(h_arr) = overview
        .and_then(|ov| ov.get("holdings"))
        .and_then(Value::as_array)
    {
        for h in h_arr {
            let Some(sym_raw) = h.get("symbol").and_then(Value::as_str) else {
                continue;
            };
            let sym = sym_raw.trim().to_ascii_uppercase();
            let qty = parse_finite_json_f64(h.get("quantity")).unwrap_or(0.0);
            if qty <= 0.0 {
                continue;
            }
            let state = h
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("complete")
                .to_owned();
            let mkt_val_opt = parse_finite_json_f64(h.get("market_value"));
            let unreal_raw = parse_finite_json_f64(h.get("unrealized_pnl"));
            let basis = parse_finite_json_f64(h.get("basis")).unwrap_or(0.0);
            let avg_cost_total_hint = if basis > 0.0 {
                Some(basis)
            } else if let (Some(mv), Some(upnl)) = (mkt_val_opt, unreal_raw) {
                (mv - upnl > 0.0).then_some(mv - upnl)
            } else if parse_finite_json_f64(h.get("avg_cost")).is_some_and(|px| px < 1_000.0) {
                mkt_val_opt
            } else {
                None
            };
            let avg_cost = if basis > 0.0 {
                basis / qty
            } else {
                resolve_personal_price_to_vnd_with_hint(h.get("avg_cost"), qty, avg_cost_total_hint)
                    .unwrap_or(0.0)
            };
            let mkt_px = resolve_personal_price_to_vnd_with_hint(h.get("price"), qty, mkt_val_opt)
                .unwrap_or(avg_cost);
            let mkt_val = mkt_val_opt.unwrap_or(mkt_px * qty);
            let unreal = unreal_raw.or_else(|| (basis > 0.0).then_some(mkt_val - basis));
            let unreal_pct = unreal
                .zip((basis > 0.0).then_some(basis))
                .map(|(u, b)| (u / b) * 100.0);
            let realized = parse_finite_json_f64(h.get("realized_pnl"));
            let weight = parse_finite_json_f64(h.get("nav_weight_pct"))
                .or_else(|| (nav_vnd > 0.0).then_some((mkt_val / nav_vnd) * 100.0));
            let inst_kind = classify_vn_personal_instrument(&sym);
            let canon = resolve_and_stitch_migrated_vn_symbol(&sym, store);

            let sellable_qty = parse_finite_json_f64(h.get("sellable_qty"));
            let locked_t2_qty = parse_finite_json_f64(h.get("locked_t2_qty"));
            holdings.push(RealHoldingItemDto {
                symbol: sym,
                canonical_ticker: canon.ticker(),
                instrument_kind: inst_kind,
                state,
                quantity: qty,
                sellable_qty,
                locked_t2_qty,
                avg_cost_vnd: avg_cost,
                cost_basis_vnd: basis,
                market_price_vnd: mkt_px,
                market_value_vnd: mkt_val,
                unrealized_pnl_vnd: unreal,
                unrealized_pnl_pct: unreal_pct,
                realized_pnl_vnd: realized,
                nav_weight_pct: weight,
            });
        }
    }

    let metric_val = |parent: &Value, key: &str| -> Option<f64> {
        let m = parent.get(key)?;
        if m.is_object() {
            parse_finite_json_f64(m.get("value"))
        } else {
            parse_finite_json_f64(Some(m))
        }
    };

    let mut annual_table = Vec::new();
    if let Some(ann_arr) = obj.get("annual").and_then(Value::as_array) {
        for yv in ann_arr {
            let Some(year) = yv.get("year").and_then(Value::as_i64) else {
                continue;
            };
            let bd = yv.get("pnl_breakdown");
            annual_table.push(RealAnnualPerformanceRowDto {
                year: year as i32,
                state: yv
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("partial")
                    .to_owned(),
                nav_open_vnd: parse_finite_json_f64(yv.get("nav_open")),
                nav_end_vnd: parse_finite_json_f64(yv.get("nav_end")),
                external_flow_vnd: parse_finite_json_f64(yv.get("external_flow")).unwrap_or(0.0),
                pnl_vnd: metric_val(yv, "pnl"),
                realized_pnl_vnd: bd.and_then(|b| parse_finite_json_f64(b.get("realized_pnl"))),
                cash_dividends_vnd: bd.and_then(|b| parse_finite_json_f64(b.get("cash_dividends"))),
                broker_costs_vnd: bd.and_then(|b| parse_finite_json_f64(b.get("broker_costs"))),
                // Doraemon Engine A (`portfolio_workspace_v1`) already emits `twr`, `mwr`,
                // `benchmark`, and `excess_pp` in percentage points (`* 100.0`).
                twr_pct: metric_val(yv, "twr"),
                mwr_pct: metric_val(yv, "mwr"),
                benchmark_pct: metric_val(yv, "benchmark"),
                excess_pp: metric_val(yv, "excess_pp"),
            });
        }
    }
    annual_table.sort_by_key(|r| r.year);

    let mut contributions = Vec::new();
    if let Some(c_rows) = obj
        .get("contributions")
        .and_then(|c| c.get("rows"))
        .and_then(Value::as_array)
    {
        for cr in c_rows {
            let Some(sym) = cr.get("symbol").and_then(Value::as_str) else {
                continue;
            };
            contributions.push(RealSymbolContributionRowDto {
                symbol: sym.trim().to_ascii_uppercase(),
                pnl_vnd: metric_val(cr, "pnl"),
                realized_pnl_vnd: parse_finite_json_f64(cr.get("realized_pnl")),
                unrealized_pnl_delta_vnd: parse_finite_json_f64(cr.get("unrealized_pnl_delta")),
                cash_dividends_vnd: parse_finite_json_f64(cr.get("cash_dividends")),
                broker_costs_vnd: parse_finite_json_f64(cr.get("broker_costs")),
                trade_fees_vnd: parse_finite_json_f64(cr.get("trade_fees")),
                trade_pit_vnd: parse_finite_json_f64(cr.get("trade_pit")),
                net_buy_vnd: parse_finite_json_f64(cr.get("net_buy")),
                net_sell_vnd: parse_finite_json_f64(cr.get("net_sell")),
            });
        }
    }

    Ok(RealPortfolioWorkspaceSnapshotDto {
        workspace_revision: revision,
        as_of,
        nav_vnd,
        cash_vnd,
        market_value_vnd,
        opening_date,
        opening_cash_vnd,
        performance_start,
        period_start,
        opening_positions,
        holdings,
        annual_table,
        contributions,
        advisor_profile,
        synced_at_ms: Utc::now().timestamp_millis(),
        borrowed_from_yumeko,
    })
}

pub fn parse_advisor_profile_payload(raw: &Value) -> AdvisorProfileSyncDto {
    let mut def = AdvisorProfileSyncDto::default();
    let root = raw.get("data").unwrap_or(raw);
    if let Some(st) = root
        .get("state")
        .or_else(|| raw.get("state"))
        .and_then(Value::as_str)
    {
        def.state = st.to_owned();
    }
    let prof = root
        .get("profile")
        .filter(|v| v.is_object())
        .or_else(|| raw.get("profile").filter(|v| v.is_object()))
        .unwrap_or(root);
    if !prof.is_object() {
        return def;
    }
    if let Some(s) = prof.get("risk_profile").and_then(Value::as_str) {
        def.risk_profile = s.to_owned();
    }
    if let Some(s) = prof.get("investment_goal").and_then(Value::as_str) {
        def.investment_goal = s.to_owned();
    }
    if let Some(s) = prof.get("time_horizon").and_then(Value::as_str) {
        def.time_horizon = s.to_owned();
    }
    if let Some(s) = prof.get("style_lock").and_then(Value::as_str) {
        def.style_lock = Some(s.to_owned());
    }
    def.nav_vnd = parse_finite_json_f64(prof.get("nav_vnd")).filter(|&v| v > 0.0);
    if let Some(max_pos) = parse_finite_json_f64(prof.get("max_symbol_allocation_pct"))
        .filter(|&v| v > 0.0 && v <= 100.0)
    {
        def.max_symbol_allocation_pct = max_pos;
    }
    if let Some(min_cash) = parse_finite_json_f64(prof.get("min_cash_buffer_pct"))
        .filter(|&v| (0.0..=100.0).contains(&v))
    {
        def.min_cash_buffer_pct = min_cash;
    }
    if let Some(staged) =
        parse_finite_json_f64(prof.get("staged_order_fraction")).filter(|&v| v > 0.0 && v <= 1.0)
    {
        def.staged_order_fraction = staged;
    }
    if let Some(avg_pol) = prof.get("averaging_down_policy").and_then(Value::as_str) {
        def.averaging_down_policy = avg_pol.to_owned();
    }
    def
}

fn normalize_order_side(raw: &str) -> &'static str {
    let up = raw.trim().to_ascii_uppercase().replace(' ', "_");
    match up.as_str() {
        "SELL" | "S" => "SELL",
        "TRANSFER_IN" | "TRANSFERIN" => "TRANSFER_IN",
        "TRANSFER_OUT" | "TRANSFEROUT" => "TRANSFER_OUT",
        _ => "BUY",
    }
}

pub fn parse_transactions_page(
    raw: &Value,
    store: Option<&SqliteMarketStore>,
    synced_at_ms: i64,
) -> (Vec<RealBrokerTransactionRecord>, Option<u64>) {
    let max_pages = raw
        .get("meta")
        .or_else(|| raw.pointer("/data/meta"))
        .and_then(|m| m.get("max_pages").or_else(|| m.get("total_pages")))
        .and_then(Value::as_u64);

    let data = raw.get("data").unwrap_or(raw);
    let arr_opt = data
        .as_array()
        .or_else(|| data.get("items").and_then(Value::as_array))
        .or_else(|| data.get("transactions").and_then(Value::as_array))
        .or_else(|| raw.get("transactions").and_then(Value::as_array))
        .or_else(|| raw.get("items").and_then(Value::as_array));

    let Some(rows) = arr_opt else {
        return (Vec::new(), max_pages);
    };

    let mut out = Vec::with_capacity(rows.len());
    let mut resolved_cache: BTreeMap<String, String> = BTreeMap::new();

    for (idx, r) in rows.iter().enumerate() {
        let Some(sym_raw) = r.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        let symbol = sym_raw.trim().to_ascii_uppercase();
        let date_raw = r
            .get("date")
            .or_else(|| r.get("trade_date"))
            .and_then(Value::as_str)
            .map(|s| s.trim().chars().take(10).collect::<String>())
            .unwrap_or_default();
        if symbol.is_empty()
            || date_raw.len() != 10
            || NaiveDate::parse_from_str(&date_raw, "%Y-%m-%d").is_err()
        {
            continue;
        }

        let qty =
            parse_finite_json_f64(r.get("volume").or_else(|| r.get("quantity"))).unwrap_or(0.0);
        if qty <= 0.0 {
            continue;
        }
        let side_raw = r
            .get("order_type")
            .or_else(|| r.get("order"))
            .or_else(|| r.get("side"))
            .and_then(Value::as_str)
            .unwrap_or("BUY");
        let order_side = normalize_order_side(side_raw).to_owned();
        let fee_vnd = parse_finite_json_f64(r.get("fee")).unwrap_or(0.0).max(0.0);
        let tax_pit_vnd = parse_finite_json_f64(r.get("pit").or_else(|| r.get("tax")))
            .unwrap_or(0.0)
            .max(0.0);
        let raw_amount = parse_finite_json_f64(r.get("amount")).unwrap_or(0.0);
        fn non_empty_str(v: Option<&Value>) -> Option<&str> {
            v.and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        }
        let amount_semantics = non_empty_str(r.get("amount_semantics"))
            .or_else(|| non_empty_str(r.get("amountSemantics")))
            .or_else(|| non_empty_str(data.get("amount_semantics")))
            .or_else(|| non_empty_str(raw.get("amount_semantics")))
            .unwrap_or("included_in_trade_settlement");
        let is_settlement_semantics = matches!(
            amount_semantics.to_ascii_lowercase().as_str(),
            "included_in_trade_settlement" | "legacy_settlement" | "net_settlement"
        );
        let expected_gross_hint = (raw_amount > 0.0).then(|| {
            if is_settlement_semantics {
                match order_side.as_str() {
                    "BUY" => (raw_amount - fee_vnd).max(0.0),
                    "SELL" => raw_amount + fee_vnd + tax_pit_vnd,
                    _ => raw_amount,
                }
            } else {
                raw_amount
            }
        });
        let price_vnd =
            resolve_personal_price_to_vnd_with_hint(r.get("price"), qty, expected_gross_hint)
                .unwrap_or(0.0);
        let gross_amount_vnd = if price_vnd > 0.0 && qty > 0.0 {
            price_vnd * qty
        } else {
            expected_gross_hint.unwrap_or(0.0)
        };
        let eff_price_vnd = if price_vnd > 0.0 {
            price_vnd
        } else if qty > 0.0 && gross_amount_vnd > 0.0 {
            gross_amount_vnd / qty
        } else {
            0.0
        };
        let external_value_vnd =
            parse_finite_json_f64(r.get("external_value").or_else(|| r.get("externalValue")));
        let upstream_id = r.get("id").and_then(Value::as_i64);

        let tx_uid = if let Some(uid) = upstream_id {
            format!("drm_tx_{uid}")
        } else {
            let mut h = Sha256::new();
            h.update(
                format!(
                    "{date_raw}|{symbol}|{order_side}|{qty:.4}|{eff_price_vnd:.2}|{fee_vnd:.2}|{tax_pit_vnd:.2}|{idx}"
                )
                .as_bytes(),
            );
            format!("drm_hash_{}", &hex::encode(h.finalize())[..24])
        };

        let inst_kind = classify_vn_personal_instrument(&symbol);
        let canonical_ticker = if let Some(cached) = resolved_cache.get(&symbol) {
            cached.clone()
        } else {
            let tk = resolve_and_stitch_migrated_vn_symbol(&symbol, store).ticker();
            resolved_cache.insert(symbol.clone(), tk.clone());
            tk
        };

        out.push(RealBrokerTransactionRecord {
            tx_uid,
            upstream_id,
            trade_date: date_raw,
            symbol,
            canonical_ticker,
            instrument_kind: inst_kind,
            order_side,
            quantity: qty,
            price_vnd: eff_price_vnd,
            gross_amount_vnd,
            fee_vnd,
            tax_pit_vnd,
            external_value_vnd,
            synced_at_ms,
        });
    }

    (out, max_pages)
}

pub fn parse_dividends_payload(raw: &Value, synced_at_ms: i64) -> Vec<RealBrokerDividendRecord> {
    let data = raw.get("data").unwrap_or(raw);
    let arr_opt = data
        .as_array()
        .or_else(|| data.get("items").and_then(Value::as_array))
        .or_else(|| data.get("dividends").and_then(Value::as_array))
        .or_else(|| raw.get("dividends").and_then(Value::as_array))
        .or_else(|| raw.get("items").and_then(Value::as_array));
    let Some(rows) = arr_opt else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(rows.len());
    for (idx, r) in rows.iter().enumerate() {
        let Some(sym_raw) = r.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        let symbol = sym_raw.trim().to_ascii_uppercase();
        let date_raw = r
            .get("date")
            .or_else(|| r.get("ex_date"))
            .and_then(Value::as_str)
            .map(|s| s.trim().chars().take(10).collect::<String>())
            .unwrap_or_default();
        if symbol.is_empty() || date_raw.len() != 10 {
            continue;
        }
        let upstream_id = r.get("id").and_then(Value::as_i64);
        let stock_shares = r
            .get("stock")
            .and_then(parse_finite_json_f64_ref)
            .map(|v| v.round() as i64)
            .unwrap_or(0)
            .max(0);
        let cash_vnd = parse_finite_json_f64(r.get("cash")).unwrap_or(0.0).max(0.0);

        let div_uid = if let Some(uid) = upstream_id {
            format!("drm_div_{uid}")
        } else {
            let mut h = Sha256::new();
            h.update(format!("{date_raw}|{symbol}|{stock_shares}|{cash_vnd:.2}|{idx}").as_bytes());
            format!("drm_divh_{}", &hex::encode(h.finalize())[..24])
        };

        out.push(RealBrokerDividendRecord {
            div_uid,
            upstream_id,
            ex_or_pay_date: date_raw,
            symbol,
            stock_shares,
            cash_vnd,
            synced_at_ms,
        });
    }
    out
}

fn parse_finite_json_f64_ref(val: &Value) -> Option<f64> {
    parse_finite_json_f64(Some(val))
}

// ============================================================================
// Full Read-Only Sync Orchestrator + Historical `1D` (`Splits` & `Unadjusted`) Backfill
// ============================================================================

/// Synchronizes all 4 Doraemi `/personal/v1/*` Read-Only endpoints:
/// 1. `GET /personal/v1/portfolio/workspace?preset=all&granularity=yearly`
/// 2. `GET /personal/v1/portfolio/transactions?from=2021-01-01&page=1..max_pages&page_size=100`
/// 3. `GET /personal/v1/portfolio/dividends`
/// 4. `GET /personal/v1/profile/advisor`
///
/// Plus optional `1D` (`Splits` & `Unadjusted`) backfill for historical `2021–2025` symbols!
pub async fn sync_personal_portfolio_from_doraemi(
    explicit_cred_paths: Option<(&Path, &Path)>,
    previous_workspace_revision: Option<&str>,
    last_synced_tx_date: Option<&str>,
    force_full_resync: bool,
    store: Option<&SqliteMarketStore>,
    backfill_provider: Option<&dyn MarketDataProvider>,
) -> Result<FullPersonalGatewayBundle, PersonalGatewayError> {
    let timeout = Duration::from_secs(25);

    // 1. Advisor Profile (`404` / `"missing"` degrades gracefully to `TRADER_PROFILE.md` defaults)
    let advisor_profile = match get_personal_json_with_auto_refresh(
        explicit_cred_paths,
        "/personal/v1/profile/advisor",
        timeout,
    )
    .await
    {
        Ok((prof_json, _)) => parse_advisor_profile_payload(&prof_json),
        Err(err) if err.status == 404 => AdvisorProfileSyncDto::default(),
        Err(err) if err.is_scope_required() || err.is_unauthorized() => return Err(err),
        Err(_) => AdvisorProfileSyncDto::default(),
    };

    // 2. Portfolio View (`preset=all&granularity=yearly` via `/personal/v1/views/portfolio`, which
    // forwards `preset=all` in Doraemi and clamps to `performance_start.min(effective_to)` in Doraemon).
    // If an older server/mock returns 404 on `/personal/v1/views/portfolio`, fall back to
    // `/personal/v1/portfolio/workspace?granularity=yearly`, inspect `coverage.performance_start`
    // (or `policy.opening_date + 1 day`), and re-fetch `?from=<performance_start>&granularity=yearly`
    // ONLY when `period.start > performance_start` (NEVER passing a pre-opening `1990`/`2020` date
    // or `opening_date` itself, where `opening_date - 1 day == None` in Doraemon!).
    let (mut workspace, initial_contrib_unavail) = match get_personal_json_with_auto_refresh(
        explicit_cred_paths,
        "/personal/v1/views/portfolio?preset=all&granularity=yearly",
        timeout,
    )
    .await
    {
        Ok((views_json, borrowed_from_yumeko)) => {
            let unavail = unwrap_gateway_data(&views_json)
                .get("contributions")
                .and_then(|c| c.get("state"))
                .and_then(Value::as_str)
                == Some("unavailable");
            (
                parse_portfolio_workspace_payload(
                    &views_json,
                    advisor_profile.clone(),
                    borrowed_from_yumeko,
                    store,
                )?,
                unavail,
            )
        }
        Err(err) if matches!(err.status, 404 | 405 | 501) => {
            let (ws_json, borrowed_from_yumeko) = get_personal_json_with_auto_refresh(
                explicit_cred_paths,
                "/personal/v1/portfolio/workspace?granularity=yearly",
                timeout,
            )
            .await?;
            let unavail = unwrap_gateway_data(&ws_json)
                .get("contributions")
                .and_then(|c| c.get("state"))
                .and_then(Value::as_str)
                == Some("unavailable");
            (
                parse_portfolio_workspace_payload(
                    &ws_json,
                    advisor_profile.clone(),
                    borrowed_from_yumeko,
                    store,
                )?,
                unavail,
            )
        }
        Err(err) => return Err(err),
    };

    // Recover full `[performance_start ..= as_of]` `contributions` whenever `period_start > clamped_from`
    // (or if an older upstream forwarded `from = opening_date < performance_start` producing
    // `contributions.state == "unavailable"`). In Doraemon `portfolio_workspace.rs` & `engine_a.rs`,
    // `anchor = policy.opening_date` so the earliest valid `from` is `coverage.performance_start =
    // opening_date + 1 day`; when `/views/portfolio?preset=all&granularity=yearly` already returns
    // `period.start == performance_start`, 0 redundant HTTP requests are sent (`[N2]`).
    if let (Some(perf_start), Some(p_start)) = (
        workspace.performance_start.clone(),
        workspace.period_start.clone(),
    ) && perf_start.len() == 10
        && NaiveDate::parse_from_str(&perf_start, "%Y-%m-%d").is_ok()
    {
        let clamped_from = if workspace.as_of.len() == 10
            && NaiveDate::parse_from_str(&workspace.as_of, "%Y-%m-%d").is_ok()
            && workspace.as_of.as_str() < perf_start.as_str()
        {
            workspace.as_of.clone()
        } else {
            perf_start
        };
        if p_start.as_str() > clamped_from.as_str()
            || (initial_contrib_unavail && p_start.as_str() < clamped_from.as_str())
        {
            let retry_path =
                format!("/personal/v1/portfolio/workspace?from={clamped_from}&granularity=yearly");
            if let Ok((ws2_json, borrowed2)) =
                get_personal_json_with_auto_refresh(explicit_cred_paths, &retry_path, timeout).await
            {
                let contrib_unavail = unwrap_gateway_data(&ws2_json)
                    .get("contributions")
                    .and_then(|c| c.get("state"))
                    .and_then(Value::as_str)
                    == Some("unavailable");
                if !contrib_unavail
                    && let Ok(ws2) = parse_portfolio_workspace_payload(
                        &ws2_json,
                        advisor_profile,
                        borrowed2,
                        store,
                    )
                {
                    workspace = ws2;
                }
            }
        }
    }

    // Determine whether we need a full re-sync from `2021-01-01` (`revision` changed or `force_full`)
    // vs. incremental sync from `last_synced_tx_date`!
    let revision_changed = previous_workspace_revision
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_none_or(|prev| prev != workspace.workspace_revision);
    let do_full_resync = force_full_resync || revision_changed || last_synced_tx_date.is_none();

    let from_date = if do_full_resync {
        "2021-01-01".to_owned()
    } else if let Some(last_dt) = last_synced_tx_date
        && let Ok(parsed_dt) = NaiveDate::parse_from_str(last_dt, "%Y-%m-%d")
    {
        (parsed_dt - TimeDelta::days(7))
            .format("%Y-%m-%d")
            .to_string()
            .max("2021-01-01".to_owned())
    } else {
        "2021-01-01".to_owned()
    };

    // 3. Paginated Transactions (`page=1..=max_pages&page_size=100`)
    let synced_at_ms = workspace.synced_at_ms;
    let mut transactions = Vec::new();
    let mut page = 1u64;
    let mut known_max_pages: Option<u64> = None;
    let mut pages_fetched = 0usize;

    while page <= 200 {
        let tx_path = format!(
            "/personal/v1/portfolio/transactions?from={from_date}&page={page}&page_size=100"
        );
        let (tx_json, _) =
            get_personal_json_with_auto_refresh(explicit_cred_paths, &tx_path, timeout).await?;
        pages_fetched += 1;
        let (page_rows, meta_max) = parse_transactions_page(&tx_json, store, synced_at_ms);
        if let Some(mp) = meta_max {
            known_max_pages = Some(mp.min(200));
        }
        let row_cnt = page_rows.len();
        transactions.extend(page_rows);

        if let Some(mp) = known_max_pages {
            if page >= mp {
                break;
            }
        } else if row_cnt < 100 {
            break;
        }
        if row_cnt == 0 {
            break;
        }
        page += 1;
    }

    // Deduplicate by `tx_uid` preserving chronological order
    let mut seen_uids = BTreeSet::new();
    transactions.retain(|t| seen_uids.insert(t.tx_uid.clone()));
    transactions.sort_by(|a, b| {
        a.trade_date
            .cmp(&b.trade_date)
            .then_with(|| a.tx_uid.cmp(&b.tx_uid))
    });

    // 4. Dividends (`GET /personal/v1/portfolio/dividends`)
    // Track `dividends_fetched_ok` so a transient 5xx/network failure never wipes cached
    // dividends on `full_resync`, whereas a confirmed `200 OK []` or `404` cleanly replaces them.
    let (dividends, dividends_fetched_ok) = match get_personal_json_with_auto_refresh(
        explicit_cred_paths,
        "/personal/v1/portfolio/dividends",
        timeout,
    )
    .await
    {
        Ok((div_json, _)) => (parse_dividends_payload(&div_json, synced_at_ms), true),
        Err(err) if err.status == 404 => (Vec::new(), true),
        Err(err) if err.is_scope_required() || err.is_unauthorized() => return Err(err),
        Err(_) => (Vec::new(), false),
    };

    // 5. Auto-backfill missing `1D` (`Splits` & `Unadjusted`) candles for historical `2021–2025` symbols
    let mut backfilled_symbols = Vec::new();
    if let (Some(st), Some(provider)) = (store, backfill_provider) {
        backfilled_symbols =
            backfill_missing_historical_1d_candles(st, provider, &workspace, &transactions).await;
    }

    Ok(FullPersonalGatewayBundle {
        workspace,
        transactions,
        dividends,
        dividends_fetched_ok,
        full_resync_performed: do_full_resync,
        pages_fetched,
        backfilled_symbols,
    })
}

async fn backfill_missing_historical_1d_candles(
    store: &SqliteMarketStore,
    provider: &dyn MarketDataProvider,
    workspace: &RealPortfolioWorkspaceSnapshotDto,
    transactions: &[RealBrokerTransactionRecord],
) -> Vec<String> {
    let mut earliest_by_ticker: BTreeMap<String, String> = BTreeMap::new();

    for op in &workspace.opening_positions {
        if classify_vn_personal_instrument(&op.symbol) == RealInstrumentKind::CoveredWarrant {
            continue;
        }
        let dt = workspace
            .opening_date
            .clone()
            .unwrap_or_else(|| "2021-01-01".to_owned());
        earliest_by_ticker
            .entry(op.canonical_ticker.clone())
            .and_modify(|e| {
                if dt < *e {
                    *e = dt.clone();
                }
            })
            .or_insert(dt);
    }

    for h in &workspace.holdings {
        if h.instrument_kind == RealInstrumentKind::CoveredWarrant {
            continue;
        }
        earliest_by_ticker
            .entry(h.canonical_ticker.clone())
            .or_insert_with(|| "2024-01-01".to_owned());
    }

    for tx in transactions {
        if tx.instrument_kind == RealInstrumentKind::CoveredWarrant {
            continue;
        }
        earliest_by_ticker
            .entry(tx.canonical_ticker.clone())
            .and_modify(|e| {
                if tx.trade_date < *e {
                    *e = tx.trade_date.clone();
                }
            })
            .or_insert_with(|| tx.trade_date.clone());
    }

    let tail_req_ts_ms = NaiveDate::parse_from_str(workspace.as_of.trim(), "%Y-%m-%d")
        .ok()
        .and_then(|d| (d - TimeDelta::days(7)).and_hms_opt(0, 0, 0))
        .map(|dt| dt.and_utc().timestamp_millis());

    let mut backfilled = Vec::new();
    for (canon_tk, earliest_dt) in earliest_by_ticker {
        let Ok(sym_key) = SymbolKey::parse(&canon_tk) else {
            continue;
        };
        let req_ts_ms = NaiveDate::parse_from_str(&earliest_dt, "%Y-%m-%d")
            .ok()
            .and_then(|d| (d - TimeDelta::days(90)).and_hms_opt(0, 0, 0))
            .map(|dt| dt.and_utc().timestamp_millis())
            .unwrap_or(1_609_459_200_000);

        let mut fetched_any = false;
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            let sk = SeriesKey::new(&sym_key, Interval::D1, adj);
            let existing = store
                .query_bars(&sk, BarQueryMode::Init, 5_000)
                .map(|p| p.bars)
                .unwrap_or_default();
            let needs_backfill = existing.len() < 60
                || existing
                    .first()
                    .is_none_or(|first_bar| first_bar.timestamp > req_ts_ms + 45 * 86_400_000)
                || tail_req_ts_ms.is_some_and(|tail_ms| {
                    existing
                        .last()
                        .is_none_or(|last_bar| last_bar.timestamp < tail_ms)
                });
            if !needs_backfill {
                continue;
            }
            if let Ok(out) = provider.fetch_history(&sk, 1_800, None).await
                && !out.bars.is_empty()
                && store
                    .upsert_bars(&sk, &out.bars, "personal_portfolio_backfill", Some(true))
                    .is_ok()
            {
                fetched_any = true;
            }
        }
        if fetched_any {
            backfilled.push(canon_tk);
        }
    }
    if !backfilled.is_empty() {
        let _ = store.heal_post_dividend_spliced_series();
    }

    backfilled
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn exact_decimal_price_normalization_scales_kvnd_and_preserves_vnd() {
        assert_eq!(
            normalize_personal_price_to_vnd(&json!(66.6)),
            Some(66_600.0)
        );
        assert_eq!(
            normalize_personal_price_to_vnd(&json!("142.35")),
            Some(142_350.0)
        );
        assert_eq!(
            normalize_personal_price_to_vnd(&json!(66_600)),
            Some(66_600.0)
        );
        assert_eq!(
            normalize_personal_price_to_vnd(&json!("25520")),
            Some(25_520.0)
        );
    }

    #[test]
    fn anti_session_shadowing_prefers_yumeko_vault_with_personal_read_over_legacy_sumi_session() {
        let tmp = tempfile::tempdir().unwrap();
        let sumi_vault = tmp.path().join("sumi_doraemi.json");
        let yumeko_vault = tmp.path().join("yumeko_doraemi.json");

        // Legacy Sumi standalone session: fresh, active, BUT missing `personal:read`!
        write_shared_vault_json(
            &sumi_vault,
            DORAEMI_VAULT_AAD,
            &SharedDoraemiCredentials {
                base_url: "http://127.0.0.1:18080".to_owned(),
                access_token: "at_sumi_legacy_no_personal".to_owned(),
                refresh_token: Some("rt_sumi".to_owned()),
                client_id: Some("cid_sumi".to_owned()),
                expires_at: Some("2099-01-01T00:00:00Z".to_owned()),
                scope: Some("market:read sync:rw".to_owned()),
                auth_mode: "oauth_pkce".to_owned(),
                device_id: "mac-sumi".to_owned(),
                updated_at: Some("2026-12-06T00:00:00Z".to_owned()),
                granted_scopes: Vec::new(),
            },
        )
        .unwrap();

        // Shared Yumeko 0-Login session: has `personal:read` in space-delimited `scope`!
        write_shared_vault_json(
            &yumeko_vault,
            DORAEMI_VAULT_AAD,
            &SharedDoraemiCredentials {
                base_url: "http://127.0.0.1:18080".to_owned(),
                access_token: "at_yumeko_0login_personal_ok".to_owned(),
                refresh_token: Some("rt_yumeko".to_owned()),
                client_id: Some("cid_yumeko".to_owned()),
                expires_at: Some("2099-01-01T00:00:00Z".to_owned()),
                scope: Some("market:read portfolio:read personal:read sync:rw".to_owned()),
                auth_mode: "oauth_pkce".to_owned(),
                device_id: "mac-yumeko".to_owned(),
                updated_at: Some("2026-12-05T00:00:00Z".to_owned()),
                granted_scopes: Vec::new(),
            },
        )
        .unwrap();

        let resolved = resolve_shared_doraemi_session_with_paths(
            &sumi_vault,
            &yumeko_vault,
            &[PERSONAL_READ_SCOPE],
        )
        .expect("must borrow Yumeko session with personal:read");
        assert!(resolved.borrowed_from_yumeko);
        assert_eq!(resolved.creds.access_token, "at_yumeko_0login_personal_ok");

        let scope_st = inspect_personal_scope_status_with_paths(&sumi_vault, &yumeko_vault);
        assert!(scope_st.has_personal_read);
        assert!(scope_st.borrowed_from_yumeko);
        assert!(!scope_st.upgrade_required);
    }

    #[tokio::test]
    async fn readonly_gateway_syncs_paginated_2021_2026_history_and_classifies_cw_etf_migrated_equities()
     {
        let tmp = tempfile::tempdir().unwrap();
        let sumi_vault = tmp.path().join("sumi_doraemi.json");
        let yumeko_vault = tmp.path().join("yumeko_doraemi.json");
        let mkt_db = tmp.path().join("sumi_market.db");
        let store = SqliteMarketStore::open(&mkt_db).unwrap();

        // Seed pre-migration UPCOM:LPB (2020) and post-migration HOSE:LPB (2021+) to verify stitching!
        let upcom_lpb = SymbolKey::new("UPCOM", "LPB").unwrap();
        let hose_lpb = SymbolKey::new("HOSE", "LPB").unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&upcom_lpb, Interval::D1, Adjustment::Splits),
                &[OhlcvBar::new(
                    1_590_969_600_000,
                    8_000.0,
                    8_200.0,
                    7_900.0,
                    8_100.0,
                    500_000.0,
                )],
                "seed",
                Some(true),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&hose_lpb, Interval::D1, Adjustment::Splits),
                &[
                    OhlcvBar::new(
                        1_621_468_800_000,
                        21_000.0,
                        22_000.0,
                        20_800.0,
                        21_500.0,
                        2_000_000.0,
                    ),
                    OhlcvBar::new(
                        1_621_555_200_000,
                        21_500.0,
                        22_500.0,
                        21_200.0,
                        22_100.0,
                        2_100_000.0,
                    ),
                ],
                "seed",
                Some(true),
            )
            .unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        write_shared_vault_json(
            &yumeko_vault,
            DORAEMI_VAULT_AAD,
            &SharedDoraemiCredentials {
                base_url: base_url.clone(),
                access_token: "at_mock_personal_ro".to_owned(),
                refresh_token: Some("rt_mock".to_owned()),
                client_id: Some("cid_mock".to_owned()),
                expires_at: Some("2099-01-01T00:00:00Z".to_owned()),
                scope: Some("portfolio:read personal:read sync:rw".to_owned()),
                auth_mode: "oauth_pkce".to_owned(),
                device_id: "mac-test".to_owned(),
                updated_at: Some("2026-12-06T00:00:00Z".to_owned()),
                granted_scopes: Vec::new(),
            },
        )
        .unwrap();

        let server = tokio::spawn(async move {
            for _ in 0..5 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                assert!(
                    first_line.starts_with("GET "),
                    "Strictly 0 mutating methods allowed! Got: {first_line}"
                );
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                let body_json = if path.starts_with("/personal/v1/profile/advisor") {
                    json!({
                        "ok": true,
                        "state": "ready",
                        "profile": {
                            "risk_profile": "balanced",
                            "investment_goal": "growth",
                            "time_horizon": "medium_term",
                            "nav_vnd": 1_200_000_000.0,
                            "max_symbol_allocation_pct": 20.0,
                            "min_cash_buffer_pct": 15.0,
                            "staged_order_fraction": 0.3333,
                            "averaging_down_policy": "disabled"
                        }
                    })
                } else if path.starts_with("/personal/v1/views/portfolio")
                    || path.starts_with("/personal/v1/portfolio/workspace")
                {
                    json!({
                        "ok": true,
                        "data": {
                            "schema_version": "portfolio_workspace_v1",
                            "revision": "sha256_rev_2026_12_06",
                            "period": {
                                "start": "2021-01-01",
                                "end": "2026-12-06"
                            },
                            "overview": {
                                "as_of": "2026-12-06",
                                "nav": 1_250_000_000.0,
                                "cash": 350_000_000.0,
                                "market_value": 900_000_000.0,
                                "holdings": [
                                    {
                                        "symbol": "FPT",
                                        "state": "complete",
                                        "quantity": 5000.0,
                                        "basis": 650_000_000.0,
                                        "price": 140_000.0,
                                        "market_value": 700_000_000.0,
                                        "unrealized_pnl": 50_000_000.0,
                                        "realized_pnl": 85_000_000.0,
                                        "nav_weight_pct": 56.0
                                    }
                                ]
                            },
                            "policy": {
                                "opening_date": "2021-01-01",
                                "opening_cash": "500000000",
                                "opening_positions": {
                                    "HPG": { "quantity": "2000", "basis": "82000000" }
                                }
                            },
                            "annual": [
                                { "year": 2021, "state": "complete", "external_flow": 0.0, "pnl": { "state": "complete", "value": 180_000_000.0 } },
                                { "year": 2026, "state": "partial", "external_flow": 0.0, "pnl": { "state": "complete", "value": 95_000_000.0 } }
                            ],
                            "contributions": {
                                "rows": [
                                    { "symbol": "HPG", "pnl": { "state": "complete", "value": 42_000_000.0 }, "realized_pnl": 42_000_000.0 }
                                ]
                            }
                        }
                    })
                } else if path.contains("page=1") {
                    json!({
                        "ok": true,
                        "meta": { "max_pages": 2 },
                        "data": {
                            "amount_semantics": "included_in_trade_settlement",
                            "items": [
                                { "id": 101, "date": "2021-05-20", "order_type": "BUY", "symbol": "HPG", "volume": 1000, "price": 66.6, "amount": 66_699_900.0, "fee": 99_900.0, "pit": 0.0 },
                                { "id": 102, "date": "2022-03-10", "order_type": "BUY", "symbol": "CFPT2201", "volume": 5000, "price": 2.45, "amount": 12_268_375.0, "fee": 18_375.0, "pit": 0.0 }
                            ]
                        }
                    })
                } else if path.contains("page=2") {
                    json!({
                        "ok": true,
                        "meta": { "max_pages": 2 },
                        "data": {
                            "amount_semantics": "included_in_trade_settlement",
                            "items": [
                                { "id": 103, "date": "2023-08-15", "order_type": "BUY", "symbol": "E1VFVN30", "volume": 2000, "price": 21500, "amount": 43_064_500.0, "fee": 64_500.0, "pit": 0.0 },
                                { "id": 104, "date": "2024-04-12", "order_type": "BUY", "symbol": "LPB", "volume": 3000, "price": 18500, "amount": 55_583_250.0, "fee": 83_250.0, "pit": 0.0 }
                            ]
                        }
                    })
                } else {
                    json!({
                        "ok": true,
                        "data": [
                            { "id": 1, "symbol": "HPG", "date": "2021-06-01", "stock": 1050, "cash": 1_500_000.0 }
                        ]
                    })
                };
                let body_str = body_json.to_string();
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body_str.len(),
                    body_str
                );
                let _ = sock.write_all(http_resp.as_bytes()).await;
            }
        });

        let bundle = sync_personal_portfolio_from_doraemi(
            Some((&sumi_vault, &yumeko_vault)),
            None,
            None,
            false,
            Some(&store),
            None,
        )
        .await
        .unwrap();

        server.await.unwrap();

        assert_eq!(bundle.pages_fetched, 2);
        assert_eq!(bundle.transactions.len(), 4);
        assert_eq!(bundle.workspace.workspace_revision, "sha256_rev_2026_12_06");
        assert!(bundle.workspace.borrowed_from_yumeko);
        assert_eq!(bundle.workspace.nav_vnd, 1_250_000_000.0);
        assert_eq!(bundle.workspace.opening_positions.len(), 1);
        assert_eq!(bundle.workspace.annual_table.len(), 2);
        assert_eq!(bundle.dividends.len(), 1);

        // Verify kVND -> VND scaling & instrument classification & migration stitching
        let hpg_tx = bundle
            .transactions
            .iter()
            .find(|t| t.symbol == "HPG")
            .unwrap();
        assert_eq!(hpg_tx.price_vnd, 66_600.0);
        assert_eq!(
            hpg_tx.gross_amount_vnd, 66_600_000.0,
            "gross_amount_vnd must equal price * qty without baking settlement fee a 2nd time!"
        );
        assert_eq!(hpg_tx.instrument_kind, RealInstrumentKind::Equity);

        let cw_tx = bundle
            .transactions
            .iter()
            .find(|t| t.symbol == "CFPT2201")
            .unwrap();
        assert_eq!(cw_tx.gross_amount_vnd, 12_250_000.0);
        assert_eq!(cw_tx.instrument_kind, RealInstrumentKind::CoveredWarrant);

        let etf_tx = bundle
            .transactions
            .iter()
            .find(|t| t.symbol == "E1VFVN30")
            .unwrap();
        assert_eq!(etf_tx.gross_amount_vnd, 43_000_000.0);
        assert_eq!(etf_tx.instrument_kind, RealInstrumentKind::Etf);

        let lpb_tx = bundle
            .transactions
            .iter()
            .find(|t| t.symbol == "LPB")
            .unwrap();
        assert_eq!(lpb_tx.canonical_ticker, "HOSE:LPB");
        assert_eq!(lpb_tx.gross_amount_vnd, 55_500_000.0);
        assert_eq!(bundle.workspace.period_start.as_deref(), Some("2021-01-01"));
        let raw_hose_bars = store
            .query_bars(
                &SeriesKey::new(&hose_lpb, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                100,
            )
            .unwrap();
        assert_eq!(
            raw_hose_bars.bars.len(),
            2,
            "resolve_and_stitch_migrated_vn_symbol must NOT mutate SQLite during read/parse!"
        );
        let stitched = query_stitched_d1_bars_readonly(&store, &hose_lpb, Adjustment::Splits, 100);
        assert_eq!(
            stitched.len(),
            3,
            "Pre-migration UPCOM:LPB bar must be stitched in memory into canonical HOSE:LPB!"
        );
    }

    #[test]
    fn annual_table_preserves_engine_a_percentage_points_without_100x_scaling() {
        let payload = json!({
            "ok": true,
            "data": {
                "schema_version": "portfolio_workspace_v1",
                "revision": "rev_pct_regression",
                "overview": {
                    "as_of": "2026-12-06",
                    "nav": 1_035_000_000.0,
                    "cash": 400_000_000.0,
                    "market_value": 635_000_000.0,
                    "holdings": []
                },
                "annual": [
                    {
                        "year": 2023,
                        "state": "complete",
                        "external_flow": 0.0,
                        "pnl": { "state": "complete", "value": 35_000_000.0 },
                        "twr": { "state": "complete", "value": 3.5 },
                        "mwr": { "state": "complete", "value": -1.8 },
                        "benchmark": { "state": "complete", "value": -2.1 },
                        "excess_pp": { "state": "complete", "value": 5.6 }
                    }
                ]
            }
        });
        let ws = parse_portfolio_workspace_payload(
            &payload,
            AdvisorProfileSyncDto::default(),
            true,
            None,
        )
        .unwrap();
        assert_eq!(ws.annual_table.len(), 1);
        let row = &ws.annual_table[0];
        assert_eq!(row.twr_pct, Some(3.5));
        assert_eq!(row.mwr_pct, Some(-1.8));
        assert_eq!(row.benchmark_pct, Some(-2.1));
        assert_eq!(row.excess_pp, Some(5.6));
    }

    #[test]
    fn b1_settlement_amount_semantics_never_double_deducts_fee_or_pit_across_equity_etf_and_cw() {
        // Doraemon `included_in_trade_settlement` wire payload:
        // BUY:  amount = gross + fee
        // SELL: amount = gross - fee - pit
        let raw = json!({
            "ok": true,
            "meta": { "max_pages": 1 },
            "data": {
                "amount_semantics": "included_in_trade_settlement",
                "items": [
                    // 1. Equity FPT (price > 0)
                    { "id": 1, "date": "2024-03-01", "order_type": "BUY",  "symbol": "FPT",      "volume": 1000, "price": 100.0, "amount": 100_150_000.0, "fee": 150_000.0, "pit": 0.0 },
                    { "id": 2, "date": "2024-04-01", "order_type": "SELL", "symbol": "FPT",      "volume": 1000, "price": 110.0, "amount": 109_725_000.0, "fee": 165_000.0, "pit": 110_000.0 },
                    // 2. ETF E1VFVN30 (price == 0 fallback -> reverse-derived from settlement amount)
                    { "id": 3, "date": "2024-05-01", "order_type": "BUY",  "symbol": "E1VFVN30", "volume": 2000, "price": 0,     "amount": 40_060_000.0,  "fee": 60_000.0,  "pit": 0.0 },
                    { "id": 4, "date": "2024-06-01", "order_type": "SELL", "symbol": "E1VFVN30", "volume": 2000, "price": 0,     "amount": 43_890_000.0,  "fee": 66_000.0,  "pit": 44_000.0 },
                    // 3. Covered Warrant CFPT2401
                    { "id": 5, "date": "2024-07-01", "order_type": "BUY",  "symbol": "CFPT2401", "volume": 5000, "price": 2.0,   "amount": 10_015_000.0,  "fee": 15_000.0,  "pit": 0.0 },
                    { "id": 6, "date": "2024-07-15", "order_type": "SELL", "symbol": "CFPT2401", "volume": 5000, "price": 2.6,   "amount": 12_967_500.0,  "fee": 19_500.0,  "pit": 13_000.0 }
                ]
            }
        });
        let (rows, _) = parse_transactions_page(&raw, None, 1_700_000_000_000);
        assert_eq!(rows.len(), 6);

        assert_eq!(rows[0].gross_amount_vnd, 100_000_000.0);
        assert_eq!(rows[1].gross_amount_vnd, 110_000_000.0);
        assert_eq!(rows[2].gross_amount_vnd, 40_000_000.0);
        assert_eq!(rows[2].price_vnd, 20_000.0);
        assert_eq!(rows[3].gross_amount_vnd, 44_000_000.0);
        assert_eq!(rows[3].price_vnd, 22_000.0);
        assert_eq!(rows[4].gross_amount_vnd, 10_000_000.0);
        assert_eq!(rows[5].gross_amount_vnd, 13_000_000.0);

        // Verify downstream Forensics P&L deducts fee + PIT strictly 1x (never 2x!)
        let f_txs: Vec<sumi_core::forensics::ForensicTransactionInput> = rows
            .iter()
            .map(|t| sumi_core::forensics::ForensicTransactionInput {
                tx_uid: t.tx_uid.clone(),
                trade_date: t.trade_date.clone(),
                symbol: t.symbol.clone(),
                canonical_ticker: t.canonical_ticker.clone(),
                instrument_kind: match t.instrument_kind {
                    RealInstrumentKind::Equity => {
                        sumi_core::forensics::ForensicInstrumentKind::Equity
                    }
                    RealInstrumentKind::Etf => sumi_core::forensics::ForensicInstrumentKind::Etf,
                    RealInstrumentKind::CoveredWarrant => {
                        sumi_core::forensics::ForensicInstrumentKind::CoveredWarrant
                    }
                },
                order_side: t.order_side.clone(),
                quantity: t.quantity,
                price_vnd: t.price_vnd,
                gross_amount_vnd: t.gross_amount_vnd,
                fee_vnd: t.fee_vnd,
                tax_pit_vnd: t.tax_pit_vnd,
            })
            .collect();

        let rep = sumi_core::forensics::run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &f_txs,
            &[],
            &[],
            &[],
            &BTreeMap::new(),
            &sumi_core::forensics::ForensicAdvisorPolicy::default(),
        );
        let fpt_camp = rep.campaigns.iter().find(|c| c.symbol == "FPT").unwrap();
        // Gross +10,000,000 - (150,000 + 165,000 + 110,000 = 425,000) = +9,575,000
        assert!((fpt_camp.realized_net_pnl_vnd - 9_575_000.0).abs() < 1.0);

        let etf_camp = rep
            .campaigns
            .iter()
            .find(|c| c.symbol == "E1VFVN30")
            .unwrap();
        // Gross +4,000,000 - (60,000 + 66,000 + 44,000 = 170,000) = +3,830,000
        assert!((etf_camp.realized_net_pnl_vnd - 3_830_000.0).abs() < 1.0);

        // CW: Gross +3,000,000 - (15,000 + 19,500 + 13,000 = 47,500) = +2,952,500
        assert!((rep.fingerprint.cw_realized_pnl_vnd - 2_952_500.0).abs() < 1.0);
    }

    #[tokio::test]
    async fn b2_views_portfolio_404_fallback_re_queries_from_policy_opening_date_never_pre_opening()
    {
        let tmp = tempfile::tempdir().unwrap();
        let sumi_vault = tmp.path().join("sumi_doraemi.json");
        let yumeko_vault = tmp.path().join("yumeko_doraemi.json");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        write_shared_vault_json(
            &yumeko_vault,
            DORAEMI_VAULT_AAD,
            &SharedDoraemiCredentials {
                base_url,
                access_token: "at_b2_test".to_owned(),
                refresh_token: None,
                client_id: Some("cid".to_owned()),
                expires_at: Some("2099-01-01T00:00:00Z".to_owned()),
                scope: Some("personal:read".to_owned()),
                auth_mode: "oauth_pkce".to_owned(),
                device_id: "mac".to_owned(),
                updated_at: None,
                granted_scopes: Vec::new(),
            },
        )
        .unwrap();

        let server = tokio::spawn(async move {
            let mut seen_paths = Vec::new();
            for _ in 0..6 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let path = first_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_owned();
                seen_paths.push(path.clone());

                let (status_line, body_json) = if path.starts_with("/personal/v1/profile/advisor") {
                    ("200 OK", json!({ "ok": true, "state": "missing" }))
                } else if path.starts_with("/personal/v1/views/portfolio") {
                    (
                        "404 Not Found",
                        json!({ "ok": false, "error": { "code": "NOT_FOUND", "message": "legacy mock" } }),
                    )
                } else if path.starts_with("/personal/v1/portfolio/workspace?from=2021-05-10") {
                    // Authentic Doraemon `engine_a.rs:2268`: `anchor = policy.opening_date`, so `from <= opening_date`
                    // looks up `2021-05-09 == None` and returns `contributions.state = "unavailable"`!
                    (
                        "200 OK",
                        json!({
                            "ok": true,
                            "data": {
                                "revision": "rev_unavail_2021_05_10",
                                "coverage": { "performance_start": "2021-05-11", "today": "2026-12-06" },
                                "period": { "start": "2021-05-10", "end": "2026-12-06" },
                                "overview": { "as_of": "2026-12-06", "nav": 800_000_000.0, "cash": 800_000_000.0, "market_value": 0.0, "holdings": [] },
                                "policy": { "opening_date": "2021-05-10", "opening_cash": "500000000", "opening_positions": {} },
                                "contributions": {
                                    "state": "unavailable",
                                    "rows": []
                                }
                            }
                        }),
                    )
                } else if path.starts_with("/personal/v1/portfolio/workspace?from=2021-05-11") {
                    (
                        "200 OK",
                        json!({
                            "ok": true,
                            "data": {
                                "revision": "rev_full_2021",
                                "coverage": { "performance_start": "2021-05-11", "today": "2026-12-06" },
                                "period": { "start": "2021-05-11", "end": "2026-12-06" },
                                "overview": { "as_of": "2026-12-06", "nav": 800_000_000.0, "cash": 800_000_000.0, "market_value": 0.0, "holdings": [] },
                                "policy": { "opening_date": "2021-05-10", "opening_cash": "500000000", "opening_positions": {} },
                                "contributions": {
                                    "state": "complete",
                                    "rows": [
                                        { "symbol": "VNM", "realized_pnl": 48_000_000.0, "cash_dividends": 3_000_000.0, "broker_costs": -250_000.0 }
                                    ]
                                }
                            }
                        }),
                    )
                } else if path.starts_with("/personal/v1/portfolio/workspace") {
                    // Simulated Doraemi YTD clamping bug when `from` is omitted
                    (
                        "200 OK",
                        json!({
                            "ok": true,
                            "data": {
                                "revision": "rev_ytd_clamped",
                                "coverage": { "performance_start": "2021-05-11", "today": "2026-12-06" },
                                "period": { "start": "2026-01-01", "end": "2026-12-06" },
                                "overview": { "as_of": "2026-12-06", "nav": 800_000_000.0, "cash": 800_000_000.0, "market_value": 0.0, "holdings": [] },
                                "policy": { "opening_date": "2021-05-10", "opening_cash": "500000000", "opening_positions": {} },
                                "contributions": {
                                    "state": "complete",
                                    "rows": [
                                        { "symbol": "VNM", "realized_pnl": 0.0, "cash_dividends": 3_000_000.0, "broker_costs": 0.0 }
                                    ]
                                }
                            }
                        }),
                    )
                } else if path.starts_with("/personal/v1/portfolio/transactions") {
                    (
                        "200 OK",
                        json!({ "ok": true, "meta": { "max_pages": 1 }, "data": { "items": [] } }),
                    )
                } else {
                    ("200 OK", json!({ "ok": true, "data": [] }))
                };

                let body_str = body_json.to_string();
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                    body_str.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
            seen_paths
        });

        let bundle = sync_personal_portfolio_from_doraemi(
            Some((&sumi_vault, &yumeko_vault)),
            None,
            None,
            false,
            None,
            None,
        )
        .await
        .unwrap();
        let seen_paths = server.await.unwrap();

        assert!(
            seen_paths
                .iter()
                .any(|p| p == "/personal/v1/views/portfolio?preset=all&granularity=yearly"),
            "Must try /personal/v1/views/portfolio?preset=all&granularity=yearly first!"
        );
        assert!(
            !seen_paths.iter().any(|p| p.contains("workspace?from=1990")
                || p.contains("workspace?from=2020")
                || p.contains("workspace?from=2021-05-10")),
            "FORBIDDEN TRAP: Must NEVER pass pre-opening dates (1990/2020) OR anchor opening_date (2021-05-10) to /portfolio/workspace! Paths: {seen_paths:?}"
        );
        assert!(
            seen_paths
                .iter()
                .any(|p| p == "/personal/v1/portfolio/workspace?from=2021-05-11&granularity=yearly"),
            "Must re-query workspace with exact coverage.performance_start (2021-05-11)! Paths: {seen_paths:?}"
        );
        assert_eq!(
            bundle.workspace.performance_start.as_deref(),
            Some("2021-05-11")
        );
        assert_eq!(bundle.workspace.period_start.as_deref(), Some("2021-05-11"));
        assert_eq!(
            bundle.workspace.contributions[0].realized_pnl_vnd,
            Some(48_000_000.0)
        );
    }

    #[tokio::test]
    async fn n2_views_portfolio_200_at_performance_start_fires_zero_extra_workspace_http_requests()
    {
        let tmp = tempfile::tempdir().unwrap();
        let sumi_vault = tmp.path().join("sumi_doraemi.json");
        let yumeko_vault = tmp.path().join("yumeko_doraemi.json");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        write_shared_vault_json(
            &yumeko_vault,
            DORAEMI_VAULT_AAD,
            &SharedDoraemiCredentials {
                base_url,
                access_token: "at_n2_zero_extra".to_owned(),
                refresh_token: None,
                client_id: Some("cid".to_owned()),
                expires_at: Some("2099-01-01T00:00:00Z".to_owned()),
                scope: Some("personal:read".to_owned()),
                auth_mode: "oauth_pkce".to_owned(),
                device_id: "mac".to_owned(),
                updated_at: None,
                granted_scopes: Vec::new(),
            },
        )
        .unwrap();

        let server = tokio::spawn(async move {
            let mut seen_paths = Vec::new();
            // Exactly 4 requests expected: advisor + views/portfolio + transactions + dividends (`0` extra workspace call!)
            for _ in 0..4 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_owned();
                seen_paths.push(path.clone());

                let body_json = if path.starts_with("/personal/v1/profile/advisor") {
                    json!({ "ok": true, "state": "missing" })
                } else if path.starts_with("/personal/v1/views/portfolio") {
                    // `opening_date = 2021-05-10`, `period.start = 2021-05-11` (`opening_date + 1 day`),
                    // intentionally omitting `coverage.performance_start` to also prove fallback derivation!
                    json!({
                        "ok": true,
                        "data": {
                            "workspace": {
                                "revision": "rev_views_all_ok",
                                "period": { "start": "2021-05-11", "end": "2026-12-06" },
                                "overview": { "as_of": "2026-12-06", "nav": 800_000_000.0, "cash": 800_000_000.0, "market_value": 0.0, "holdings": [] },
                                "policy": { "opening_date": "2021-05-10", "opening_cash": "500000000", "opening_positions": {} },
                                "contributions": {
                                    "state": "complete",
                                    "rows": [
                                        { "symbol": "FPT", "realized_pnl": 65_000_000.0 }
                                    ]
                                }
                            }
                        }
                    })
                } else if path.starts_with("/personal/v1/portfolio/transactions") {
                    json!({ "ok": true, "meta": { "max_pages": 1 }, "data": { "items": [] } })
                } else {
                    json!({ "ok": true, "data": [] })
                };
                let body_str = body_json.to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                    body_str.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
            seen_paths
        });

        let bundle = sync_personal_portfolio_from_doraemi(
            Some((&sumi_vault, &yumeko_vault)),
            None,
            None,
            false,
            None,
            None,
        )
        .await
        .unwrap();
        let seen_paths = server.await.unwrap();
        assert!(
            !seen_paths
                .iter()
                .any(|p| p.contains("/personal/v1/portfolio/workspace")),
            "Must NOT fire redundant /portfolio/workspace HTTP request when /views/portfolio returns period.start == performance_start! Seen: {seen_paths:?}"
        );
        assert_eq!(
            bundle.workspace.performance_start.as_deref(),
            Some("2021-05-11")
        );
        assert_eq!(
            bundle.workspace.contributions[0].realized_pnl_vnd,
            Some(65_000_000.0)
        );
    }

    #[tokio::test]
    async fn n2_views_portfolio_at_opening_date_with_unavailable_contributions_recovers_via_performance_start()
     {
        let tmp = tempfile::tempdir().unwrap();
        let sumi_vault = tmp.path().join("sumi_doraemi.json");
        let yumeko_vault = tmp.path().join("yumeko_doraemi.json");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        write_shared_vault_json(
            &yumeko_vault,
            DORAEMI_VAULT_AAD,
            &SharedDoraemiCredentials {
                base_url,
                access_token: "at_n2_opening_unavail".to_owned(),
                refresh_token: None,
                client_id: Some("cid".to_owned()),
                expires_at: Some("2099-01-01T00:00:00Z".to_owned()),
                scope: Some("personal:read".to_owned()),
                auth_mode: "oauth_pkce".to_owned(),
                device_id: "mac".to_owned(),
                updated_at: None,
                granted_scopes: Vec::new(),
            },
        )
        .unwrap();

        let server = tokio::spawn(async move {
            let mut seen_paths = Vec::new();
            for _ in 0..5 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_owned();
                seen_paths.push(path.clone());

                let body_json = if path.starts_with("/personal/v1/profile/advisor") {
                    json!({ "ok": true, "state": "missing" })
                } else if path.starts_with("/personal/v1/views/portfolio") {
                    // Older Doraemi forwarding `from = opening_date` (`2021-05-10 < performance_start 2021-05-11`)
                    // causing Doraemon `engine_a.rs:2268` to return `contributions.state = "unavailable"`!
                    json!({
                        "ok": true,
                        "data": {
                            "workspace": {
                                "revision": "rev_opening_unavail",
                                "coverage": { "performance_start": "2021-05-11", "today": "2026-12-06" },
                                "period": { "start": "2021-05-10", "end": "2026-12-06" },
                                "overview": { "as_of": "2026-12-06", "nav": 800_000_000.0, "cash": 800_000_000.0, "market_value": 0.0, "holdings": [] },
                                "policy": { "opening_date": "2021-05-10", "opening_cash": "500000000", "opening_positions": {} },
                                "contributions": { "state": "unavailable", "rows": [] }
                            }
                        }
                    })
                } else if path.starts_with("/personal/v1/portfolio/workspace?from=2021-05-11") {
                    json!({
                        "ok": true,
                        "data": {
                            "revision": "rev_perf_start_ok",
                            "coverage": { "performance_start": "2021-05-11", "today": "2026-12-06" },
                            "period": { "start": "2021-05-11", "end": "2026-12-06" },
                            "overview": { "as_of": "2026-12-06", "nav": 800_000_000.0, "cash": 800_000_000.0, "market_value": 0.0, "holdings": [] },
                            "policy": { "opening_date": "2021-05-10", "opening_cash": "500000000", "opening_positions": {} },
                            "contributions": {
                                "state": "complete",
                                "rows": [{ "symbol": "HPG", "realized_pnl": 33_000_000.0 }]
                            }
                        }
                    })
                } else if path.starts_with("/personal/v1/portfolio/transactions") {
                    json!({ "ok": true, "meta": { "max_pages": 1 }, "data": { "items": [] } })
                } else {
                    json!({ "ok": true, "data": [] })
                };
                let body_str = body_json.to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                    body_str.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
            seen_paths
        });

        let bundle = sync_personal_portfolio_from_doraemi(
            Some((&sumi_vault, &yumeko_vault)),
            None,
            None,
            false,
            None,
            None,
        )
        .await
        .unwrap();
        let seen_paths = server.await.unwrap();
        assert!(
            seen_paths
                .iter()
                .any(|p| p == "/personal/v1/portfolio/workspace?from=2021-05-11&granularity=yearly"),
            "Must recover unavailable opening_date contributions via ?from=2021-05-11! Seen: {seen_paths:?}"
        );
        assert_eq!(bundle.workspace.period_start.as_deref(), Some("2021-05-11"));
        assert_eq!(
            bundle.workspace.contributions[0].realized_pnl_vnd,
            Some(33_000_000.0)
        );
    }

    #[test]
    fn b5_migrated_bsr_prefers_newest_hose_timestamp_over_longer_upcom_and_scales_splits_readonly()
    {
        let tmp = tempfile::tempdir().unwrap();
        let mkt_db = tmp.path().join("sumi_market.db");
        {
            let store = SqliteMarketStore::open(&mkt_db).unwrap();
            let upcom_bsr = SymbolKey::new("UPCOM", "BSR").unwrap();
            let hose_bsr = SymbolKey::new("HOSE", "BSR").unwrap();

            // UPCOM:BSR has MORE bars (120 older bars ending day 119) at pre-split 44,000 Splits / 44,000 Unadjusted
            let base_ms = 1_700_000_000_000_i64;
            let upcom_bars: Vec<OhlcvBar> = (0..120)
                .map(|i| {
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        43_500.0,
                        44_500.0,
                        43_200.0,
                        44_000.0,
                        5_000_000.0,
                    )
                })
                .collect();
            store
                .upsert_bars(
                    &SeriesKey::new(&upcom_bsr, Interval::D1, Adjustment::Splits),
                    &upcom_bars,
                    "seed",
                    Some(true),
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&upcom_bsr, Interval::D1, Adjustment::Unadjusted),
                    &upcom_bars,
                    "seed",
                    Some(true),
                )
                .unwrap();

            // HOSE:BSR has FEWER bars (40 newer bars starting day 125) and underwent a 2:1 post-migration split
            // (`Close_splits = 22,000`, `Close_unadjusted = 44,000` -> `k_canon = 0.5` while `k_legacy = 1.0`)
            let hose_splits: Vec<OhlcvBar> = (125..165)
                .map(|i| {
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        21_800.0,
                        22_400.0,
                        21_600.0,
                        22_000.0,
                        8_000_000.0,
                    )
                })
                .collect();
            let hose_unadj: Vec<OhlcvBar> = (125..165)
                .map(|i| {
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        43_600.0,
                        44_800.0,
                        43_200.0,
                        44_000.0,
                        4_000_000.0,
                    )
                })
                .collect();
            store
                .upsert_bars(
                    &SeriesKey::new(&hose_bsr, Interval::D1, Adjustment::Splits),
                    &hose_splits,
                    "seed",
                    Some(true),
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&hose_bsr, Interval::D1, Adjustment::Unadjusted),
                    &hose_unadj,
                    "seed",
                    Some(true),
                )
                .unwrap();
        }

        let sha_before = crate::paths::sha256_file_hex(&mkt_db).unwrap();
        let ro_store = SqliteMarketStore::open_readonly(&mkt_db).unwrap();

        let resolved = resolve_and_stitch_migrated_vn_symbol("BSR", Some(&ro_store));
        assert_eq!(
            resolved.ticker(),
            "HOSE:BSR",
            "BSR must resolve to HOSE:BSR (newest bar timestamp), NOT UPCOM:BSR (more legacy bars)!"
        );

        let stitched_splits =
            query_stitched_d1_bars_readonly(&ro_store, &resolved, Adjustment::Splits, 500);
        assert_eq!(stitched_splits.len(), 160);
        // Legacy UPCOM Splits close (44,000) must be scaled by k_canon/k_legacy = 0.5 -> 22,000 (0 fake price jump!)
        assert!(
            (stitched_splits[119].close - 22_000.0).abs() < 1.0,
            "Pre-migration UPCOM Splits bar must be boundary-scaled to 22,000, got {}",
            stitched_splits[119].close
        );
        assert!((stitched_splits[120].close - 22_000.0).abs() < 1.0);

        let sha_after = crate::paths::sha256_file_hex(&mkt_db).unwrap();
        assert_eq!(
            sha_before, sha_after,
            "Read-only migration resolution & stitching must write 0 bytes to sumi_market.db!"
        );
    }

    #[test]
    fn b1_sub_1000_vnd_cw_never_inflates_1000x_and_transfer_or_null_semantics_follow_doraemon() {
        let raw = json!({
            "ok": true,
            "meta": { "max_pages": 1 },
            "data": {
                "amount_semantics": "included_in_trade_settlement",
                "items": [
                    // 1. Sub-1,000 VND Covered Warrant (`450 VND` per CW, Doraemon sends price in VND!)
                    {
                        "id": 901,
                        "date": "2025-02-10",
                        "order_type": "BUY",
                        "symbol": "CHPG2408",
                        "volume": 10000,
                        "price": 450,
                        "amount": 4_506_750.0,
                        "fee": 6_750.0,
                        "pit": 0.0,
                        "amount_semantics": null
                    },
                    {
                        "id": 902,
                        "date": "2025-02-20",
                        "order_type": "SELL",
                        "symbol": "CHPG2408",
                        "volume": 10000,
                        "price": 620,
                        "amount": 6_184_500.0,
                        "fee": 9_300.0,
                        "pit": 6_200.0,
                        "amount_semantics": ""
                    },
                    // 2. Price == 0 fallback on TRANSFER_IN (`khác -> amount` per Doraemon `transactions_dividends.rs:177`)
                    {
                        "id": 903,
                        "date": "2025-03-01",
                        "order_type": "TRANSFER_IN",
                        "symbol": "FPT",
                        "volume": 1000,
                        "price": 0,
                        "amount": 120_000_000.0,
                        "fee": 50_000.0,
                        "pit": 0.0,
                        "amount_semantics": null
                    },
                    // 3. Price == 0 fallback on BUY with row-level `""` amount_semantics still defaults to settlement reversal
                    {
                        "id": 904,
                        "date": "2025-03-05",
                        "order_type": "BUY",
                        "symbol": "SSI",
                        "volume": 1000,
                        "price": 0,
                        "amount": 25_037_500.0,
                        "fee": 37_500.0,
                        "pit": 0.0,
                        "amount_semantics": ""
                    }
                ]
            }
        });
        let (rows, _) = parse_transactions_page(&raw, None, 1_750_000_000_000);
        assert_eq!(rows.len(), 4);
        // CW 450 VND * 10,000 = 4,500,000 VND (NOT 4,500,000,000!)
        assert_eq!(rows[0].price_vnd, 450.0);
        assert_eq!(rows[0].gross_amount_vnd, 4_500_000.0);
        assert_eq!(rows[1].price_vnd, 620.0);
        assert_eq!(rows[1].gross_amount_vnd, 6_200_000.0);
        // TRANSFER_IN with price == 0 preserves `amount` (`120_000_000.0`)
        assert_eq!(rows[2].gross_amount_vnd, 120_000_000.0);
        // BUY with price == 0 and `""` amount_semantics reverses settlement fee cleanly
        assert_eq!(rows[3].gross_amount_vnd, 25_000_000.0);
    }

    #[test]
    fn l1_doraemi_prescaled_1000x_cw_450_vnd_and_doraemon_legacy_or_net_settlement_semantics() {
        let raw = json!({
            "ok": true,
            "meta": { "max_pages": 1 },
            "data": {
                "amount_semantics": "legacy_settlement",
                "items": [
                    // 1. Doraemi `drawer_stats.rs:68-74` pre-scaled CW `450đ` (`price = 450000`, `amount = 450 * 10000 + fee`)
                    {
                        "id": 1901,
                        "date": "2025-04-10",
                        "order_type": "BUY",
                        "symbol": "CFPT2502",
                        "volume": 10000,
                        "price": 450000,
                        "amount": 4_506_750.0,
                        "fee": 6_750.0,
                        "pit": 0.0,
                        "amount_semantics": "net_settlement"
                    },
                    // 2. Doraemi pre-scaled CW `620đ` SELL under `legacy_settlement`
                    {
                        "id": 1902,
                        "date": "2025-04-18",
                        "order_type": "SELL",
                        "symbol": "CFPT2502",
                        "volume": 10000,
                        "price": 620000,
                        "amount": 6_184_500.0,
                        "fee": 9_300.0,
                        "pit": 6_200.0,
                        "amount_semantics": "legacy_settlement"
                    },
                    // 3. Price == 0 BUY under `legacy_settlement` reverses settlement fee (`25,037,500 - 37,500 = 25,000,000`)
                    {
                        "id": 1903,
                        "date": "2025-04-20",
                        "order_type": "BUY",
                        "symbol": "SSI",
                        "volume": 1000,
                        "price": 0,
                        "amount": 25_037_500.0,
                        "fee": 37_500.0,
                        "pit": 0.0
                    },
                    // 4. `transfer_basis` semantics does NOT treat `amount` as net settlement
                    {
                        "id": 1904,
                        "date": "2025-04-22",
                        "order_type": "BUY",
                        "symbol": "HPG",
                        "volume": 1000,
                        "price": 0,
                        "amount": 27_000_000.0,
                        "fee": 40_500.0,
                        "pit": 0.0,
                        "amount_semantics": "transfer_basis"
                    },
                    // 5. Normal high-priced stock (`FPT = 145,000 VND`) stays `145,000 VND`
                    {
                        "id": 1905,
                        "date": "2025-04-25",
                        "order_type": "BUY",
                        "symbol": "FPT",
                        "volume": 1000,
                        "price": 145000,
                        "amount": 145_217_500.0,
                        "fee": 217_500.0,
                        "pit": 0.0,
                        "amount_semantics": "net_settlement"
                    }
                ]
            }
        });

        let (rows, _) = parse_transactions_page(&raw, None, 1_750_000_000_000);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].price_vnd, 450.0);
        assert_eq!(rows[0].gross_amount_vnd, 4_500_000.0);
        assert_eq!(rows[1].price_vnd, 620.0);
        assert_eq!(rows[1].gross_amount_vnd, 6_200_000.0);
        assert_eq!(rows[2].price_vnd, 25_000.0);
        assert_eq!(rows[2].gross_amount_vnd, 25_000_000.0);
        assert_eq!(rows[3].price_vnd, 27_000.0);
        assert_eq!(rows[3].gross_amount_vnd, 27_000_000.0);
        assert_eq!(rows[4].price_vnd, 145_000.0);
        assert_eq!(rows[4].gross_amount_vnd, 145_000_000.0);

        // Verify crashed CW holding (`avg_cost = 10,000 VND`, `price = 10 VND`, `basis = 0`, `market_value = 100,000 VND`)
        // NEVER gets `avg_cost_vnd` falsely divided by `1,000` (`10,000 -> 10`) due to `market_value` hint!
        let ws_raw = json!({
            "ok": true,
            "data": {
                "revision": "rev_crashed_cw_holding",
                "overview": {
                    "as_of": "2026-12-06",
                    "nav": 100_100_000.0,
                    "cash": 100_000_000.0,
                    "market_value": 100_000.0,
                    "holdings": [
                        {
                            "symbol": "CFPT2502",
                            "quantity": 10000,
                            "avg_cost": 10000,
                            "price": 10,
                            "basis": 0,
                            "market_value": 100_000.0
                        }
                    ]
                }
            }
        });
        let parsed_ws = parse_portfolio_workspace_payload(
            &ws_raw,
            AdvisorProfileSyncDto::default(),
            false,
            None,
        )
        .unwrap();
        assert_eq!(parsed_ws.holdings.len(), 1);
        assert_eq!(parsed_ws.holdings[0].avg_cost_vnd, 10_000.0);
        assert_eq!(parsed_ws.holdings[0].market_price_vnd, 10.0);
    }

    #[test]
    fn b5_multi_hop_migration_upcom_to_hnx_to_hose_chains_intermediate_splits_without_cliff() {
        let tmp = tempfile::tempdir().unwrap();
        let mkt_db = tmp.path().join("sumi_multi_hop.db");
        {
            let store = SqliteMarketStore::open(&mkt_db).unwrap();
            let upcom = SymbolKey::new("UPCOM", "MHP").unwrap();
            let hnx = SymbolKey::new("HNX", "MHP").unwrap();
            let hose = SymbolKey::new("HOSE", "MHP").unwrap();
            let base_ms = 1_650_000_000_000_i64;

            // Hop 1 (`UPCOM`, days 0..40): pre-any-split 40,000 Splits / 40,000 Unadjusted
            let upcom_bars: Vec<OhlcvBar> = (0..40)
                .map(|i| {
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        40_000.0,
                        40_500.0,
                        39_500.0,
                        40_000.0,
                        500_000.0,
                    )
                })
                .collect();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                store
                    .upsert_bars(
                        &SeriesKey::new(&upcom, Interval::D1, adj),
                        &upcom_bars,
                        "seed",
                        Some(true),
                    )
                    .unwrap();
            }

            // Hop 2 (`HNX`, days 41..80): 2:1 split at day 60!
            // Days 41..59: Unadjusted = 40,000, Splits = 20,000 (`k = 0.5`)
            // Days 60..79: Unadjusted = 30,000, Splits = 30,000 (`k = 1.0`)
            let mut hnx_splits = Vec::new();
            let mut hnx_unadj = Vec::new();
            for i in 41..80 {
                let ts = base_ms + i * 86_400_000;
                if i < 60 {
                    hnx_splits.push(OhlcvBar::new(
                        ts,
                        20_000.0,
                        20_200.0,
                        19_800.0,
                        20_000.0,
                        1_000_000.0,
                    ));
                    hnx_unadj.push(OhlcvBar::new(
                        ts, 40_000.0, 40_400.0, 39_600.0, 40_000.0, 500_000.0,
                    ));
                } else {
                    hnx_splits.push(OhlcvBar::new(
                        ts,
                        30_000.0,
                        30_300.0,
                        29_700.0,
                        30_000.0,
                        1_000_000.0,
                    ));
                    hnx_unadj.push(OhlcvBar::new(
                        ts,
                        30_000.0,
                        30_300.0,
                        29_700.0,
                        30_000.0,
                        1_000_000.0,
                    ));
                }
            }
            store
                .upsert_bars(
                    &SeriesKey::new(&hnx, Interval::D1, Adjustment::Splits),
                    &hnx_splits,
                    "seed",
                    Some(true),
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&hnx, Interval::D1, Adjustment::Unadjusted),
                    &hnx_unadj,
                    "seed",
                    Some(true),
                )
                .unwrap();

            // Hop 3 (`HOSE`, days 81..120): ANOTHER 2:1 split at day 100!
            // Days 81..99: Unadjusted = 30,000, Splits = 15,000 (`k = 0.5`)
            // Days 100..119: Unadjusted = 20,000, Splits = 20,000 (`k = 1.0`)
            let mut hose_splits = Vec::new();
            let mut hose_unadj = Vec::new();
            for i in 81..120 {
                let ts = base_ms + i * 86_400_000;
                if i < 100 {
                    hose_splits.push(OhlcvBar::new(
                        ts,
                        15_000.0,
                        15_200.0,
                        14_800.0,
                        15_000.0,
                        2_000_000.0,
                    ));
                    hose_unadj.push(OhlcvBar::new(
                        ts,
                        30_000.0,
                        30_400.0,
                        29_600.0,
                        30_000.0,
                        1_000_000.0,
                    ));
                } else {
                    hose_splits.push(OhlcvBar::new(
                        ts,
                        20_000.0,
                        20_200.0,
                        19_800.0,
                        20_000.0,
                        2_000_000.0,
                    ));
                    hose_unadj.push(OhlcvBar::new(
                        ts,
                        20_000.0,
                        20_200.0,
                        19_800.0,
                        20_000.0,
                        2_000_000.0,
                    ));
                }
            }
            store
                .upsert_bars(
                    &SeriesKey::new(&hose, Interval::D1, Adjustment::Splits),
                    &hose_splits,
                    "seed",
                    Some(true),
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&hose, Interval::D1, Adjustment::Unadjusted),
                    &hose_unadj,
                    "seed",
                    Some(true),
                )
                .unwrap();
        }

        let ro_store = SqliteMarketStore::open_readonly(&mkt_db).unwrap();
        let resolved = resolve_and_stitch_migrated_vn_symbol("MHP", Some(&ro_store));
        assert_eq!(resolved.ticker(), "HOSE:MHP");

        let stitched =
            query_stitched_d1_bars_readonly(&ro_store, &resolved, Adjustment::Splits, 500);
        assert_eq!(stitched.len(), 118); // 40 + 39 + 39
        // UPCOM last bar (idx 39, raw 40,000 across TWO 2:1 splits -> 40,000 * 0.25 = 10,000) MUST match HNX first bar (idx 40, 20,000 * 0.5 = 10,000)!
        assert!(
            (stitched[39].close - 10_000.0).abs() < 1.0,
            "UPCOM pre-two-splits close must chain to 10,000 (0.25x), got {}",
            stitched[39].close
        );
        assert!((stitched[40].close - 10_000.0).abs() < 1.0);
        // HNX last bar (idx 78, 30,000 * 0.5 = 15,000) MUST match HOSE first bar (idx 79, 15,000)!
        assert!((stitched[78].close - 15_000.0).abs() < 1.0);
        assert!((stitched[79].close - 15_000.0).abs() < 1.0);
    }

    #[test]
    fn pit_reconstruct_vsd_t25_respects_vietnam_holidays_and_hp6_t0_cycling() {
        let ws = RealPortfolioWorkspaceSnapshotDto {
            workspace_revision: "rev-t25".to_owned(),
            as_of: "2026-05-10".to_owned(),
            nav_vnd: 200_000_000.0,
            cash_vnd: 100_000_000.0,
            market_value_vnd: 100_000_000.0,
            opening_date: Some("2026-01-01".to_owned()),
            opening_cash_vnd: Some(200_000_000.0),
            performance_start: Some("2026-01-01".to_owned()),
            period_start: Some("2026-01-01".to_owned()),
            opening_positions: Vec::new(),
            holdings: Vec::new(),
            annual_table: Vec::new(),
            contributions: Vec::new(),
            advisor_profile: AdvisorProfileSyncDto::default(),
            synced_at_ms: 1_765_000_000_000,
            borrowed_from_yumeko: false,
        };
        let txs = vec![
            // Settled base lot bought 2026-04-10 (2,000 shares)
            RealBrokerTransactionRecord {
                tx_uid: "t1".to_owned(),
                upstream_id: Some(1),
                trade_date: "2026-04-10".to_owned(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 2_000.0,
                price_vnd: 100_000.0,
                gross_amount_vnd: 200_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_765_000_000_000,
            },
            // Pre-holiday buy on Wed 2026-04-29 (1,000 shares); 30/04 & 01/05 are VIETNAM_HOLIDAYS_V1!
            RealBrokerTransactionRecord {
                tx_uid: "t2".to_owned(),
                upstream_id: Some(2),
                trade_date: "2026-04-29".to_owned(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 1_000.0,
                price_vnd: 105_000.0,
                gross_amount_vnd: 105_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_765_000_000_000,
            },
            // HP6 T+0 cycling: sell 1,500 settled shares on 2026-04-29 -> current qty = 1,500
            RealBrokerTransactionRecord {
                tx_uid: "t3".to_owned(),
                upstream_id: Some(3),
                trade_date: "2026-04-29".to_owned(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 1_500.0,
                price_vnd: 106_000.0,
                gross_amount_vnd: 159_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_765_000_000_000,
            },
        ];

        // On Mon 2026-05-04 (only T+1 post 30/04–01/05 holiday + weekend): 1,000 still locked, 500 sellable!
        let (_, may4) =
            reconstruct_pit_holdings_from_ledger_as_of(&ws, &txs, &[], None, Some("2026-05-04"));
        assert_eq!(may4.len(), 1);
        assert_eq!(may4[0].quantity, 1_500.0);
        assert_eq!(may4[0].locked_t2_qty, Some(1_000.0));
        assert_eq!(may4[0].sellable_qty, Some(500.0));

        // On Tue 2026-05-05 (T+2 afternoon): all 1,500 unlocked!
        let (_, may5) =
            reconstruct_pit_holdings_from_ledger_as_of(&ws, &txs, &[], None, Some("2026-05-05"));
        assert_eq!(may5[0].locked_t2_qty, Some(0.0));
        assert_eq!(may5[0].sellable_qty, Some(1_500.0));
    }
}
