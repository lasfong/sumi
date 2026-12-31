use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use chrono::{Datelike, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sumi_core::indicators::AnalogMemoryBank;
use sumi_core::model::Candle;
use sumi_core::replay::ReplayController;
use sumi_core::trading::{AccountConfig, TradingSession};
use sumi_data::{
    Adjustment, BarQueryMode, CachePolicy, CafeFImportConfig, CafeFImporter, Interval,
    MarketDataService, OhlcvBar, SeriesKey, SqliteMarketStore, SqliteMigrationReceipt, SymbolKey,
    TradingViewConfig, TradingViewFeed, legacy_sumi_app_data_dirs, sqlite_backup_atomic,
    sumi_config_dir, sumi_data_dir,
};
use tokio::sync::{Mutex, broadcast};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::commands::market::LiveBarPayload;
use crate::error::DesktopResult;
use crate::workspace_db::WorkspaceStore;

pub struct ActiveBarStream {
    pub cancel_tx: tokio::sync::oneshot::Sender<()>,
    pub forwarder: JoinHandle<()>,
}

pub struct ActiveQuoteStream {
    pub cancel_tx: tokio::sync::oneshot::Sender<()>,
    pub forwarder: JoinHandle<()>,
}

static RRG_CACHE_EPOCH: AtomicU64 = AtomicU64::new(1);
static INSPECTOR_CACHE_EPOCH: AtomicU64 = AtomicU64::new(1);

/// Bumps the shared RRG cache generation epoch from `state` or sibling command modules without
/// creating an upward `state -> commands::analytics` or cyclic `market <-> analytics` import.
pub fn bump_rrg_cache_epoch() -> u64 {
    RRG_CACHE_EPOCH.fetch_add(1, Ordering::SeqCst) + 1
}

#[must_use]
pub fn current_rrg_cache_epoch() -> u64 {
    RRG_CACHE_EPOCH.load(Ordering::SeqCst)
}

/// Bumps the shared Autonomous Inspector live-bundle cache epoch without coupling sibling
/// command modules (`market`, `scanner`) to `commands::autonomous_inspector`.
pub fn bump_inspector_cache_epoch() -> u64 {
    INSPECTOR_CACHE_EPOCH.fetch_add(1, Ordering::SeqCst) + 1
}

#[must_use]
pub fn current_inspector_cache_epoch() -> u64 {
    INSPECTOR_CACHE_EPOCH.load(Ordering::SeqCst)
}

fn eod_synced_store_paths_registry() -> &'static std::sync::Mutex<HashSet<String>> {
    static PATHS: std::sync::OnceLock<std::sync::Mutex<HashSet<String>>> =
        std::sync::OnceLock::new();
    PATHS.get_or_init(|| std::sync::Mutex::new(HashSet::new()))
}

/// Marks `db_path` as freshly synchronized via `"Đồng Bộ Chốt Phiên 15:05"` and bumps
/// `INSPECTOR_CACHE_EPOCH` so `autonomous_inspector` recomputes `"Tờ Lệnh Sáng T+1"` live.
pub fn mark_eod_sync_completed_for_store(db_path: &Path) {
    bump_inspector_cache_epoch();
    if let Ok(mut guard) = eod_synced_store_paths_registry().lock() {
        guard.insert(db_path.display().to_string());
    }
}

#[must_use]
pub fn is_eod_synced_store_path(db_path_key: &str) -> bool {
    eod_synced_store_paths_registry()
        .lock()
        .is_ok_and(|g| g.contains(db_path_key))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedBrokerSnapshot {
    pub ticker: String,
    pub interval: String,
    pub config: AccountConfig,
    pub session_start_base_index: usize,
    pub commands: Vec<sumi_core::trading::RecordedCommand>,
    pub order_types_meta: HashMap<u64, String>,
}

const fn default_unit_scale() -> f64 {
    1.0
}

/// Metadata for a True Blind Replay Drill (random historical symbol, normalized to `100.00` price and `~100,000` volume at cut bar).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlindDrillMeta {
    pub enabled: bool,
    pub alias_code: String,
    pub price_scale: f64,
    #[serde(default = "default_unit_scale")]
    pub volume_scale: f64,
    pub revealed: bool,
    pub real_ticker: String,
    pub cut_date: String,
    /// Constant week-aligned epoch shift subtracted from bar timestamps while `!revealed` (`W6-03`).
    #[serde(default)]
    pub time_shift_ms: i64,
}

impl BlindDrillMeta {
    /// Returns a spoiler-free copy with `real_ticker`, `cut_date`, `volume_scale`, and `time_shift_ms` masked while `!revealed`.
    #[must_use]
    pub fn masked_for_ui(&self) -> Self {
        if self.revealed {
            self.clone()
        } else {
            Self {
                enabled: self.enabled,
                alias_code: self.alias_code.clone(),
                price_scale: self.price_scale,
                volume_scale: 1.0,
                revealed: false,
                real_ticker: String::new(),
                cut_date: String::new(),
                time_shift_ms: 0,
            }
        }
    }
}

/// Active causal Multi-Timeframe Bar Replay session (`sumi-core` `ReplayController`).
pub struct ReplayRuntime {
    pub ticker: String,
    /// Finest timeframe driving causal replay stepping (e.g. `1h` when observing `1h` + `4h`).
    pub interval: Interval,
    /// All active timeframes tracked for synchronized multi-pane MTF stepping (e.g. `["1h", "4h", "1D"]`).
    pub tracked_intervals: Vec<Interval>,
    pub base_bars: Vec<OhlcvBar>,
    pub base_candles: Vec<Candle>,
    /// Original unscaled, unshifted bars kept strictly server-side during Blind Drill so reveal
    /// restores true VND scale & timestamps cleanly without precision drift (`W6-03`).
    pub raw_base_bars: Option<Vec<OhlcvBar>>,
    pub controller: ReplayController,
    pub speed_multiplier: f64,
    pub blind_drill: Option<BlindDrillMeta>,
    /// Alert IDs (`frequency != "once_per_bar_close"`) already fired in memory during this Replay session (`[P1-WS-01]`).
    pub replay_fired_once_alert_ids: HashSet<String>,
    /// Per-alert last replay `cursor_index` where the alert fired in memory (for `cooldown_bars`, `[P1-WS-01]`).
    pub replay_last_fired_bar_idx: HashMap<String, usize>,
}

