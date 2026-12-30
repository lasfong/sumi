use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;
use crate::sync::{
    BidirectionalFolderSyncResult, DoraemiCloudPullResultDto, DoraemiCloudPushResultDto,
    DoraemiRemoteSyncCheckDto, DoraemiTransportStatusDto, SumiBackupRestoreReportDto,
    SumiBackupSnapshotSummaryDto, SumiWorkspaceBundleV1, SyncStatusDto, WorkspaceMergeReport,
    create_full_local_backup_snapshot, default_export_bundle_path,
    doraemi_check_remote_sync_status, doraemi_cloud_pull_workspace,
    doraemi_cloud_push_workspace_and_verdicts, get_sync_status, inspect_doraemi_transport_status,
    list_local_backup_snapshots, load_sync_config, login_doraemi_oauth_standalone,
    logout_sumi_standalone_doraemi, maybe_run_auto_daily_local_backup, merge_bundle_into_store,
    read_bundle_verified, restore_local_backup_snapshot, reveal_local_backup_folder,
    save_sync_config, sync_bidirectional_folder, write_bundle_atomic,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportBundleResponse {
    pub path: String,
    pub payload_sha256: String,
    pub exported_at_ms: i64,
    pub watchlists_count: usize,
    pub drawings_count: usize,
    pub layouts_count: usize,
    pub alerts_count: usize,
}

#[tauri::command]
pub async fn sync_get_status(state: State<'_, AppState>) -> DesktopResult<SyncStatusDto> {
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    tokio::task::spawn_blocking(move || get_sync_status(&data_dir, &config_dir))
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))
}

