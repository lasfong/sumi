//! Shared `VaultEnvelopeV1` (`AES-256-GCM`) reader & writer binary-compatible with
//! `yumeko-contracts::vault` across macOS (`0600` master key), Windows (`DPAPI` `vault_master_v1.dpapi`),
//! and Linux (`0600` master key), plus transparent legacy plaintext JSON fallback.
//!
//! Security & test-isolation invariants:
//! - Ephemeral / temp paths (`is_temp_path(path)` or `YUMEKO_VAULT_EPHEMERAL=1` or `CI`)
//!   strictly isolate their master key in `<parent>/.yumeko_vault_ephemeral.key` and NEVER
//!   touch the owner's real `~/.config/yumeko`, `~/.config/sumi`, or OS Keychain.
//! - Uses identical AAD (`"doraemi_sync"`), `URL_SAFE_NO_PAD` encoding, and DPAPI entropy
//!   (`b"vn.qmv.yumeko.vault.v1"`) so Sumi seamlessly decrypts and rotates Yumeko's Google SSO
//!   session with zero second login screen!

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sumi_data::{sumi_config_dir, write_private_file_0600, yumeko_config_dir};

pub const YUMEKO_VAULT_ENVELOPE_VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VaultEnvelopeV1 {
    yumeko_vault_v: u8,
    alg: String,
    aad: String,
    nonce_b64: String,
    ciphertext_b64: String,
}

#[must_use]
pub fn is_temp_path(path: &Path) -> bool {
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

fn resolve_vault_key_for_path(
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

    if force_ephemeral || is_temp_path(target_path) {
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
        // Fallback: check `.vault_master_v1.key` in same directory if file was created under non-temp mode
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

    // Fast path caches for production Yumeko shared vault key & Sumi standalone vault key
    // (avoid re-invoking Windows DPAPI or disk reads on every sync operation).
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

#[must_use]
pub fn is_vault_encrypted_file(path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    val.get("yumeko_vault_v").and_then(Value::as_u64)
        == Some(u64::from(YUMEKO_VAULT_ENVELOPE_VERSION))
}

/// Encrypts `payload` with `AES-256-GCM` bound to `aad_context` (`VaultEnvelopeV1`)
/// and writes atomically with `0600` permissions.
pub fn write_vault_json<T: Serialize>(
    path: &Path,
    aad_context: &str,
    payload: &T,
) -> std::io::Result<()> {
    let key_bytes = resolve_vault_key_for_path(path, true)?;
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

/// Reads and decrypts a `"yumeko_vault_v": 1` `AES-256-GCM` envelope (or reads legacy plaintext JSON
/// without mutating the file on disk — safe for read-only inspection of Yumeko's shared vault).
pub fn read_vault_json_readonly<T: DeserializeOwned>(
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

        let key_bytes = resolve_vault_key_for_path(path, false)?;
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

    // Backwards-compatible legacy plaintext JSON (read-only)
    let parsed: T = serde_json::from_value(raw_val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok((parsed, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn vault_roundtrip_matches_yumeko_envelope_v1_and_rejects_wrong_aad() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("doraemi_sync.json");

        let payload = json!({
            "base_url": "https://ai.hieupb.io.vn",
            "access_token": "drm_at_secret_shared",
            "refresh_token": "drm_rt_secret_shared",
            "client_id": "cli_yumeko_1",
            "auth_mode": "oauth_pkce"
        });

        write_vault_json(&path, "doraemi_sync", &payload).unwrap();
        assert!(is_vault_encrypted_file(&path));
        let disk_raw = fs::read_to_string(&path).unwrap();
        assert!(disk_raw.contains("\"yumeko_vault_v\": 1"));
        assert!(disk_raw.contains("\"ciphertext_b64\""));
        assert!(!disk_raw.contains("drm_at_secret_shared"));

        let (decrypted, encrypted): (Value, bool) =
            read_vault_json_readonly(&path, "doraemi_sync").unwrap();
        assert!(encrypted);
        assert_eq!(decrypted["access_token"], "drm_at_secret_shared");
        assert_eq!(decrypted["refresh_token"], "drm_rt_secret_shared");

        // Cross-domain AAD mismatch must fail closed
        assert!(read_vault_json_readonly::<Value>(&path, "dnse_oauth").is_err());

        // Legacy plaintext fallback works read-only without mutating disk
        let legacy_path = tmp.path().join("legacy_doraemi.json");
        fs::write(&legacy_path, serde_json::to_vec_pretty(&payload).unwrap()).unwrap();
        let (legacy_dec, legacy_enc): (Value, bool) =
            read_vault_json_readonly(&legacy_path, "doraemi_sync").unwrap();
        assert!(!legacy_enc);
        assert_eq!(legacy_dec["base_url"], "https://ai.hieupb.io.vn");
    }
}