pub(crate) fn scale_and_shift_ohlcv_bars(
    bars: &[OhlcvBar],
    price_scale: f64,
    volume_scale: f64,
    time_shift_ms: i64,
) -> Vec<OhlcvBar> {
    let eff_vol_scale = if volume_scale.is_finite() && volume_scale > 0.0 {
        volume_scale
    } else {
        1.0
    };
    let round2 = |v: f64| (v * price_scale * 100.0).round() / 100.0;
    bars.iter()
        .map(|b| OhlcvBar {
            timestamp: b.timestamp.saturating_sub(time_shift_ms),
            open: round2(b.open),
            high: round2(b.high),
            low: round2(b.low),
            close: round2(b.close),
            volume: if b.volume.is_finite() && b.volume >= 0.0 {
                (b.volume * eff_vol_scale).round().max(0.0)
            } else {
                0.0
            },
            turnover: b.turnover * price_scale * eff_vol_scale,
        })
        .collect()
}

pub(crate) fn aggregate_monthly_causal(bars: &[OhlcvBar]) -> Vec<OhlcvBar> {
    let mut out: Vec<OhlcvBar> = Vec::new();
    let mut cur_ym: Option<(i32, u32)> = None;
    for b in bars {
        let Some(dt) = Utc.timestamp_millis_opt(b.timestamp).single() else {
            continue;
        };
        let ym = (dt.year(), dt.month());
        if cur_ym != Some(ym) {
            cur_ym = Some(ym);
            let bucket_ts = Utc
                .with_ymd_and_hms(ym.0, ym.1, 1, 0, 0, 0)
                .single()
                .map_or(b.timestamp, |d| d.timestamp_millis());
            out.push(OhlcvBar {
                timestamp: bucket_ts,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.volume,
                turnover: b.turnover,
            });
        } else if let Some(last) = out.last_mut() {
            last.high = last.high.max(b.high);
            last.low = last.low.min(b.low);
            last.close = b.close;
            last.volume += b.volume;
            last.turnover += b.turnover;
        }
    }
    out
}

impl ReplayRuntime {
    /// Causally materializes the visible bar sequence for `target_iv` under an active `ReplayRuntime`,
    /// enforcing strict `DEF-001` zero-lookahead across ALL timeframes (`1h` -> `4h`, `1D`, `1W`, `1M`, etc.).
    pub(crate) fn materialize_bars(
        &self,
        target_iv: Interval,
        store: &SqliteMarketStore,
    ) -> Vec<OhlcvBar> {
        if self.base_bars.is_empty() {
            return Vec::new();
        }
        let cutoff_idx = self
            .controller
            .base_cursor_index
            .min(self.base_bars.len().saturating_sub(1));
        let cutoff_ms = self.base_bars[cutoff_idx].timestamp;

        let active_blind = self
            .blind_drill
            .as_ref()
            .filter(|b| b.enabled && !b.revealed);

        if target_iv == self.interval {
            return self.base_bars[..=cutoff_idx].to_vec();
        }

        // Coarser target timeframe (e.g. base = `1h`, target = `4h` or `1D`):
        // Aggregate strictly from `base_candles[..=cutoff_idx]` via `ReplayController::materialize_candles`
        // so the forming higher-TF candle reflects ONLY revealed lower-TF bars (zero intra-bar lookahead!).
        if target_iv.duration_ms() > self.interval.duration_ms() {
            let aggregated: Vec<OhlcvBar> = match (
                self.interval.to_core_timeframe(),
                target_iv.to_core_timeframe(),
            ) {
                (Some(base_tf), Some(target_tf)) if base_tf.can_aggregate_to(target_tf) => self
                    .controller
                    .materialize_candles(&self.base_candles, base_tf, target_tf)
                    .map(|cs| cs.iter().map(OhlcvBar::from_core_candle).collect())
                    .unwrap_or_default(),
                _ if target_iv == Interval::MN1 => {
                    aggregate_monthly_causal(&self.base_bars[..=cutoff_idx])
                }
                _ => Vec::new(),
            };

            if !aggregated.is_empty() {
                // Seamlessly prepend older cached target_iv bars strictly before the aggregated window
                // so higher-TF panes retain deep multi-year context with zero future leakage.
                // When Blind Drill is active, convert back to real timestamps for SQLite lookup and
                // apply `bd.price_scale` + `bd.time_shift_ms` identically (`W6-03`)!
                let first_agg_ts = aggregated[0].timestamp;
                let real_before_ms =
                    first_agg_ts.saturating_add(active_blind.map_or(0, |b| b.time_shift_ms));
                if let Ok(sym) = SymbolKey::parse(&self.ticker) {
                    let series = SeriesKey::new(&sym, target_iv, Adjustment::Splits);
                    if let Ok(older) = store.query_bars(
                        &series,
                        BarQueryMode::Forward {
                            before_ms: real_before_ms,
                        },
                        2_500,
                    ) && !older.bars.is_empty()
                    {
                        let mut combined = match active_blind {
                            Some(bd) => scale_and_shift_ohlcv_bars(
                                &older.bars,
                                bd.price_scale,
                                bd.volume_scale,
                                bd.time_shift_ms,
                            ),
                            None => older.bars,
                        };
                        combined.extend(aggregated);
                        return combined;
                    }
                }
                return aggregated;
            }
        }

        // Finer target timeframe (opened after replay started on a coarser base) or fallback:
        // Load cached target_iv bars and strictly slice `timestamp <= cutoff_ms` (DEF-001 zero lookahead).
        if let Ok(sym) = SymbolKey::parse(&self.ticker) {
            let series = SeriesKey::new(&sym, target_iv, Adjustment::Splits);
            let real_cutoff_ms =
                cutoff_ms.saturating_add(active_blind.map_or(0, |b| b.time_shift_ms));
            if let Ok(res) = store.query_bars(
                &series,
                BarQueryMode::Forward {
                    before_ms: real_cutoff_ms.saturating_add(1),
                },
                4_000,
            ) {
                return match active_blind {
                    Some(bd) => scale_and_shift_ohlcv_bars(
                        &res.bars,
                        bd.price_scale,
                        bd.volume_scale,
                        bd.time_shift_ms,
                    ),
                    None => res.bars,
                };
            }
        }

        Vec::new()
    }
}

/// Active Paper Broker session (either live chart or synchronized with Bar Replay).
pub struct PaperBrokerRuntime {
    pub ticker: String,
    pub interval: Interval,
    pub base_bars: Vec<OhlcvBar>,
    pub base_candles: Vec<Candle>,
    pub cursor_index: usize,
    pub session: TradingSession,
    /// Maps order_id -> VN order type label (`"LO"`, `"MP"`, `"ATO"`, `"ATC"`, `"STOP"`).
    pub order_types_meta: HashMap<u64, String>,
}