#[tauri::command]
pub async fn sync_export_bundle(
    state: State<'_, AppState>,
    out_path: Option<String>,
) -> DesktopResult<ExportBundleResponse> {
    let ws = state.workspace.clone();
    let config_dir = state.config_dir.clone();
    tokio::task::spawn_blocking(move || {
        let cfg = load_sync_config(&config_dir);
        let bundle = SumiWorkspaceBundleV1::build_from_store(&ws, &cfg.device_id)?;
        let target = out_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_export_bundle_path);
        write_bundle_atomic(&target, &bundle)?;
        Ok(ExportBundleResponse {
            path: target.display().to_string(),
            payload_sha256: bundle.payload_sha256,
            exported_at_ms: bundle.exported_at_ms,
            watchlists_count: bundle.payload.watchlists.len(),
            drawings_count: bundle.payload.drawings.len(),
            layouts_count: bundle.payload.layouts.len(),
            alerts_count: bundle.payload.alerts.len(),
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

pub(crate) async fn invalidate_runtime_caches_after_workspace_mutation(
    state: &AppState,
    reset_replay: bool,
) {
    if reset_replay {
        *state.replay.lock().await = None;
        *state.replay_broker.lock().await = crate::state::PaperBrokerRuntime::default();
    }
    // Clear cached ticker key so `ensure_broker_loaded` reloads `paper_broker:*` from `sumi_workspace.db`
    state.broker.lock().await.ticker.clear();
    if let Ok(mut guard) = state.screener_cache.write() {
        guard.clear();
    }
    crate::state::bump_rrg_cache_epoch();
}

#[tauri::command]
pub async fn sync_import_bundle(
    state: State<'_, AppState>,
    bundle_path: String,
) -> DesktopResult<WorkspaceMergeReport> {
    let ws = state.workspace.clone();
    let data_dir = state.data_dir.clone();
    let rep = tokio::task::spawn_blocking(move || {
        let path = PathBuf::from(bundle_path.trim());
        if !path.is_file() {
            return Err(DesktopError::Validation(format!(
                "Không tìm thấy tệp gói đồng bộ: {}",
                path.display()
            )));
        }
        let bundle = read_bundle_verified(&path)?;
        merge_bundle_into_store(&ws, &bundle, &data_dir)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;
    invalidate_runtime_caches_after_workspace_mutation(&state, false).await;
    Ok(rep)
}

#[tauri::command]
pub async fn sync_configure_folder(
    state: State<'_, AppState>,
    folder_path: Option<String>,
    device_id: Option<String>,
    auto_sync_on_launch: Option<bool>,
) -> DesktopResult<SyncStatusDto> {
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mut cfg = load_sync_config(&config_dir);
        if let Some(f) = folder_path {
            let trimmed = f.trim();
            cfg.sync_folder = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            };
        }
        if let Some(dev) = device_id
            && !dev.trim().is_empty()
        {
            cfg.device_id = dev.trim().to_owned();
        }
        if let Some(auto) = auto_sync_on_launch {
            cfg.auto_sync_on_launch = auto;
        }
        save_sync_config(&config_dir, &cfg)?;
        Ok(get_sync_status(&data_dir, &config_dir))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn sync_folder_now(
    state: State<'_, AppState>,
    folder_path: Option<String>,
) -> DesktopResult<BidirectionalFolderSyncResult> {
    let ws = state.workspace.clone();
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        let cfg = load_sync_config(&config_dir);
        let folder = folder_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| cfg.sync_folder.map(PathBuf::from))
            .ok_or_else(|| {
                DesktopError::Validation(
                    "Chưa cấu hình thư mục đồng bộ đám mây (iCloud / OneDrive / Dropbox / Syncthing)."
                        .to_owned(),
                )
            })?;
        sync_bidirectional_folder(&ws, &data_dir, &config_dir, &folder)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;
    if res.pulled_and_merged {
        invalidate_runtime_caches_after_workspace_mutation(&state, false).await;
    }
    Ok(res)
}

#[tauri::command]
pub async fn sync_get_doraemi_status() -> DesktopResult<DoraemiTransportStatusDto> {
    Ok(inspect_doraemi_transport_status())
}

#[tauri::command]
pub async fn sync_doraemi_check_remote_status(
    state: State<'_, AppState>,
) -> DesktopResult<DoraemiRemoteSyncCheckDto> {
    if state
        .offline_mode
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        let cfg = load_sync_config(&state.config_dir);
        let transport_st = inspect_doraemi_transport_status();
        return Ok(DoraemiRemoteSyncCheckDto {
            configured: transport_st.configured,
            ready_for_cloud_sync: false,
            remote_head_revision_seq: 0,
            local_last_revision_seq: cfg.last_pulled_revision_seq,
            needs_pull: false,
            checked_at_ms: chrono::Utc::now().timestamp_millis(),
        });
    }
    doraemi_check_remote_sync_status(&state.config_dir, None).await
}

#[tauri::command]
pub async fn sync_doraemi_push_now(
    state: State<'_, AppState>,
) -> DesktopResult<DoraemiCloudPushResultDto> {
    let ws = state.workspace.clone();
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    let res = doraemi_cloud_push_workspace_and_verdicts(&ws, &data_dir, &config_dir, None).await?;
    if res.pulled_and_merged_before_push {
        invalidate_runtime_caches_after_workspace_mutation(&state, false).await;
    }
    Ok(res)
}

#[tauri::command]
pub async fn sync_doraemi_pull_now(
    state: State<'_, AppState>,
) -> DesktopResult<DoraemiCloudPullResultDto> {
    let ws = state.workspace.clone();
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    let res = doraemi_cloud_pull_workspace(&ws, &data_dir, &config_dir, None).await?;
    if res.merged {
        invalidate_runtime_caches_after_workspace_mutation(&state, false).await;
    }
    Ok(res)
}

#[tauri::command]
pub async fn sync_doraemi_login_oauth(
    state: State<'_, AppState>,
    base_url: Option<String>,
) -> DesktopResult<DoraemiTransportStatusDto> {
    let cfg = load_sync_config(&state.config_dir);
    login_doraemi_oauth_standalone(base_url.as_deref(), Some(&cfg.device_id)).await
}

#[tauri::command]
pub async fn sync_doraemi_logout() -> DesktopResult<DoraemiTransportStatusDto> {
    logout_sumi_standalone_doraemi(None)
}

#[tauri::command]
pub async fn backup_create_full_snapshot_cmd(
    state: State<'_, AppState>,
    tag: Option<String>,
) -> DesktopResult<SumiBackupSnapshotSummaryDto> {
    let ws = state.workspace.clone();
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    tokio::task::spawn_blocking(move || {
        create_full_local_backup_snapshot(&ws, &data_dir, Some(&config_dir), tag.as_deref())
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn backup_maybe_run_auto_daily_cmd(
    state: State<'_, AppState>,
) -> DesktopResult<Option<SumiBackupSnapshotSummaryDto>> {
    let blind_active = {
        let rg = state.replay.lock().await;
        rg.as_ref().is_some_and(|rt| {
            rt.controller.is_active()
                && rt
                    .blind_drill
                    .as_ref()
                    .is_some_and(|b| b.enabled && !b.revealed)
        })
    };
    if blind_active {
        return Ok(None);
    }
    let ws = state.workspace.clone();
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    let now_ms = chrono::Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        maybe_run_auto_daily_local_backup(&ws, &data_dir, &config_dir, now_ms)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn backup_list_snapshots_cmd(
    state: State<'_, AppState>,
) -> DesktopResult<Vec<SumiBackupSnapshotSummaryDto>> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || list_local_backup_snapshots(&data_dir))
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))
}

#[tauri::command]
pub async fn backup_restore_snapshot_cmd(
    state: State<'_, AppState>,
    snapshot_id: String,
) -> DesktopResult<SumiBackupRestoreReportDto> {
    let _ = state.agent_acp_worker.cancel_active_turn(None);
    let _ = state.agent_blind_acp_worker.cancel_active_turn(None);
    invalidate_runtime_caches_after_workspace_mutation(&state, true).await;

    let ws = state.workspace.clone();
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    let rep = tokio::task::spawn_blocking(move || {
        restore_local_backup_snapshot(&ws, &data_dir, Some(&config_dir), snapshot_id.trim())
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;
    invalidate_runtime_caches_after_workspace_mutation(&state, true).await;
    Ok(rep)
}

#[tauri::command]
pub async fn backup_reveal_folder_cmd(
    state: State<'_, AppState>,
    snapshot_id: Option<String>,
) -> DesktopResult<String> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        reveal_local_backup_folder(
            &data_dir,
            snapshot_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        )
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}