impl Default for PaperBrokerRuntime {
    fn default() -> Self {
        let cfg = AccountConfig {
            initial_cash: 500_000_000.0,
            commission_bps: 15.0,
            tax_sell_bps: 10.0,
            slippage_bps: 2.0,
            apply_slippage_to_limits: false,
            allow_short: false,
            enforce_vn_t2_lot_lock: true,
            venue: sumi_core::journal::ExchangeVenue::Hose,
            ..AccountConfig::default()
        };
        Self {
            ticker: "HOSE:FPT".to_owned(),
            interval: Interval::D1,
            base_bars: Vec::new(),
            base_candles: Vec::new(),
            cursor_index: 0,
            session: TradingSession::new(cfg),
            order_types_meta: HashMap::new(),
        }
    }
}

pub struct CachedAnalogMemoryBank {
    pub bank: Arc<AnalogMemoryBank>,
    pub built_epoch: u64,
    pub built_total_bars: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct V3MigrationBundleReceipt {
    pub schema_version: String,
    pub market_db: Option<SqliteMigrationReceipt>,
    pub workspace_db: Option<SqliteMigrationReceipt>,
}

pub struct AppState {
    pub market_service: MarketDataService<TradingViewFeed>,
    pub market_store: SqliteMarketStore,
    pub workspace: WorkspaceStore,
    pub data_dir: PathBuf,
    pub config_dir: PathBuf,
    pub offline_mode: AtomicBool,
    pub alert_seq: AtomicU64,
    pub bar_updates_tx: broadcast::Sender<LiveBarPayload>,
    pub bar_streams: Mutex<HashMap<String, ActiveBarStream>>,
    pub bar_stream_generations: Mutex<HashMap<String, u64>>,
    pub quote_stream: Mutex<Option<ActiveQuoteStream>>,
    pub replay: Mutex<Option<ReplayRuntime>>,
    /// Live Paper Broker (persisted per `(ticker, interval)` in SQLite — never overwritten by Replay!).
    pub broker: Mutex<PaperBrokerRuntime>,
    /// Isolated sandbox Paper Broker used strictly while Bar Replay is active (`BUG-006`).
    pub replay_broker: Mutex<PaperBrokerRuntime>,
    /// Lazy in-RAM cross-market `AnalogMemoryBank` cache (`AFC — Analog Forecast Cone`).
    pub analog_bank: std::sync::RwLock<Option<CachedAnalogMemoryBank>>,
    /// Serializes cold-start `AnalogMemoryBank` builds so concurrent chart panes share one build.
    pub analog_build_lock: Mutex<()>,
    /// Single-flight lock coordinating full `sync_universe_eod` vs `refresh_priority_symbols_eod_cmd`.
    pub eod_sync_lock: tokio::sync::Mutex<()>,
    /// Monotonic invalidation counter bumped whenever CafeF archives are imported.
    pub analog_cache_epoch: AtomicU64,
    /// Warm in-RAM cache for Yumeko auxiliary maps & pre-evaluated VN screener snapshots (`BUG-V32-010`).
    pub screener_cache: Arc<std::sync::RwLock<crate::commands::scanner::ScreenerRuntimeCache>>,
    /// Sub-millisecond (`< 0.05 ms`) causal `PIT DT1/DT2/DT3 + U4` & `ICB` sector taxonomy cache (`Upg-5b`).
    pub pit_tier_cache: Arc<sumi_data::PitUniverseTierCache>,
    /// Queued cold-start deep-link (`sumi://...`) held until React mounts and drains it (`W6-01`).
    pub pending_deeplink: std::sync::Mutex<Option<crate::deeplink::DeepLinkPayload>>,
    /// Flipped to `true` once the frontend attaches its `sumi:deeplink` listener and calls `take_pending_deeplink`.
    pub frontend_ready: AtomicBool,
    /// Persistent pooled `agy acp` stdio worker (`Sumi Agent` M6–M7).
    pub agent_acp_worker: Arc<sumi_agent_acp::PooledAgyAcpWorker>,
    /// Isolated pooled `agy acp` worker with zero DB-reading MCP tools for Blind Drill (`FIX-05`).
    pub agent_blind_acp_worker: Arc<sumi_agent_acp::PooledAgyAcpWorker>,
    /// Resolved absolute path to the `sumi` CLI binary used by `sumi mcp`.
    pub resolved_sumi_mcp_bin: PathBuf,
    /// Active in-RAM ACP turn checkpoint IDs protected against premature orphan reconciliation.
    pub active_checkpoint_turn_ids: Arc<std::sync::Mutex<HashSet<String>>>,
}

/// Resolves the `sumi` executable powering `sumi mcp` deterministically across macOS/Windows/dev
/// bundles (`FIX-05`):
/// 1. `SUMI_CLI_BIN` environment variable override
/// 2. Sibling binary beside `std::env::current_exe()` (plus parent dir when inside `deps/` or `.app/Contents/Resources/`)
/// 3. `CARGO_TARGET_DIR/{release,debug}`, workspace `target/{release,debug}`, or `$HOME/.cache/cargo-target/{release,debug}`
/// 4. System `PATH` lookup
/// 5. Bare `"sumi"` fallback
#[must_use]
pub fn resolve_sumi_mcp_executable() -> PathBuf {
    let bin_name = if cfg!(windows) { "sumi.exe" } else { "sumi" };

    if let Ok(raw) = std::env::var("SUMI_CLI_BIN") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return p;
            }
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        let sibling = exe_dir.join(bin_name);
        if sibling.is_file() {
            return sibling;
        }
        // When running under `cargo test`, `current_exe()` is inside `<target>/<profile>/deps/`
        if exe_dir.file_name().and_then(|s| s.to_str()) == Some("deps")
            && let Some(parent) = exe_dir.parent()
        {
            let parent_bin = parent.join(bin_name);
            if parent_bin.is_file() {
                return parent_bin;
            }
        }
        // macOS `.app/Contents/MacOS/sumi-desktop` -> check `../Resources/sumi` as well
        if let Some(contents_dir) = exe_dir.parent() {
            let res_bin = contents_dir.join("Resources").join(bin_name);
            if res_bin.is_file() {
                return res_bin;
            }
        }
    }

    let mut target_roots: Vec<PathBuf> = Vec::new();
    if let Ok(ctd) = std::env::var("CARGO_TARGET_DIR") {
        let trimmed = ctd.trim();
        if !trimmed.is_empty() {
            target_roots.push(PathBuf::from(trimmed));
        }
    }
    for anc in workspace_ancestor_dirs() {
        let t = anc.join("target");
        if !target_roots.contains(&t) {
            target_roots.push(t);
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let cache_target = PathBuf::from(home).join(".cache").join("cargo-target");
        if !target_roots.contains(&cache_target) {
            target_roots.push(cache_target);
        }
    }
    for root in target_roots {
        for profile in ["release", "debug"] {
            let cand = root.join(profile).join(bin_name);
            if cand.is_file() {
                return cand;
            }
        }
    }

    if let Some(found) = sumi_agent_acp::find_agy_in_path("sumi") {
        return found;
    }

    PathBuf::from(bin_name)
}

/// Resolves the canonical `<SUMI_DATA_DIR>` for `AppState` (`runtime.lock`, `agent_brain`, `kt01_verdicts`):
/// 1. Explicit non-empty `SUMI_DATA_DIR` always takes highest priority so `runtime.lock` aligns 1:1 with `deeplink.rs` & `Yumeko`.
/// 2. When `SUMI_DATA_DIR` is unset: if `workspace_db_path` and `market_db_path` share the same parent directory
///    (default `~/.local/share/sumi` OR isolated `TempDir` tests), uses `workspace_db_path.parent()`.
/// 3. If only `SUMI_MARKET_DB` points to a separate directory, falls back to `sumi_data_dir()`.
#[must_use]
pub fn resolve_effective_state_data_dir(
    market_db_path: &Path,
    workspace_db_path: &Path,
) -> PathBuf {
    let explicit_env = std::env::var_os("SUMI_DATA_DIR")
        .filter(|v| !v.to_string_lossy().trim().is_empty())
        .map(PathBuf::from);
    resolve_effective_state_data_dir_with_env(
        market_db_path,
        workspace_db_path,
        explicit_env.as_deref(),
        &sumi_data_dir(),
    )
}

#[must_use]
fn resolve_effective_state_data_dir_with_env(
    market_db_path: &Path,
    workspace_db_path: &Path,
    explicit_sumi_data_dir: Option<&Path>,
    default_data_dir: &Path,
) -> PathBuf {
    if let Some(explicit) = explicit_sumi_data_dir {
        return explicit.to_path_buf();
    }
    if let (Some(mp), Some(wp)) = (market_db_path.parent(), workspace_db_path.parent())
        && mp == wp
    {
        return wp.to_path_buf();
    }
    default_data_dir.to_path_buf()
}

/// Safely removes an orphaned `0-byte` `<SUMI_DATA_DIR>/sumi_agent_memory.sqlite` file sitting at
/// the root of `data_dir` (strictly outside `agent_brain/`).
///
/// Safety invariants (`[BUG-DATA-04]`):
/// - NEVER touches `<data_dir>/agent_brain/sumi_agent_memory.sqlite` regardless of size.
/// - NEVER removes `<data_dir>/sumi_agent_memory.sqlite` if its size is `> 0` bytes.
pub fn cleanup_orphan_zero_byte_root_agent_memory_sqlite(data_dir: &Path) -> bool {
    let orphan_path = data_dir.join("sumi_agent_memory.sqlite");
    let Ok(meta) = std::fs::symlink_metadata(&orphan_path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != 0 {
        return false;
    }
    if std::fs::remove_file(&orphan_path).is_ok() {
        for suffix in [
            "sumi_agent_memory.sqlite-wal",
            "sumi_agent_memory.sqlite-shm",
        ] {
            let sidecar = data_dir.join(suffix);
            if std::fs::symlink_metadata(&sidecar).is_ok_and(|sm| sm.is_file() && sm.len() == 0) {
                let _ = std::fs::remove_file(&sidecar);
            }
        }
        info!(
            orphan = %orphan_path.display(),
            "removed 0-byte orphan root sumi_agent_memory.sqlite outside agent_brain/"
        );
        true
    } else {
        false
    }
}

impl AppState {
    pub fn initialize(market_db_path: PathBuf, workspace_db_path: PathBuf) -> DesktopResult<Self> {
        Self::initialize_with_options(market_db_path, workspace_db_path, true, None)
    }

    #[cfg(test)]
    pub(crate) fn initialize_isolated_for_test(
        market_db_path: PathBuf,
        workspace_db_path: PathBuf,
    ) -> DesktopResult<Self> {
        let isolated_cfg = resolve_effective_state_data_dir(&market_db_path, &workspace_db_path)
            .join("isolated_test_config");
        Self::initialize_with_options(market_db_path, workspace_db_path, false, Some(isolated_cfg))
    }

    fn initialize_with_options(
        market_db_path: PathBuf,
        workspace_db_path: PathBuf,
        auto_seed_cafef: bool,
        config_dir_override: Option<PathBuf>,
    ) -> DesktopResult<Self> {
        let data_dir = resolve_effective_state_data_dir(&market_db_path, &workspace_db_path);
        let config_dir = config_dir_override.unwrap_or_else(sumi_config_dir);
        let _ = std::fs::create_dir_all(&data_dir);
        let _ = std::fs::create_dir_all(&config_dir);
        let _ = cleanup_orphan_zero_byte_root_agent_memory_sqlite(&data_dir);

        let market_store = SqliteMarketStore::open(&market_db_path)?;
        if auto_seed_cafef {
            maybe_auto_seed_cafef(&market_store);
        }
        let workspace = WorkspaceStore::open(&workspace_db_path)?;
        let tv_feed = Arc::new(TradingViewFeed::new(TradingViewConfig::default()));
        let policy = CachePolicy::default();
        let market_service = MarketDataService::new(tv_feed, market_store.clone(), policy);
        let (bar_updates_tx, _) = broadcast::channel(512);

        let acp_cwd = data_dir.join("acp-workspace");
        let _ = std::fs::create_dir_all(&acp_cwd);
        let resolved_sumi_mcp_bin = resolve_sumi_mcp_executable();
        let mcp_spec = sumi_agent_acp::McpServerStdioSpec {
            name: "sumi-mcp".to_owned(),
            command: resolved_sumi_mcp_bin.display().to_string(),
            args: vec!["mcp".to_owned()],
            env: vec![
                sumi_agent_acp::EnvVarPair {
                    name: "SUMI_DATA_DIR".to_owned(),
                    value: data_dir.display().to_string(),
                },
                sumi_agent_acp::EnvVarPair {
                    name: "SUMI_MARKET_DB".to_owned(),
                    value: market_db_path.display().to_string(),
                },
            ],
        };
        let agent_acp_worker = Arc::new(sumi_agent_acp::PooledAgyAcpWorker::new(
            acp_cwd.clone(),
            vec![mcp_spec],
        ));
        let blind_cwd = data_dir.join("acp-blind-sandbox");
        let _ = std::fs::create_dir_all(&blind_cwd);
        // Zero raw-DB MCP servers mounted in Blind Drill sandbox -> 0% chance of leaking ticker identity!
        let agent_blind_acp_worker = Arc::new(sumi_agent_acp::PooledAgyAcpWorker::new(
            blind_cwd,
            Vec::new(),
        ));

        Ok(Self {
            market_service,
            market_store,
            workspace,
            data_dir,
            config_dir,
            offline_mode: AtomicBool::new(false),
            alert_seq: AtomicU64::new(1),
            bar_updates_tx,
            bar_streams: Mutex::new(HashMap::new()),
            bar_stream_generations: Mutex::new(HashMap::new()),
            quote_stream: Mutex::new(None),
            replay: Mutex::new(None),
            broker: Mutex::new(PaperBrokerRuntime::default()),
            replay_broker: Mutex::new(PaperBrokerRuntime::default()),
            analog_bank: std::sync::RwLock::new(None),
            analog_build_lock: Mutex::new(()),
            eod_sync_lock: tokio::sync::Mutex::new(()),
            analog_cache_epoch: AtomicU64::new(1),
            screener_cache: Arc::new(std::sync::RwLock::new(
                crate::commands::scanner::ScreenerRuntimeCache::default(),
            )),
            pit_tier_cache: sumi_data::PitUniverseTierCache::global(),
            pending_deeplink: std::sync::Mutex::new(None),
            frontend_ready: AtomicBool::new(false),
            agent_acp_worker,
            agent_blind_acp_worker,
            resolved_sumi_mcp_bin,
            active_checkpoint_turn_ids: Arc::new(std::sync::Mutex::new(HashSet::new())),
        })
    }

    /// Invalidates the cached `AnalogMemoryBank` so the next `compute_analog_cone` call rebuilds
    /// cleanly from the updated `SqliteMarketStore` (e.g. after `import_cafef_dir`).
    pub fn invalidate_analog_memory_bank(&self) {
        self.analog_cache_epoch.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut guard) = self.analog_bank.write() {
            *guard = None;
        }
        if let Ok(mut guard) = self.screener_cache.write() {
            guard.clear();
        }
        bump_rrg_cache_epoch();
    }

    /// Returns a type-erased closure clearing `screener_cache` without coupling sibling command
    /// modules (such as `autonomous_inspector`) to `commands::scanner::ScreenerRuntimeCache`.
    #[must_use]
    pub fn screener_cache_clearer(&self) -> Arc<dyn Fn() + Send + Sync> {
        let sc = Arc::clone(&self.screener_cache);
        Arc::new(move || {
            if let Ok(mut g) = sc.write() {
                g.clear();
            }
        })
    }

    pub fn active_market_service(&self) -> MarketDataService<TradingViewFeed> {
        let offline = self.offline_mode.load(Ordering::Relaxed);
        self.market_service.with_offline_mode(offline)
    }

    pub fn set_offline(&self, offline: bool) {
        self.offline_mode.store(offline, Ordering::Relaxed);
    }

    pub fn is_offline(&self) -> bool {
        self.offline_mode.load(Ordering::Relaxed)
    }
}

/// Collects candidate local ancestor directories from `current_dir()` and `current_exe()` for
/// optional cold-start seeding (never overrides canonical OS data directories).
pub fn workspace_ancestor_dirs() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(4) {
            let p = anc.to_path_buf();
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().skip(1).take(7) {
            let p = anc.to_path_buf();
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    roots
}

/// Resolves canonical cross-platform paths for `sumi_market.db` and `sumi_workspace.db`
/// (`~/.local/share/sumi/` on macOS/Linux, `%LOCALAPPDATA%\sumi\` on Windows, or `SUMI_DATA_DIR`).
/// Explicit file overrides via `SUMI_MARKET_DB` and `SUMI_WORKSPACE_DB` take highest precedence
/// (consistent with `sumi-cli` and `WINDOWS_INSTALL_AND_SYNC_GUIDE.md`).
///
/// On first v3.0 launch, automatically and non-destructively migrates any existing v2.x databases
/// from legacy OS app support folders (`~/Library/Application Support/com.sumi.supercharts/`,
/// `%APPDATA%\com.sumi.supercharts\`, or the passed `legacy_app_data_dir`) using SQLite's WAL-safe
/// Online Backup API with SHA-256 verification. Never deletes legacy files.
pub fn resolve_database_paths(legacy_app_data_dir: Option<PathBuf>) -> (PathBuf, PathBuf) {
    let env_market = std::env::var("SUMI_MARKET_DB")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let env_workspace = std::env::var("SUMI_WORKSPACE_DB")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let target_dir = sumi_data_dir();
    if env_market.is_none() || env_workspace.is_none() {
        let _ = migrate_legacy_databases_into(&target_dir, legacy_app_data_dir.as_deref());
    }
    (
        env_market.unwrap_or_else(|| target_dir.join("sumi_market.db")),
        env_workspace.unwrap_or_else(|| target_dir.join("sumi_workspace.db")),
    )
}

/// Performs non-destructive WAL-safe SQLite migration from legacy v2.x directories into `target_dir`.
pub fn migrate_legacy_databases_into(
    target_dir: &Path,
    extra_legacy_dir: Option<&Path>,
) -> Option<V3MigrationBundleReceipt> {
    let target_market = target_dir.join("sumi_market.db");
    let target_workspace = target_dir.join("sumi_workspace.db");
    if target_market.is_file() && target_workspace.is_file() {
        return None;
    }

    let mut legacy_candidates = Vec::new();
    if let Some(extra) = extra_legacy_dir
        && extra != target_dir
    {
        legacy_candidates.push(extra.to_path_buf());
    }
    for dir in legacy_sumi_app_data_dirs() {
        if dir != target_dir && !legacy_candidates.contains(&dir) {
            legacy_candidates.push(dir);
        }
    }

    let mut market_receipt = None;
    let mut workspace_receipt = None;

    if !target_market.is_file() {
        for cand_dir in &legacy_candidates {
            let src = cand_dir.join("sumi_market.db");
            if src.is_file() {
                match sqlite_backup_atomic(&src, &target_market) {
                    Ok(rec) => {
                        info!(
                            src = %src.display(),
                            dst = %target_market.display(),
                            bytes = rec.target_bytes,
                            sha256 = %rec.target_sha256,
                            "migrated legacy sumi_market.db non-destructively to canonical SUMI_DATA_DIR"
                        );
                        market_receipt = Some(rec);
                        break;
                    }
                    Err(err) => {
                        warn!(src = %src.display(), error = %err, "legacy market DB migration attempt failed");
                    }
                }
            }
        }
    }

    if !target_workspace.is_file() {
        for cand_dir in &legacy_candidates {
            let src = cand_dir.join("sumi_workspace.db");
            if src.is_file() {
                match sqlite_backup_atomic(&src, &target_workspace) {
                    Ok(rec) => {
                        info!(
                            src = %src.display(),
                            dst = %target_workspace.display(),
                            bytes = rec.target_bytes,
                            sha256 = %rec.target_sha256,
                            "migrated legacy sumi_workspace.db non-destructively to canonical SUMI_DATA_DIR"
                        );
                        workspace_receipt = Some(rec);
                        break;
                    }
                    Err(err) => {
                        warn!(src = %src.display(), error = %err, "legacy workspace DB migration attempt failed");
                    }
                }
            }
        }
    }

    if market_receipt.is_some() || workspace_receipt.is_some() {
        let bundle = V3MigrationBundleReceipt {
            schema_version: "sumi_v3_migration_receipt_v1".to_owned(),
            market_db: market_receipt,
            workspace_db: workspace_receipt,
        };
        let receipt_path = target_dir.join(".migration_v3_receipt.json");
        if let Ok(json) = serde_json::to_vec_pretty(&bundle) {
            let _ = std::fs::write(&receipt_path, json);
        }
        return Some(bundle);
    }

    None
}

/// Collects candidate cold-start seed roots strictly from explicit env overrides (`SUMI_SEED_DIR`),
/// packaged bundle `Resources/`, or active working tree (0% hardcoded personal user paths).
fn seed_candidate_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !roots.contains(&p) {
            roots.push(p);
        }
    };

    if let Ok(explicit) = std::env::var("SUMI_SEED_DIR")
        && !explicit.trim().is_empty()
    {
        push_unique(PathBuf::from(explicit.trim()));
    }

    // macOS bundle Resources directory: `<App>.app/Contents/MacOS/sumi-desktop` -> `../Resources`
    // Windows portable directory: `<Portable>/sumi-desktop.exe` -> `<Portable>/seed`
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        push_unique(exe_dir.to_path_buf());
        push_unique(exe_dir.join("seed"));
        push_unique(exe_dir.join("data"));
        if let Some(contents_dir) = exe_dir.parent() {
            push_unique(contents_dir.join("Resources"));
            push_unique(contents_dir.join("Resources").join("data"));
        }
    }

    for anc in workspace_ancestor_dirs() {
        push_unique(anc);
    }

    if let Some(ws_root) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .filter(|p| p.is_dir())
    {
        push_unique(ws_root.to_path_buf());
    }

    roots
}

/// On a truly empty Clean-Slate install (`total_symbols < 100`), optionally hydrates from a
/// co-located seed SQLite DB or CafeF CSV directory if present (never required on Clean-Slate
/// Windows PCs, which hydrate directly via Yumeko Read-Only + TradingView Catalog/EOD sync!).
fn maybe_auto_seed_cafef(market_store: &SqliteMarketStore) {
    let roots = seed_candidate_roots();
    maybe_auto_seed_cafef_from_roots(market_store, &roots, 1_000_000);
}

fn maybe_auto_seed_pit_bctc_csv_from_roots(market_store: &SqliteMarketStore, roots: &[PathBuf]) {
    if market_store.count_pit_quarterly_fundamentals().unwrap_or(0) > 0
        && market_store
            .count_pit_fundamentals_with_dilution()
            .unwrap_or(0)
            > 0
        && market_store
            .count_pit_fundamentals_with_raw_vas()
            .unwrap_or(0)
            > 0
    {
        return;
    }
    for root in roots {
        for rel in [
            "data/raw/bctc/vn_pit_quarterly_bctc_2005_2026.csv",
            "bctc/vn_pit_quarterly_bctc_2005_2026.csv",
            "vn_pit_quarterly_bctc_2005_2026.csv",
        ] {
            let csv_candidate = root.join(rel);
            if !csv_candidate.is_file() {
                continue;
            }
            match sumi_data::import_pit_bctc_csv_to_store(&csv_candidate, market_store) {
                Ok(summary) if summary.db_rows_upserted > 0 => {
                    info!(
                        csv = %csv_candidate.display(),
                        upserted = summary.db_rows_upserted,
                        symbols = summary.distinct_symbols,
                        "auto-seeded PIT quarterly fundamentals into SUMI_DATA_DIR market store"
                    );
                    return;
                }
                Ok(_) => {}
                Err(err) => {
                    warn!(
                        csv = %csv_candidate.display(),
                        error = %err,
                        "failed auto-seeding PIT BCTC CSV; trying next candidate"
                    );
                }
            }
        }
    }
}

fn maybe_auto_seed_cafef_from_roots(
    market_store: &SqliteMarketStore,
    roots: &[PathBuf],
    min_seed_db_bytes: u64,
) {
    let symbol_count = market_store.stats().map(|s| s.total_symbols).unwrap_or(0);

    if symbol_count >= 100 {
        let cur_unadj_count = market_store
            .count_series_by_adjustment(sumi_data::Adjustment::Unadjusted)
            .unwrap_or(0);

        // Chặng 1 & Chặng 2B: If a newer/more complete seed SQLite DB (e.g. `data/cache/sumi_market.db`
        // containing `HOSE:BSR splits`, delisted `PIT` symbols, or `symbol_pit_quarterly_fundamentals`)
        // has any `1D` series or PIT BCTC records missing from `SUMI_DATA_DIR/sumi_market.db`,
        // idempotently backfill via `INSERT OR IGNORE`!
        for root in roots {
            for rel in ["data/cache/sumi_market.db", "sumi_market.db"] {
                let candidate = root.join(rel);
                if !candidate.exists() || candidate == market_store.path() {
                    continue;
                }
                let Ok(meta) = std::fs::metadata(&candidate) else {
                    continue;
                };
                if meta.len() < min_seed_db_bytes {
                    continue;
                }
                let needs_delta_merge = SqliteMarketStore::open_readonly(&candidate)
                    .ok()
                    .map(|seed_ro| {
                        market_store
                            .has_missing_d1_series_from_seed(&seed_ro)
                            .unwrap_or(false)
                            || market_store
                                .has_missing_pit_fundamentals_from_seed(&seed_ro)
                                .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if needs_delta_merge {
                    match market_store.merge_from_sqlite_path(&candidate) {
                        Ok(inserted) if inserted > 0 => {
                            info!(
                                seed = %candidate.display(),
                                inserted_rows = inserted,
                                "auto-synced missing 1D series / PIT quarterly fundamentals from seed SQLite DB"
                            );
                            maybe_auto_seed_pit_bctc_csv_from_roots(market_store, roots);
                            let _ = market_store.consolidate_migrated_vn_venues(None);
                            return;
                        }
                        Ok(_) => {}
                        Err(err) => {
                            warn!(
                                seed = %candidate.display(),
                                error = %err,
                                "failed incremental merge from seed SQLite DB"
                            );
                        }
                    }
                }
            }
        }

        // Milestone M1: Even if `Splits` was already seeded earlier, ensure `Adjustment::Unadjusted`
        // (`CafeF Raw`) is present (`>= 50` series) for historical `Trà đá (< 10,000 VND)` face-value filtering!
        if cur_unadj_count < 50 {
            let importer = CafeFImporter::default();
            for root in roots {
                for rel in ["data/raw/cafef", "cafef"] {
                    let candidate = root.join(rel);
                    if let Ok(Some(summary)) =
                        importer.ensure_raw_unadjusted_in_store(&candidate, market_store, 50)
                    {
                        info!(
                            dir = %candidate.display(),
                            raw_series = summary.total_series,
                            raw_bars = summary.total_bars_written,
                            "auto-backfilled missing CafeF Raw (Unadjusted) face-value series"
                        );
                        break;
                    }
                }
            }
        }
        maybe_auto_seed_pit_bctc_csv_from_roots(market_store, roots);
        let _ = market_store.consolidate_migrated_vn_venues(None);
        return;
    }

    // 1. Prefer merging an already-seeded SQLite market DB (instant ~300ms for 473 symbols / 950k bars).
    for root in roots {
        for rel in ["data/cache/sumi_market.db", "sumi_market.db"] {
            let candidate = root.join(rel);
            if !candidate.exists() || candidate == market_store.path() {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&candidate) else {
                continue;
            };
            if meta.len() < min_seed_db_bytes {
                continue;
            }
            match market_store.merge_from_sqlite_path(&candidate) {
                Ok(inserted) if inserted > 0 => {
                    info!(
                        seed = %candidate.display(),
                        inserted_bars = inserted,
                        "auto-merged seeded SQLite market history into canonical SUMI_DATA_DIR database"
                    );
                    maybe_auto_seed_pit_bctc_csv_from_roots(market_store, roots);
                    let _ = market_store.consolidate_migrated_vn_venues(None);
                    return;
                }
                Ok(_) => {}
                Err(err) => {
                    warn!(
                        seed = %candidate.display(),
                        error = %err,
                        "failed to merge seeded SQLite database; trying next candidate"
                    );
                }
            }
        }
    }

    // 2. Fallback: import CafeF CSV archives directly if present.
    for root in roots {
        for rel in ["data/raw/cafef", "cafef"] {
            let candidate = root.join(rel);
            let has_csv = std::fs::read_dir(&candidate)
                .ok()
                .map(|entries| {
                    entries.flatten().any(|e| {
                        e.path()
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
                    })
                })
                .unwrap_or(false);
            if has_csv {
                info!(dir = %candidate.display(), "cold-start SQLite sparse; auto-seeding CafeF CSV directory");
                let importer = CafeFImporter::new(CafeFImportConfig::default());
                if let Ok(summary) = importer.import_dir(&candidate, market_store) {
                    info!(
                        symbols = summary.distinct_symbols,
                        bars = summary.total_bars_written,
                        "completed automatic cold-start CafeF seed"
                    );
                }
                maybe_auto_seed_pit_bctc_csv_from_roots(market_store, roots);
                return;
            }
        }
    }
    maybe_auto_seed_pit_bctc_csv_from_roots(market_store, roots);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_05_resolve_sumi_mcp_executable_finds_real_or_env_binary() {
        let resolved = resolve_sumi_mcp_executable();
        let file_name = resolved
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        assert!(
            file_name == "sumi" || file_name == "sumi.exe",
            "Resolved binary must be named `sumi` / `sumi.exe`, got {:?}",
            resolved
        );
        // When `sumi` has been built in the cargo target directory, `resolve_sumi_mcp_executable`
        // MUST locate the actual executable file on disk rather than falling back to bare `"sumi"`!
        if let Ok(exe) = std::env::current_exe()
            && let Some(parent) = exe.parent().and_then(Path::parent)
            && parent.join(file_name).is_file()
        {
            assert!(
                resolved.is_file(),
                "Expected resolve_sumi_mcp_executable() to locate built sibling binary, got {:?}",
                resolved
            );
        }
    }

    #[test]
    fn auto_seed_cafef_backfills_missing_hose_bsr_splits_idempotently_when_over_100_symbols() {
        let tmp = tempfile::TempDir::new().expect("tempdir");
        let app_db_path = tmp.path().join("app_market.db");
        let seed_root = tmp.path().join("seed_root");
        let seed_cache_dir = seed_root.join("data/cache");
        std::fs::create_dir_all(&seed_cache_dir).expect("seed dir");
        let seed_db_path = seed_cache_dir.join("sumi_market.db");

        let app_store = SqliteMarketStore::open(&app_db_path).expect("app store");
        let seed_store = SqliteMarketStore::open(&seed_db_path).expect("seed store");

        // Populate 105 symbols in both `app_store` and `seed_store` so `symbol_count >= 100`
        let base_ts = 1_700_000_000_000_i64;
        for i in 0..105 {
            let sym_code = format!("S{i:03}");
            let resolved =
                sumi_data::ResolvedSymbol::from_cafef_vn_ticker("HOSE", &sym_code, false);
            app_store.upsert_symbol(&resolved).unwrap();
            seed_store.upsert_symbol(&resolved).unwrap();
            let key = sumi_data::SeriesKey::new(
                &sumi_data::SymbolKey::new("HOSE", &sym_code).unwrap(),
                sumi_data::Interval::D1,
                sumi_data::Adjustment::Splits,
            );
            let bar = sumi_data::OhlcvBar::new(
                base_ts, 20_000.0, 20_500.0, 19_800.0, 20_200.0, 100_000.0,
            );
            app_store
                .upsert_bars(&key, &[bar], "cafef", Some(true))
                .unwrap();
            seed_store
                .upsert_bars(&key, &[bar], "cafef", Some(true))
                .unwrap();
        }

        // Give `app_store` extra `15m` intraday and live symbols so its raw `series_meta` `Splits`
        // count (110) EXCEEDS `seed_store` (106) while still missing `HOSE:BSR` (`1D`, `splits`)!
        for m in 0..5 {
            let iv_key = sumi_data::SeriesKey::new(
                &sumi_data::SymbolKey::new("HOSE", format!("S{m:03}")).unwrap(),
                sumi_data::Interval::M15,
                sumi_data::Adjustment::Splits,
            );
            let bar =
                sumi_data::OhlcvBar::new(base_ts, 20_000.0, 20_500.0, 19_800.0, 20_200.0, 15_000.0);
            app_store
                .upsert_bars(&iv_key, &[bar], "tradingview", Some(false))
                .unwrap();
        }

        // `seed_store` additionally has `HOSE:BSR` (`splits`) which `app_store` is missing!
        let bsr_sym = sumi_data::SymbolKey::new("HOSE", "BSR").unwrap();
        seed_store
            .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                "HOSE", "BSR", false,
            ))
            .unwrap();
        let bsr_splits = sumi_data::SeriesKey::new(
            &bsr_sym,
            sumi_data::Interval::D1,
            sumi_data::Adjustment::Splits,
        );
        let bsr_bars = vec![
            sumi_data::OhlcvBar::new(base_ts, 18_500.0, 19_100.0, 18_300.0, 19_000.0, 4_500_000.0),
            sumi_data::OhlcvBar::new(
                base_ts + 86_400_000,
                19_000.0,
                19_600.0,
                18_900.0,
                19_400.0,
                5_200_000.0,
            ),
        ];
        seed_store
            .upsert_bars(&bsr_splits, &bsr_bars, "cafef", Some(true))
            .unwrap();
        drop(seed_store);

        assert_eq!(
            app_store
                .query_bars(&bsr_splits, sumi_data::BarQueryMode::Init, 100)
                .unwrap()
                .bars
                .len(),
            0
        );

        let roots = vec![seed_root];
        maybe_auto_seed_cafef_from_roots(&app_store, &roots, 1_024);

        let synced_bsr = app_store
            .query_bars(&bsr_splits, sumi_data::BarQueryMode::Init, 100)
            .unwrap()
            .bars;
        assert_eq!(
            synced_bsr.len(),
            2,
            "Missing HOSE:BSR splits series must be backfilled automatically even when symbol_count >= 100"
        );

        // Second invocation must be 100% idempotent (0 duplicate bars)
        maybe_auto_seed_cafef_from_roots(&app_store, &roots, 1_024);
        assert_eq!(
            app_store
                .query_bars(&bsr_splits, sumi_data::BarQueryMode::Init, 100)
                .unwrap()
                .bars
                .len(),
            2
        );

        // Chặng 2B: Even when all OHLCV series already match (`0` missing bars), adding PIT quarterly
        // fundamentals to `seed_store` auto-hydrates `app_store` on next Desktop startup!
        let seed_store_2 = SqliteMarketStore::open(&seed_db_path).expect("reopen seed store");
        seed_store_2
            .upsert_pit_quarterly_fundamentals(&[sumi_data::PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: "BSR".to_owned(),
                fiscal_year: 2024,
                fiscal_quarter: 3,
                fye_month: Some(12),
                period_end_ms: 1_727_654_400_000,
                published_at_ms: None,
                public_visible_ts_ms: 0,
                eps_ttm: Some(2_400.0),
                eps_yoy_pct: Some(18.5),
                roe_pct: Some(14.2),
                net_profit_yoy_pct: Some(18.5),
                dilution_pct: Some(0.0),
                source: "unit_test".to_owned(),
                updated_at_ms: 1_727_654_400_000,
            }])
            .unwrap();
        drop(seed_store_2);

        assert_eq!(app_store.count_pit_quarterly_fundamentals().unwrap(), 0);
        maybe_auto_seed_cafef_from_roots(&app_store, &roots, 1_024);
        assert_eq!(
            app_store.count_pit_quarterly_fundamentals().unwrap(),
            1,
            "Desktop startup must auto-seed missing PIT quarterly fundamentals from seed DB"
        );
    }

    #[test]
    fn v432_resolve_effective_state_data_dir_honors_sumi_data_dir_when_market_db_is_separate() {
        let tmp = tempfile::tempdir().unwrap();
        let custom_data = tmp.path().join("custom_sumi_data");
        let ext_market = tmp.path().join("ext_ssd").join("sumi_market.db");
        let default_data = tmp.path().join("default_share_sumi");
        let ws_in_default = default_data.join("workspace.db");

        // 1. Explicit `SUMI_DATA_DIR` wins even when `SUMI_MARKET_DB` is in a separate folder
        assert_eq!(
            resolve_effective_state_data_dir_with_env(
                &ext_market,
                &ws_in_default,
                Some(&custom_data),
                &default_data,
            ),
            custom_data
        );

        // 2. Unset `SUMI_DATA_DIR` + separate `SUMI_MARKET_DB` falls back to `default_data_dir` (never `ext_ssd`!)
        assert_eq!(
            resolve_effective_state_data_dir_with_env(
                &ext_market,
                &ws_in_default,
                None,
                &default_data,
            ),
            default_data
        );

        // 3. Unset `SUMI_DATA_DIR` + co-located TempDir `m.db` & `w.db` preserves isolated `TempDir` parent
        let iso_dir = tmp.path().join("iso_test");
        assert_eq!(
            resolve_effective_state_data_dir_with_env(
                &iso_dir.join("m.db"),
                &iso_dir.join("w.db"),
                None,
                &default_data,
            ),
            iso_dir
        );
    }

    #[test]
    fn v44_cleanup_orphan_zero_byte_root_agent_memory_sqlite_preserves_nonzero_and_agent_brain() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path();
        let brain_dir = data_dir.join("agent_brain");
        std::fs::create_dir_all(&brain_dir).unwrap();

        let brain_zero = brain_dir.join("sumi_agent_memory.sqlite");
        std::fs::write(&brain_zero, b"").unwrap();
        let root_orphan = data_dir.join("sumi_agent_memory.sqlite");
        std::fs::write(&root_orphan, b"").unwrap();

        assert!(cleanup_orphan_zero_byte_root_agent_memory_sqlite(data_dir));
        assert!(!root_orphan.exists(), "0-byte root orphan must be removed");
        assert!(
            brain_zero.exists(),
            "agent_brain/sumi_agent_memory.sqlite must NEVER be touched even when 0 bytes"
        );

        // Non-zero root file must NEVER be deleted
        std::fs::write(&root_orphan, b"SQLite format 3\0").unwrap();
        assert!(!cleanup_orphan_zero_byte_root_agent_memory_sqlite(data_dir));
        assert!(root_orphan.is_file());
    }
}
