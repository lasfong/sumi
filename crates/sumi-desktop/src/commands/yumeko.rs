use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use sumi_core::indicators::{
    NATIVE_BB_V41_ALPHA_DEMAND, compute_sumi_native_bb_v41_with_benchmark,
};
use sumi_core::model::Candle;
use sumi_core::scanner::MarketExposureCeiling;
use sumi_data::{Adjustment, BarQueryMode, Interval, SeriesKey, SymbolKey};
use sumi_yumeko_bridge::{
    BlackboxCalibrationReportDto, CorporateSafetyAuditDto, DivisionSymbolEntryDto,
    ExportedVerdictListItem, ExportedVerdictReceipt, Kt01AfcSummary, NativeBbV41ChartPointDto,
    QmvRealChartSeriesDto, ResearchExportVerificationDto, TopDownSymbolContextDto,
    Vm01MarketContextDto, YumekoBridgeStatus, YumekoReadOnlyBridge,
    evaluate_kt01_gate_with_store_and_pit_context, export_kt01_verdict_to_disk,
    list_exported_verdicts,
};
use tauri::State;

use crate::commands::analog_cone::compute_analog_cone;
use crate::deeplink::{YumekoLaunchResultDto, launch_or_focus_yumeko, normalize_plain_symbol};
use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;

/// Inspects read-only Yumeko v3.0 SQLite availability, latest `as_of` dates, and cluster counts.
#[tauri::command]
pub async fn yumeko_get_bridge_status() -> DesktopResult<YumekoBridgeStatus> {
    tokio::task::spawn_blocking(|| {
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .get_status()
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

fn empty_blind_topdown_context(as_of: Option<String>) -> TopDownSymbolContextDto {
    TopDownSymbolContextDto {
        symbol: "BLIND".to_owned(),
        requested_as_of: as_of,
        effective_as_of: None,
        bridge_available: false,
        flow_provenance: "blind_normalized".to_owned(),
        vm01_market: Vm01MarketContextDto {
            effective_as_of: None,
            market_sentiment: None,
            market_bbm_05: None,
            market_bbm_20: None,
            market_bbmz_05: None,
            market_bbmz_20: None,
            market_foreign_net_value: None,
            top_sectors: Vec::new(),
            macro_highlights: Vec::new(),
        },
        hp01_blackbox: None,
        dn01_valuations: Vec::new(),
        dm01_real_holding: None,
        dm01_yumeko_watchlist: None,
        episodic_theses: Vec::new(),
        dnse_pit_available: false,
        dn01_safety_audit: None,
        active_weekly_scenario_plan: None,
        gaps: Vec::new(),
    }
}

const MAX_HYDRATED_TOPDOWN_LRU_ENTRIES: usize = 36;
const MAX_HYDRATED_QMV_SERIES_LRU_ENTRIES: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CmdSqliteStamp {
    path_or_mem: String,
    db_len: u64,
    db_mtime_ns: u128,
    wal_len: u64,
    wal_mtime_ns: u128,
    hdr_sig: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct HydratedYumekoLruKey {
    bridge_sig: Option<CmdSqliteStamp>,
    shared_sig: Option<CmdSqliteStamp>,
    market_db_sig: CmdSqliteStamp,
    aux_sig: u128,
    canonical_ticker: String,
    interval: &'static str,
    effective_as_of: Option<String>,
}

struct BoundedCmdLru<V> {
    cap: usize,
    order: VecDeque<HydratedYumekoLruKey>,
    map: HashMap<HydratedYumekoLruKey, V>,
}

impl<V: Clone> BoundedCmdLru<V> {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            order: VecDeque::with_capacity(cap),
            map: HashMap::with_capacity(cap),
        }
    }

    fn get(&mut self, key: &HydratedYumekoLruKey) -> Option<V> {
        let hit = self.map.get(key)?.clone();
        if self.order.back() != Some(key)
            && let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
        Some(hit)
    }

    fn insert(&mut self, key: HydratedYumekoLruKey, val: V) {
        if self.map.contains_key(&key) {
            self.map.insert(key.clone(), val);
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
            self.order.push_back(key);
            return;
        }
        while self.map.len() >= self.cap {
            let Some(evict) = self.order.pop_front() else {
                self.map.clear();
                break;
            };
            self.map.remove(&evict);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }

    fn clear_and_shrink(&mut self) {
        self.order.clear();
        self.order.shrink_to_fit();
        self.map.clear();
        self.map.shrink_to_fit();
    }
}

#[derive(Debug, Clone)]
pub struct CachedJson<T> {
    inner: std::sync::Arc<T>,
    raw_str: std::sync::Arc<OnceLock<String>>,
    raw_json: std::sync::Arc<OnceLock<Box<serde_json::value::RawValue>>>,
}

impl<T: serde::Serialize> CachedJson<T> {
    pub fn from_value(val: T) -> DesktopResult<Self> {
        Ok(Self {
            inner: std::sync::Arc::new(val),
            raw_str: std::sync::Arc::new(OnceLock::new()),
            raw_json: std::sync::Arc::new(OnceLock::new()),
        })
    }

    pub fn from_value_with_json(val: T, precomputed_json: String) -> Self {
        let raw_str = OnceLock::new();
        let _ = raw_str.set(precomputed_json);
        Self {
            inner: std::sync::Arc::new(val),
            raw_str: std::sync::Arc::new(raw_str),
            raw_json: std::sync::Arc::new(OnceLock::new()),
        }
    }

    #[must_use]
    pub fn as_inner(&self) -> &T {
        &self.inner
    }

    fn ensure_raw_str(&self) -> Result<&str, String> {
        if let Some(hit) = self.raw_str.get() {
            return Ok(hit.as_str());
        }
        let json_str = serde_json::to_string(self.inner.as_ref()).map_err(|e| e.to_string())?;
        let _ = self.raw_str.set(json_str);
        self.raw_str
            .get()
            .map(String::as_str)
            .ok_or_else(|| "CachedJson raw_str initialization failed".to_owned())
    }

    fn ensure_raw_json(&self) -> Result<&serde_json::value::RawValue, String> {
        if let Some(hit) = self.raw_json.get() {
            return Ok(hit.as_ref());
        }
        let s = self.ensure_raw_str()?.to_owned();
        let raw = serde_json::value::RawValue::from_string(s).map_err(|e| e.to_string())?;
        let _ = self.raw_json.set(raw);
        self.raw_json
            .get()
            .map(AsRef::as_ref)
            .ok_or_else(|| "CachedJson OnceLock initialization failed".to_owned())
    }

    #[must_use]
    pub fn raw_json_str(&self) -> &str {
        self.ensure_raw_str().unwrap_or("null")
    }
}

impl<T> std::ops::Deref for CachedJson<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl<T> AsRef<T> for CachedJson<T> {
    fn as_ref(&self) -> &T {
        &self.inner
    }
}

impl<T: serde::Serialize> serde::Serialize for CachedJson<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let raw = self.ensure_raw_json().map_err(serde::ser::Error::custom)?;
        raw.serialize(serializer)
    }
}

fn hydrated_topdown_lru() -> &'static Mutex<BoundedCmdLru<TopDownSymbolContextDto>> {
    static CACHE: OnceLock<Mutex<BoundedCmdLru<TopDownSymbolContextDto>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCmdLru::new(MAX_HYDRATED_TOPDOWN_LRU_ENTRIES)))
}

fn hydrated_qmv_series_lru() -> &'static Mutex<BoundedCmdLru<CachedJson<QmvRealChartSeriesDto>>> {
    static CACHE: OnceLock<Mutex<BoundedCmdLru<CachedJson<QmvRealChartSeriesDto>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCmdLru::new(MAX_HYDRATED_QMV_SERIES_LRU_ENTRIES)))
}

type VniGearboxCacheKey = (CmdSqliteStamp, Option<i64>, u128);
type VniGearboxCacheVal = (
    std::sync::Arc<Vec<Candle>>,
    sumi_core::indicators::MarketSlotGearboxSnapshot,
);

fn cached_vni_gearbox_lru() -> &'static Mutex<Vec<(VniGearboxCacheKey, VniGearboxCacheVal)>> {
    static CACHE: OnceLock<Mutex<Vec<(VniGearboxCacheKey, VniGearboxCacheVal)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::with_capacity(4)))
}

/// Evicts and shrinks all hydrated Yumeko Top-Down, QMV Chart Series, and `HOSE:VNINDEX`
/// gearbox RAM caches before full-market 16-year simulations (`[P0-08]`).
pub fn clear_hydrated_yumeko_lrus() {
    if let Ok(mut guard) = hydrated_topdown_lru().lock() {
        guard.clear_and_shrink();
    }
    if let Ok(mut guard) = hydrated_qmv_series_lru().lock() {
        guard.clear_and_shrink();
    }
    if let Ok(mut guard) = cached_vni_gearbox_lru().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

fn fnv1a64(mut acc: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        acc ^= u64::from(b);
        acc = acc.wrapping_mul(0x0000_0100_0000_01B3);
    }
    acc
}

fn compute_cmd_sqlite_stamp(path: &Path) -> Option<CmdSqliteStamp> {
    type StampCacheEntry = (u64, std::time::Instant, Option<CmdSqliteStamp>);
    static STAMP_CACHE: OnceLock<Mutex<HashMap<PathBuf, StampCacheEntry>>> = OnceLock::new();

    let write_epoch = sumi_data::local_market_write_epoch();
    let cache = STAMP_CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(16)));
    if let Ok(guard) = cache.lock()
        && let Some((ep, ts, ref cached)) = guard.get(path).cloned()
        && ep == write_epoch
        && ts.elapsed() <= std::time::Duration::from_millis(250)
    {
        return cached.clone();
    }

    let computed = compute_cmd_sqlite_stamp_uncached(path);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 64 && !guard.contains_key(path) {
            guard.clear();
        }
        guard.insert(
            path.to_path_buf(),
            (write_epoch, std::time::Instant::now(), computed.clone()),
        );
    }
    computed
}

fn compute_cmd_sqlite_stamp_uncached(path: &Path) -> Option<CmdSqliteStamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let db_len = meta.len();
    let db_mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let mut wal_os = path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_path = PathBuf::from(wal_os);
    let (wal_len, wal_mtime_ns) = match std::fs::metadata(&wal_path) {
        Ok(wm) if wm.is_file() => (
            wm.len(),
            wm.modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos()),
        ),
        _ => (0, 0),
    };
    let mut sig = 0xCBF2_9CE4_8422_2325_u64;
    if db_len >= 48
        && let Ok(mut f) = std::fs::File::open(path)
        && f.seek(SeekFrom::Start(24)).is_ok()
    {
        let mut hdr = [0u8; 24];
        if f.read_exact(&mut hdr).is_ok() {
            sig = fnv1a64(sig, &hdr);
        }
    }
    if wal_len >= 32
        && let Ok(mut wf) = std::fs::File::open(&wal_path)
    {
        let mut whdr = [0u8; 32];
        if wf.read_exact(&mut whdr).is_ok() {
            sig = fnv1a64(sig, &whdr[16..32]);
        }
        if wal_len >= 56 && wf.seek(SeekFrom::End(-24)).is_ok() {
            let mut wtail = [0u8; 24];
            if wf.read_exact(&mut wtail).is_ok() {
                sig = fnv1a64(sig, &wtail);
            }
        }
    }
    Some(CmdSqliteStamp {
        path_or_mem: path.to_string_lossy().into_owned(),
        db_len,
        db_mtime_ns,
        wal_len,
        wal_mtime_ns,
        hdr_sig: sig,
    })
}

fn compute_market_store_stamp(store: &sumi_data::SqliteMarketStore) -> CmdSqliteStamp {
    if store.is_in_memory() {
        return CmdSqliteStamp {
            path_or_mem: format!("mem:{}", store.instance_id()),
            db_len: store.total_changes(),
            db_mtime_ns: u128::from(sumi_data::local_market_write_epoch()),
            wal_len: 0,
            wal_mtime_ns: 0,
            hdr_sig: store.total_changes(),
        };
    }
    compute_cmd_sqlite_stamp(store.path()).unwrap_or_else(|| CmdSqliteStamp {
        path_or_mem: store.path().to_string_lossy().into_owned(),
        db_len: 0,
        db_mtime_ns: u128::from(sumi_data::local_market_write_epoch()),
        wal_len: 0,
        wal_mtime_ns: 0,
        hdr_sig: 0,
    })
}

fn compute_shallow_dir_sig(dir: &Path) -> u128 {
    type DirSigCacheEntry = (std::time::Instant, u128);
    static DIR_CACHE: OnceLock<Mutex<HashMap<PathBuf, DirSigCacheEntry>>> = OnceLock::new();

    let cache = DIR_CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(8)));
    if let Ok(guard) = cache.lock()
        && let Some(&(ts, sig)) = guard.get(dir)
        && ts.elapsed() <= std::time::Duration::from_millis(250)
    {
        return sig;
    }
    let sig = compute_shallow_dir_sig_uncached(dir);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 32 && !guard.contains_key(dir) {
            guard.clear();
        }
        guard.insert(dir.to_path_buf(), (std::time::Instant::now(), sig));
    }
    sig
}

fn compute_shallow_dir_sig_uncached(dir: &Path) -> u128 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut max_ns = 0_u128;
    let mut count = 0_u128;
    let mut total_len = 0_u128;
    for ent in rd.flatten() {
        if let Ok(m) = ent.metadata()
            && m.is_file()
        {
            count += 1;
            total_len = total_len.wrapping_add(u128::from(m.len()));
            let ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |dur| dur.as_nanos());
            if ns > max_ns {
                max_ns = ns;
            }
        }
    }
    max_ns ^ (count << 64) ^ (total_len << 32)
}

/// Hydrates 59-column PIT BCTC quarterly valuations & corporate safety audit from Sumi's standalone
/// `SqliteMarketStore` (`<= effective_as_of`) onto `TopDownSymbolContextDto` in a single BCTC read pass
/// so `TopDownContextStrip` and `RightWidgetBar` always show `1:1` identical `P/E, P/B` without false
/// `dn01_valuation_missing` gaps (`[P0-PERF-02]`).
fn prehydrate_topdown_dn01_from_market_store(
    market_store: &sumi_data::SqliteMarketStore,
    ticker: &str,
    effective_as_of: Option<&str>,
) -> Option<(
    Vec<sumi_yumeko_bridge::ValuationQuarterDto>,
    Option<sumi_yumeko_bridge::CorporateSafetyAuditDto>,
)> {
    let resolved_sym_opt = SymbolKey::parse(ticker).ok().or_else(|| {
        let plain = normalize_plain_symbol(ticker);
        (!plain.is_empty()).then(|| {
            sumi_data::personal_gateway::resolve_and_stitch_migrated_vn_symbol(
                &plain,
                Some(market_store),
            )
        })
    });
    let sym_key = resolved_sym_opt?;
    let is_vn_equity = matches!(sym_key.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
        && !sumi_core::forensics::is_non_equity_index_or_derivative(
            &sym_key.symbol,
            &sym_key.to_string(),
        );
    if !is_vn_equity {
        return None;
    }
    sumi_yumeko_bridge::hydrate_symbol_valuations_and_safety_from_market_store_capped(
        market_store,
        &sym_key,
        effective_as_of,
        8,
    )
    .ok()
}

fn apply_prehydrated_dn01_to_topdown_context(
    ctx: &mut TopDownSymbolContextDto,
    prehydrated: Option<(
        Vec<sumi_yumeko_bridge::ValuationQuarterDto>,
        Option<sumi_yumeko_bridge::CorporateSafetyAuditDto>,
    )>,
) {
    let Some((vals, safety_opt)) = prehydrated else {
        return;
    };
    if !vals.is_empty() {
        ctx.dn01_valuations = vals;
        ctx.gaps
            .retain(|g| !g.starts_with("dn01_valuation_missing_for_"));
    }
    if let Some(audit) = safety_opt {
        ctx.dn01_safety_audit = Some(audit);
    }
}

#[allow(dead_code)]
fn hydrate_topdown_context_from_market_store(
    ctx: &mut TopDownSymbolContextDto,
    market_store: &sumi_data::SqliteMarketStore,
    ticker: &str,
    effective_as_of: Option<&str>,
) {
    let pre = prehydrate_topdown_dn01_from_market_store(market_store, ticker, effective_as_of);
    apply_prehydrated_dn01_to_topdown_context(ctx, pre);
}

/// Loads full Top-Down context (`VM01 -> HP01 -> DN01 -> DM01`) for `ticker` at optional PIT `as_of`.
#[tauri::command]
pub async fn yumeko_get_topdown_context(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<TopDownSymbolContextDto> {
    yumeko_get_topdown_context_with_state(&state, ticker, as_of).await
}

pub async fn yumeko_get_topdown_context_with_state(
    state: &AppState,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<TopDownSymbolContextDto> {
    let env_blind = std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    if env_blind || ticker.trim().starts_with("MÃ ẨN") {
        return Ok(empty_blind_topdown_context(as_of));
    }
    let req_clean = as_of
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let (effective_as_of, blind_unrevealed) = {
        let rg = state.replay.lock().await;
        if let Some(rt) = rg.as_ref()
            && rt.controller.is_active()
        {
            if rt
                .blind_drill
                .as_ref()
                .is_some_and(|b| b.enabled && !b.revealed)
            {
                (req_clean, true)
            } else {
                let idx = rt
                    .controller
                    .base_cursor_index
                    .min(rt.base_bars.len().saturating_sub(1));
                let ts_ms = rt
                    .raw_base_bars
                    .as_ref()
                    .and_then(|raw| raw.get(idx))
                    .or_else(|| rt.base_bars.get(idx))
                    .map(|b| b.timestamp);
                let cursor_ymd = ts_ms
                    .and_then(|ms| {
                        let vn_tz = chrono::FixedOffset::east_opt(7 * 3_600)?;
                        chrono::TimeZone::timestamp_millis_opt(&vn_tz, ms).single()
                    })
                    .map(|dt| dt.format("%Y-%m-%d").to_string());
                let clamped = match (req_clean, cursor_ymd) {
                    (Some(r), Some(c)) => Some(if r.as_str() <= c.as_str() { r } else { c }),
                    (None, Some(c)) => Some(c),
                    (r, None) => r,
                };
                (clamped, false)
            }
        } else {
            (req_clean, false)
        }
    };
    if blind_unrevealed {
        return Ok(empty_blind_topdown_context(effective_as_of));
    }

    let data_dir = state.data_dir.clone();
    let market_store = state.market_store.clone();
    let bridge = YumekoReadOnlyBridge::discover_default();
    let canonical_ticker = SymbolKey::parse(&ticker)
        .map(|k| k.ticker())
        .unwrap_or_else(|_| ticker.trim().to_ascii_uppercase());
    let agent_mem_sig = compute_cmd_sqlite_stamp(
        &data_dir
            .join("agent_brain")
            .join("sumi_agent_memory.sqlite"),
    )
    .map_or(0_u128, |st| {
        st.db_mtime_ns ^ (u128::from(st.wal_len) << 64) ^ u128::from(st.hdr_sig)
    });
    let plans_sig = compute_shallow_dir_sig(&data_dir.join("weekly_scenario_plans"));
    let lru_key = HydratedYumekoLruKey {
        bridge_sig: compute_cmd_sqlite_stamp(bridge.sqlite_path()),
        shared_sig: bridge.qmv_shared_path().and_then(compute_cmd_sqlite_stamp),
        market_db_sig: compute_market_store_stamp(&market_store),
        aux_sig: agent_mem_sig ^ plans_sig.rotate_left(17),
        canonical_ticker,
        interval: "1D",
        effective_as_of: effective_as_of.clone(),
    };
    if let Ok(mut guard) = hydrated_topdown_lru().lock()
        && let Some(hit) = guard.get(&lru_key)
    {
        return Ok(hit);
    }

    tokio::task::spawn_blocking(move || {
        let prehydrated = prehydrate_topdown_dn01_from_market_store(
            &market_store,
            &ticker,
            effective_as_of.as_deref(),
        );
        let skip_yumeko_dn01 = prehydrated
            .as_ref()
            .is_some_and(|(vals, safety)| !vals.is_empty() && safety.is_some());
        let mut ctx = bridge
            .load_topdown_context_with_options(
                &ticker,
                effective_as_of.as_deref(),
                skip_yumeko_dn01,
            )
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        if let Some(plan) = sumi_yumeko_bridge::read_weekly_scenario_plan_from_cache_dir(
            &data_dir.join("weekly_scenario_plans"),
            effective_as_of.as_deref(),
        ) {
            ctx.active_weekly_scenario_plan = sumi_yumeko_bridge::merge_best_weekly_scenario_plan(
                ctx.active_weekly_scenario_plan.take(),
                Some(plan),
                effective_as_of.as_deref(),
            );
        }
        apply_prehydrated_dn01_to_topdown_context(&mut ctx, prehydrated);
        if let Ok(mut guard) = hydrated_topdown_lru().lock() {
            guard.insert(lru_key, ctx.clone());
        }
        Ok(ctx)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Loads real QMV Blackbox chart series (`QMV_STOCK_BB`, `QMV_ACTIVE_MONEY`, `QMV_FOREIGN_FLOW`)
/// marked with explicit `sourceProvenance` (`"qmv_real"` when Yumeko rows exist, or
/// `"sumi_native_bb_v41"` hydrated from `1D splits + 1D unadjusted + HOSE:VNINDEX` otherwise).
#[tauri::command]
pub async fn yumeko_get_qmv_series(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<CachedJson<QmvRealChartSeriesDto>> {
    yumeko_get_qmv_series_with_state(&state, ticker, as_of).await
}

pub async fn yumeko_get_qmv_series_with_state(
    state: &AppState,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<CachedJson<QmvRealChartSeriesDto>> {
    if ticker.trim().starts_with("MÃ ẨN") {
        return CachedJson::from_value(QmvRealChartSeriesDto {
            symbol: ticker,
            as_of,
            source_provenance: "blind_normalized".to_owned(),
            is_provider_proprietary: false,
            stock_bb: Vec::new(),
            active_money: Vec::new(),
            foreign_flow: Vec::new(),
            native_bb_v41: Vec::new(),
            market_slot_gearbox: None,
            sumi_v4_signature: Vec::new(),
        });
    }
    let (effective_as_of, blind_unrevealed) = {
        let rg = state.replay.lock().await;
        if let Some(rt) = rg.as_ref()
            && rt.controller.is_active()
        {
            if rt
                .blind_drill
                .as_ref()
                .is_some_and(|b| b.enabled && !b.revealed)
            {
                (as_of, true)
            } else if normalize_plain_symbol(&rt.ticker) == normalize_plain_symbol(&ticker)
                && as_of
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_none()
            {
                let idx = rt
                    .controller
                    .base_cursor_index
                    .min(rt.base_bars.len().saturating_sub(1));
                let ts_ms = rt
                    .raw_base_bars
                    .as_ref()
                    .and_then(|raw| raw.get(idx))
                    .or_else(|| rt.base_bars.get(idx))
                    .map(|b| b.timestamp);
                let inferred = ts_ms
                    .and_then(|ms| {
                        let vn_tz = chrono::FixedOffset::east_opt(7 * 3_600)?;
                        chrono::TimeZone::timestamp_millis_opt(&vn_tz, ms).single()
                    })
                    .map(|dt| dt.format("%Y-%m-%d").to_string());
                (inferred, false)
            } else {
                (as_of, false)
            }
        } else {
            (as_of, false)
        }
    };
    if blind_unrevealed {
        return CachedJson::from_value(QmvRealChartSeriesDto {
            symbol: normalize_plain_symbol(&ticker),
            as_of: effective_as_of,
            source_provenance: "blind_normalized".to_owned(),
            is_provider_proprietary: false,
            stock_bb: Vec::new(),
            active_money: Vec::new(),
            foreign_flow: Vec::new(),
            native_bb_v41: Vec::new(),
            market_slot_gearbox: None,
            sumi_v4_signature: Vec::new(),
        });
    }

    let store = state.market_store.clone();
    let bridge = YumekoReadOnlyBridge::discover_default();
    let canonical_ticker = SymbolKey::parse(&ticker)
        .map(|k| k.ticker())
        .unwrap_or_else(|_| ticker.trim().to_ascii_uppercase());
    let cutoff_ms = effective_as_of
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
    let cached_breadth =
        state.screener_cache.read().ok().and_then(|g| {
            crate::commands::scanner::cached_pit_breadth_above_sma50_pct(&g, cutoff_ms)
        });
    let breadth_sig = cached_breadth.map_or(u128::MAX, |v| u128::from(v.to_bits()));
    let lru_key = HydratedYumekoLruKey {
        bridge_sig: compute_cmd_sqlite_stamp(bridge.sqlite_path()),
        shared_sig: bridge.qmv_shared_path().and_then(compute_cmd_sqlite_stamp),
        market_db_sig: compute_market_store_stamp(&store),
        aux_sig: breadth_sig,
        canonical_ticker,
        interval: "1D",
        effective_as_of: effective_as_of.clone(),
    };
    if let Ok(mut guard) = hydrated_qmv_series_lru().lock()
        && let Some(hit) = guard.get(&lru_key)
    {
        return Ok(hit);
    }

    tokio::task::spawn_blocking(move || {
        let parsed_sym_key = SymbolKey::parse(&ticker).ok();
        let mode = match cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => BarQueryMode::Init,
        };
        let vni_cache_key: VniGearboxCacheKey =
            (lru_key.market_db_sig.clone(), cutoff_ms, breadth_sig);
        let cached_vni_hit: Option<VniGearboxCacheVal> =
            cached_vni_gearbox_lru().lock().ok().and_then(|g| {
                g.iter()
                    .find(|(k, _)| k == &vni_cache_key)
                    .map(|(_, v)| v.clone())
            });

        #[cfg(test)]
        let mut _el_br = 0_u128;
        #[cfg(test)]
        let mut _el_sql = 0_u128;
        #[cfg(test)]
        let mut _el_nb = 0_u128;
        #[cfg(test)]
        let mut _el_sig = 0_u128;

        fn compute_mapped_nb_and_raw(
            adj_ref: &[Candle],
            unadj_opt: Option<&[Candle]>,
            vni_opt: Option<&[Candle]>,
        ) -> (
            Vec<NativeBbV41ChartPointDto>,
            Option<Box<serde_json::value::RawValue>>,
        ) {
            const VN_UTC_PLUS_7_MS: i64 = 7 * 3_600_000;
            let nb = compute_sumi_native_bb_v41_with_benchmark(
                adj_ref,
                unadj_opt,
                vni_opt,
                NATIVE_BB_V41_ALPHA_DEMAND,
            );
            let mapped_nb: Vec<NativeBbV41ChartPointDto> = nb
                .bars
                .into_iter()
                .map(|pt| {
                    let ts_ms = pt.timestamp.saturating_mul(1_000);
                    let date = sumi_data::format_ymd_utc(ts_ms.saturating_add(VN_UTC_PLUS_7_MS));
                    NativeBbV41ChartPointDto {
                        date,
                        timestamp_ms: ts_ms,
                        has_unadjusted_bar: pt.has_unadjusted_bar,
                        tmc: pt.tmc,
                        tsc: pt.tsc,
                        tma20: pt.tma20,
                        tma50: pt.tma50,
                        bb_status: pt.bb_status.code().to_owned(),
                        em_03: pt.em_03,
                        em_05: pt.em_05,
                        z50_em_03: pt.z50_em_03,
                        z50_em_05: pt.z50_em_05,
                        z50_em_20: pt.z50_em_20,
                        dspi_v4: pt.dspi_v4,
                        mpicp_v4: pt.mpicp_v4,
                        rs20_vs_vnindex_pct: pt.rs20_vs_vnindex_pct,
                        supply_dryup_bull: pt.supply_dryup_bull,
                        stealth_accumulation: pt.stealth_accumulation,
                        t_plus_absorption: pt.t_plus_absorption,
                        retail_fomo_veto: pt.retail_fomo_veto,
                        signed_stars: pt.signed_stars,
                        tie_breaker_priority_score: pt.tie_breaker_priority_score,
                    }
                })
                .collect();
            let nb_raw = (!mapped_nb.is_empty())
                .then(|| {
                    serde_json::to_string(&mapped_nb)
                        .ok()
                        .and_then(|st| serde_json::value::RawValue::from_string(st).ok())
                })
                .flatten();
            (mapped_nb, nb_raw)
        }

        // Unified Streaming Pipeline (`[P0-09]`):
        // - `br_handle` queries `yumeko-app.sqlite` across 3 parallel family workers (`TM || AM || FF`),
        //   streaming `stock_bb` + `max_dnse_ymd` over `bb_tx` the instant `"technical_metrics"` finishes.
        // - `store` queries `sumi_market.db`, immediately launches `nb_handle` (`NativeBbV41` + JSON),
        //   and starts Gate-7 `SumiV4Signature` as soon as `bb_rx` delivers `stock_bb` (overlapping `sig`
        //   with both `nb_handle` and `AM + FF`!).
        let (bb_tx, bb_rx) = std::sync::mpsc::sync_channel::<(
            Vec<sumi_yumeko_bridge::QmvStockBbPointDto>,
            Option<String>,
        )>(1);
        let (bridge_res, computed_opt) = std::thread::scope(|s| {
            let br_ref = &bridge;
            let tk_ref = ticker.as_str();
            let as_of_ref = effective_as_of.as_deref();
            let br_handle = s.spawn(move || {
                #[cfg(test)]
                let t0 = std::time::Instant::now();
                let res =
                    br_ref.load_qmv_stock_series_streaming(tk_ref, as_of_ref, move |sbb, mdnse| {
                        let _ = bb_tx.send((sbb.to_vec(), mdnse.map(str::to_owned)));
                    });
                #[cfg(test)]
                let el = t0.elapsed().as_micros();
                #[cfg(not(test))]
                let el = 0_u128;
                (res, el)
            });

            #[cfg(test)]
            let t_sql0 = std::time::Instant::now();
            let bars_data = parsed_sym_key.as_ref().map(|sym_key| {
                if let Some((vni_arc, gb)) = cached_vni_hit {
                    let (adj, unadj) = store
                        .query_qmv_symbol_pair_bars(sym_key, mode, 1_000)
                        .unwrap_or_default();
                    (adj, unadj, vni_arc, Some(gb))
                } else {
                    let (adj, unadj, vni_raw_bars) = store
                        .query_qmv_chart_input_bars(sym_key, mode, 1_000)
                        .unwrap_or_default();
                    if adj.is_empty() {
                        (adj, unadj, std::sync::Arc::new(Vec::new()), None)
                    } else {
                        let vni_vec: Vec<Candle> = vni_raw_bars
                            .iter()
                            .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                            .map(sumi_data::OhlcvBar::to_core_candle_unlabeled)
                            .collect();
                        let gb = sumi_core::indicators::compute_causal_market_slot_gearbox(
                            (!vni_vec.is_empty()).then_some(vni_vec.as_slice()),
                            cached_breadth,
                        );
                        let vni_arc = std::sync::Arc::new(vni_vec);
                        if let Ok(mut guard) = cached_vni_gearbox_lru().lock()
                            && !guard.iter().any(|(k, _)| k == &vni_cache_key)
                        {
                            if guard.len() >= 4 {
                                guard.remove(0);
                            }
                            guard.push((vni_cache_key, (std::sync::Arc::clone(&vni_arc), gb)));
                        }
                        (adj, unadj, vni_arc, Some(gb))
                    }
                }
            });
            #[cfg(test)]
            {
                _el_sql = t_sql0.elapsed().as_micros();
            }

            let pipeline_out = if let (
                Some(sym_key),
                Some((mut adj_bars, unadj_raw_bars, vni_candles_arc, gearbox_snap_opt)),
            ) = (parsed_sym_key.as_ref(), bars_data)
            {
                let unadj_arc = std::sync::Arc::new(
                    unadj_raw_bars
                        .iter()
                        .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                        .map(sumi_data::OhlcvBar::to_core_candle_unlabeled)
                        .collect::<Vec<Candle>>(),
                );
                let has_vni = gearbox_snap_opt.is_some();
                let init_adj_arc = std::sync::Arc::new(
                    adj_bars
                        .iter()
                        .map(sumi_data::OhlcvBar::to_core_candle_unlabeled)
                        .collect::<Vec<Candle>>(),
                );
                let nb_handle = (!init_adj_arc.is_empty()).then(|| {
                    let a_arc = std::sync::Arc::clone(&init_adj_arc);
                    let u_arc = std::sync::Arc::clone(&unadj_arc);
                    let v_arc = std::sync::Arc::clone(&vni_candles_arc);
                    s.spawn(move || {
                        #[cfg(test)]
                        let t_nb0 = std::time::Instant::now();
                        let u_opt = (!u_arc.is_empty()).then_some(u_arc.as_slice());
                        let v_opt = (has_vni && !v_arc.is_empty()).then_some(v_arc.as_slice());
                        let out = compute_mapped_nb_and_raw(a_arc.as_slice(), u_opt, v_opt);
                        #[cfg(test)]
                        let el = t_nb0.elapsed().as_micros();
                        #[cfg(not(test))]
                        let el = 0_u128;
                        (out, el)
                    })
                });

                if let Ok((early_sbb, early_max_dnse)) = bb_rx.recv() {
                    let should_check_dnse = match early_max_dnse.as_deref() {
                        None => false,
                        Some(max_dt) => {
                            if effective_as_of.is_some() || adj_bars.is_empty() {
                                true
                            } else {
                                let last_local_ymd = sumi_data::format_ymd_utc(
                                    adj_bars
                                        .last()
                                        .unwrap()
                                        .timestamp
                                        .saturating_add(7 * 3_600_000),
                                );
                                max_dt > last_local_ymd.as_str()
                            }
                        }
                    };
                    let mut dnse_mutated = false;
                    if should_check_dnse
                        && let Ok(Some(dnse)) = bridge
                            .load_dnse_ohlcv_series(&sym_key.ticker(), effective_as_of.as_deref())
                        && !dnse.sumi_bars.is_empty()
                    {
                        if effective_as_of.is_some() {
                            let first_ts = dnse.sumi_bars.first().unwrap().timestamp;
                            let mut stitched: Vec<_> = adj_bars
                                .into_iter()
                                .filter(|b| b.timestamp < first_ts)
                                .collect();
                            stitched.extend(dnse.sumi_bars);
                            if let Some(cut) = cutoff_ms {
                                stitched.retain(|b| b.timestamp <= cut);
                            }
                            let start = stitched.len().saturating_sub(1_000);
                            adj_bars = stitched[start..].to_vec();
                            dnse_mutated = true;
                        } else if let Some(last_dnse) = dnse.sumi_bars.last()
                            && adj_bars
                                .last()
                                .is_none_or(|b| last_dnse.timestamp > b.timestamp)
                        {
                            let last_local = adj_bars.last().map_or(i64::MIN, |b| b.timestamp);
                            adj_bars.extend(
                                dnse.sumi_bars
                                    .into_iter()
                                    .filter(|b| b.timestamp > last_local),
                            );
                            let start = adj_bars.len().saturating_sub(1_000);
                            if start > 0 {
                                adj_bars.drain(..start);
                            }
                            dnse_mutated = true;
                        }
                    }

                    let final_adj_arc = if dnse_mutated {
                        std::sync::Arc::new(
                            adj_bars
                                .iter()
                                .map(sumi_data::OhlcvBar::to_core_candle_unlabeled)
                                .collect::<Vec<Candle>>(),
                        )
                    } else {
                        init_adj_arc
                    };

                    if final_adj_arc.is_empty() {
                        if let Some(h) = nb_handle {
                            let _ = h.join();
                        }
                        None
                    } else {
                        let vni_candles: &[Candle] = if has_vni {
                            vni_candles_arc.as_slice()
                        } else {
                            &[]
                        };
                        let effective_gearbox = gearbox_snap_opt.unwrap_or_else(|| {
                            sumi_core::indicators::compute_causal_market_slot_gearbox(
                                (!vni_candles.is_empty()).then_some(vni_candles),
                                cached_breadth,
                            )
                        });
                        let up_sym = sym_key.symbol.to_ascii_uppercase();
                        let is_deriv = up_sym.starts_with("VN30F")
                            || up_sym.ends_with("F1!")
                            || matches!(sym_key.exchange.as_str(), "BINANCE" | "OKX" | "BYBIT");
                        let venue_lim = match sym_key.exchange.as_str() {
                            "UPCOM" => 0.15,
                            "HNX" => 0.10,
                            _ => 0.07,
                        };
                        let mut qmv_real_overrides = std::collections::HashMap::new();
                        if !is_deriv && !early_sbb.is_empty() {
                            qmv_real_overrides.reserve(early_sbb.len());
                            for pt in &early_sbb {
                                if cutoff_ms.is_none_or(|cut| pt.timestamp_ms <= cut) {
                                    qmv_real_overrides.insert(
                                        sumi_core::indicators::utc_civil_day_any_ts(
                                            pt.timestamp_ms,
                                        ),
                                        sumi_core::indicators::QmvRealDayOverride {
                                            tmc: pt.tmc,
                                            tma20: pt.tma20,
                                            tma50: pt.tma50,
                                            dspi: pt.dspi,
                                            mpicp_all: pt.mpicp_all,
                                        },
                                    );
                                }
                            }
                        }

                        let u_opt = (!unadj_arc.is_empty()).then_some(unadj_arc.as_slice());
                        let v_opt = (!vni_candles.is_empty()).then_some(vni_candles);
                        let ov_opt =
                            (!qmv_real_overrides.is_empty()).then_some(&qmv_real_overrides);

                        #[cfg(test)]
                        let t_sig0 = std::time::Instant::now();
                        let sig_points = if is_deriv {
                            Vec::new()
                        } else {
                            sumi_core::indicators::compute_sumi_v4_signature_series(
                                Some(sym_key.symbol.as_str()),
                                final_adj_arc.as_slice(),
                                u_opt,
                                v_opt,
                                sumi_core::indicators::SumiV4PricePlane::SplitsVnd,
                                venue_lim,
                                ov_opt,
                            )
                        };
                        #[cfg(test)]
                        {
                            _el_sig = t_sig0.elapsed().as_micros();
                        }

                        let (nb_points, nb_raw_opt) = if dnse_mutated {
                            if let Some(h) = nb_handle {
                                let _ = h.join();
                            }
                            #[cfg(test)]
                            let t_nb1 = std::time::Instant::now();
                            let out =
                                compute_mapped_nb_and_raw(final_adj_arc.as_slice(), u_opt, v_opt);
                            #[cfg(test)]
                            {
                                _el_nb = t_nb1.elapsed().as_micros();
                            }
                            out
                        } else if let Some(h) = nb_handle {
                            let (out, nb_us) = h.join().unwrap_or_default();
                            #[cfg(test)]
                            {
                                _el_nb = nb_us;
                            }
                            #[cfg(not(test))]
                            let _ = nb_us;
                            out
                        } else {
                            (Vec::new(), None)
                        };
                        Some((nb_points, nb_raw_opt, sig_points, effective_gearbox))
                    }
                } else {
                    if let Some(h) = nb_handle {
                        let _ = h.join();
                    }
                    None
                }
            } else {
                None
            };

            let (br_out, br_us) = br_handle
                .join()
                .map_err(|_| DesktopError::Internal("QMV bridge thread panicked".to_owned()))?;
            #[cfg(test)]
            {
                _el_br = br_us;
            }
            #[cfg(not(test))]
            let _ = br_us;
            Ok::<_, DesktopError>((br_out, pipeline_out))
        })?;

        let (mut dto, _max_dnse_ymd) =
            bridge_res.map_err(|e| DesktopError::Internal(e.to_string()))?;

        if let Some((nb_points, nb_raw_opt, sig_points, effective_gearbox)) = computed_opt {
            dto.native_bb_v41 = nb_points;
            dto.sumi_v4_signature = sig_points;
            if (!dto.is_provider_proprietary || dto.stock_bb.is_empty())
                && !dto.native_bb_v41.is_empty()
            {
                dto.source_provenance = "sumi_native_bb_v41".to_owned();
            }
            dto.market_slot_gearbox = Some(effective_gearbox);

            #[derive(serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct PreSerializedQmvSeriesWire<'a> {
                symbol: &'a str,
                as_of: &'a Option<String>,
                source_provenance: &'a str,
                is_provider_proprietary: bool,
                stock_bb: &'a [sumi_yumeko_bridge::QmvStockBbPointDto],
                active_money: &'a [sumi_yumeko_bridge::QmvActiveMoneyPointDto],
                foreign_flow: &'a [sumi_yumeko_bridge::QmvForeignFlowPointDto],
                #[serde(skip_serializing_if = "Option::is_none")]
                native_bb_v41: Option<&'a serde_json::value::RawValue>,
                #[serde(skip_serializing_if = "Option::is_none")]
                market_slot_gearbox: &'a Option<sumi_core::indicators::MarketSlotGearboxSnapshot>,
                #[serde(
                    skip_serializing_if = "<[_]>::is_empty",
                    serialize_with = "sumi_yumeko_bridge::serialize_sumi_v4_signature_compact"
                )]
                sumi_v4_signature: &'a [sumi_core::indicators::SumiV4SignatureBarPoint],
            }

            if (dto.native_bb_v41.is_empty() || nb_raw_opt.is_some())
                && let Ok(pre_json) = serde_json::to_string(&PreSerializedQmvSeriesWire {
                    symbol: &dto.symbol,
                    as_of: &dto.as_of,
                    source_provenance: &dto.source_provenance,
                    is_provider_proprietary: dto.is_provider_proprietary,
                    stock_bb: &dto.stock_bb,
                    active_money: &dto.active_money,
                    foreign_flow: &dto.foreign_flow,
                    native_bb_v41: nb_raw_opt.as_deref(),
                    market_slot_gearbox: &dto.market_slot_gearbox,
                    sumi_v4_signature: &dto.sumi_v4_signature,
                })
            {
                #[cfg(test)]
                if std::env::var_os("SUMI_P009_PROFILE").is_some() {
                    eprintln!(
                        "[P0-09 Sym {}] bridge={:.2}ms sql={:.2}ms nb={:.2}ms sig={:.2}ms",
                        ticker,
                        _el_br as f64 / 1000.0,
                        _el_sql as f64 / 1000.0,
                        _el_nb as f64 / 1000.0,
                        _el_sig as f64 / 1000.0
                    );
                }
                let cached = CachedJson::from_value_with_json(dto, pre_json);
                if let Ok(mut guard) = hydrated_qmv_series_lru().lock() {
                    guard.insert(lru_key, cached.clone());
                }
                return Ok(cached);
            }
        }
        #[cfg(test)]
        if std::env::var_os("SUMI_P009_PROFILE").is_some() {
            eprintln!(
                "[P0-09 Sym {}] bridge={:.2}ms sql={:.2}ms nb={:.2}ms sig={:.2}ms",
                ticker,
                _el_br as f64 / 1000.0,
                _el_sql as f64 / 1000.0,
                _el_nb as f64 / 1000.0,
                _el_sig as f64 / 1000.0
            );
        }
        let cached = CachedJson::from_value(dto)?;
        if let Ok(mut guard) = hydrated_qmv_series_lru().lock() {
            guard.insert(lru_key, cached.clone());
        }
        Ok(cached)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Resolves Replay-aware `(effective_as_of, is_blind_masked)` so `KT01` & `Hỏi Yumeko AI`:
/// 1. Fail closed while `True Blind Replay Drill` is unrevealed (`HIGH-03`, zero symbol/date leak).
/// 2. Automatically lock `as_of` to the active historical Replay cursor date (VN `UTC+7`) when
///    `as_of` was not explicitly supplied via deep-link (`HIGH-03`, zero future bar leak).
async fn resolve_replay_aware_as_of_and_blind_guard(
    state: &AppState,
    raw_ticker: &str,
    explicit_as_of: Option<String>,
) -> DesktopResult<Option<String>> {
    if raw_ticker.trim().starts_with("MÃ ẨN") {
        return Err(DesktopError::Validation(
            "Chế độ Luyện Mù đang ẩn danh tính mã — hãy bấm Lật Mở Đề trước khi xuất KT01 hoặc hỏi Yumeko AI."
                .to_owned(),
        ));
    }
    let rg = state.replay.lock().await;
    if let Some(rt) = rg.as_ref()
        && rt.controller.is_active()
    {
        if rt
            .blind_drill
            .as_ref()
            .is_some_and(|b| b.enabled && !b.revealed)
        {
            return Err(DesktopError::Validation(
                "Chế độ Luyện Mù đang ẩn danh tính mã — hãy bấm Lật Mở Đề trước khi xuất KT01 hoặc hỏi Yumeko AI."
                    .to_owned(),
            ));
        }
        if explicit_as_of
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            let idx = rt
                .controller
                .base_cursor_index
                .min(rt.base_bars.len().saturating_sub(1));
            let ts_ms = rt
                .raw_base_bars
                .as_ref()
                .and_then(|raw| raw.get(idx))
                .or_else(|| rt.base_bars.get(idx))
                .map(|b| b.timestamp);
            if let Some(ms) = ts_ms
                && let Some(vn_tz) = chrono::FixedOffset::east_opt(7 * 3_600)
                && let Some(dt) = chrono::TimeZone::timestamp_millis_opt(&vn_tz, ms).single()
            {
                return Ok(Some(dt.format("%Y-%m-%d").to_string()));
            }
        }
    }
    Ok(explicit_as_of
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty()))
}

/// Evaluates the full `KT01` Confirmation Gate (`1W / 1D / 1H` + QMV Blackbox + AFC + SL/TP)
/// and exports a SHA-256 pinned `KT01GateVerdictV1` + `TechnicalEvidenceBundleV1` (`.json` + `.md`).
#[tauri::command]
pub async fn yumeko_export_kt01_verdict(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
    copy_to_yumeko_dropzone: Option<bool>,
) -> DesktopResult<ExportedVerdictReceipt> {
    let effective_as_of =
        resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;
    let primary_sym = normalize_plain_symbol(&ticker);
    let sym_target = if ticker.contains('/')
        || ticker.contains('*')
        || ticker.contains('+')
        || ticker.contains('(')
    {
        primary_sym
    } else {
        ticker.clone()
    };
    let sym_key = SymbolKey::parse(&sym_target)?;
    let canonical_ticker = sym_key.ticker();
    let as_of_cutoff_ms = effective_as_of
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);

    // Optional AFC summary (non-fatal if bars insufficient)
    let afc_summary: Option<Kt01AfcSummary> = compute_analog_cone(
        state.clone(),
        canonical_ticker.clone(),
        "1D".to_owned(),
        Some(10),
        Some(100),
        Some(true),
        as_of_cutoff_ms,
    )
    .await
    .ok()
    .and_then(|resp| {
        resp.forecast.map(|f| {
            let last_step = f.steps.last();
            Kt01AfcSummary {
                horizon_bars: resp.horizon,
                win_rate_pct: f.win_rate_pct,
                expected_p50_pct: f.expected_return_p50_pct,
                p10_pct: last_step.map_or(0.0, |s| s.p10_ret_pct),
                p90_pct: last_step.map_or(0.0, |s| s.p90_ret_pct),
                prob_tail_drop_6_pct: f.prob_tail_drop_6pct,
            }
        })
    });

    let store = state.market_store.clone();
    let data_dir = state.data_dir.clone();
    let want_dropzone = copy_to_yumeko_dropzone.unwrap_or(false);
    let as_of = effective_as_of;

    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();

        let cutoff_ms = as_of
            .as_deref()
            .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
        let pit_query_mode = match cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => BarQueryMode::Init,
        };

        let d1_key = SeriesKey::new(&sym_key, Interval::D1, Adjustment::Splits);
        let mut daily_bars = store
            .query_bars(&d1_key, pit_query_mode, 600)
            .map(|r| r.bars)
            .unwrap_or_default();

        // Decision #3: If Yumeko PIT `as_of` is active or local DB has sparse/lagging bars, merge `dnse_real` bars!
        if let Ok(Some(dnse)) = bridge.load_dnse_ohlcv_series(&canonical_ticker, as_of.as_deref())
            && !dnse.sumi_bars.is_empty()
        {
            let first_dnse = dnse.sumi_bars.first().unwrap().timestamp;
            let last_dnse = dnse.sumi_bars.last().unwrap().timestamp;
            let local_last = daily_bars.last().map_or(0, |b| b.timestamp);
            if as_of.is_some() || daily_bars.is_empty() || last_dnse > local_last {
                let mut stitched: Vec<_> = daily_bars
                    .into_iter()
                    .filter(|b| b.timestamp < first_dnse)
                    .collect();
                stitched.extend(dnse.sumi_bars);
                daily_bars = stitched;
            }
        }

        // BUG-YMK-023: Resolve effective final bar date FIRST before querying Top-Down QMV Blackbox
        // so `qmvBlackboxSnapshot.contentDate <= verdict.asOf` is strictly guaranteed in both Live & PIT modes!
        let inferred_bar_date = daily_bars.last().and_then(|b| {
            chrono::TimeZone::timestamp_millis_opt(&chrono::Utc, b.timestamp)
                .single()
                .map(|dt| dt.format("%Y-%m-%d").to_string())
        });
        let effective_as_of_for_topdown = match (
            as_of
                .as_deref()
                .map(str::trim)
                .filter(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()),
            inferred_bar_date,
        ) {
            (Some(exp), Some(bar_dt)) => Some(if bar_dt.as_str() < exp {
                bar_dt
            } else {
                exp.to_owned()
            }),
            (Some(exp), None) => Some(exp.to_owned()),
            (None, Some(bar_dt)) => Some(bar_dt),
            (None, None) => None,
        };
        let topdown = bridge
            .load_topdown_context(&canonical_ticker, effective_as_of_for_topdown.as_deref())
            .ok();

        let h1_cutoff_ms = effective_as_of_for_topdown
            .as_deref()
            .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
        let h1_query_mode = match h1_cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => pit_query_mode,
        };
        let h1_key = SeriesKey::new(&sym_key, Interval::H1, Adjustment::Splits);
        let hourly_bars = store
            .query_bars(&h1_key, h1_query_mode, 200)
            .ok()
            .map(|r| r.bars)
            .filter(|v| v.len() >= 20);

        let pit_cut_ms = h1_cutoff_ms
            .or_else(|| daily_bars.last().map(|b| b.timestamp))
            .unwrap_or(i64::MAX / 4);
        let pit_records = store
            .query_pit_quarterly_fundamentals_at(&sym_key.symbol, pit_cut_ms)
            .unwrap_or_default();
        let vnindex_bars = SymbolKey::new("HOSE", "VNINDEX")
            .ok()
            .and_then(|vk| {
                store
                    .query_bars(
                        &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                        h1_query_mode,
                        260,
                    )
                    .ok()
            })
            .map(|r| r.bars)
            .filter(|v| v.len() >= 25);
        let unadj_close = store
            .query_bars(
                &SeriesKey::new(&sym_key, Interval::D1, Adjustment::Unadjusted),
                h1_query_mode,
                1,
            )
            .ok()
            .and_then(|r| r.bars.last().map(|b| b.close));

        let pit_populated = store
            .has_pit_quarterly_fundamentals_at_least(50)
            .unwrap_or(false);
        let (nb_code, _, _, vni_up, bbs20, idx_breadth_div) =
            sumi_cli::agent_tools::evaluate_live_nine_ball_snapshot_v2(
                Some(&store),
                effective_as_of_for_topdown.as_deref(),
            );
        let macro_ceil = match nb_code.as_str() {
            "0/3" => Some(MarketExposureCeiling::CashZero),
            "1/3" => Some(MarketExposureCeiling::OneThird),
            "2/3" => Some(MarketExposureCeiling::TwoThirds),
            "3/3" => Some(MarketExposureCeiling::FullThreeThirds),
            _ => None,
        };

        let verdict = evaluate_kt01_gate_with_store_and_pit_context(
            Some(&store),
            &canonical_ticker,
            &daily_bars,
            hourly_bars.as_deref(),
            afc_summary,
            topdown.as_ref(),
            effective_as_of_for_topdown.as_deref(),
            (pit_populated || !pit_records.is_empty()).then_some(pit_records.as_slice()),
            vnindex_bars.as_deref(),
            unadj_close,
            macro_ceil,
            vni_up,
            bbs20,
            idx_breadth_div,
        )
        .map_err(|e| DesktopError::Validation(e.to_string()))?;

        export_kt01_verdict_to_disk(&verdict, Some(&data_dir), want_dropzone)
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Lists recently exported KT01 verdict bundles from `<SUMI_DATA_DIR>/kt01_verdicts/`.
#[tauri::command]
pub async fn yumeko_list_exported_verdicts(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> DesktopResult<Vec<ExportedVerdictListItem>> {
    let data_dir = state.data_dir.clone();
    let lim = limit.unwrap_or(20);
    tokio::task::spawn_blocking(move || {
        list_exported_verdicts(Some(&data_dir), lim)
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Verifies a `yumeko research export` folder (`manifest.json` + SHA-256 of exported PIT tables).
#[tauri::command]
pub async fn yumeko_verify_research_export(
    dir: String,
) -> DesktopResult<ResearchExportVerificationDto> {
    tokio::task::spawn_blocking(move || {
        YumekoReadOnlyBridge::verify_research_export_dir(&PathBuf::from(dir.trim()))
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskYumekoResponseDto {
    pub launch: YumekoLaunchResultDto,
    pub verdict_receipt: Option<ExportedVerdictReceipt>,
}

/// 1-click "Hỏi Yumeko AI (KT01)": exports fresh `KT01GateVerdictV1` into
/// `<SUMI_DATA_DIR>/kt01_verdicts/<as_of>/<SYM>_<sha8>.json` (non-fatal if bars are sparse)
/// and focuses/launches `Yumeko.app` / `yumeko-desktop.exe` over loopback IPC or URL scheme.
#[tauri::command]
pub async fn yumeko_ask_ai(
    state: State<'_, AppState>,
    ticker: String,
    interval: Option<String>,
    as_of: Option<String>,
) -> DesktopResult<AskYumekoResponseDto> {
    // Hard-block during unrevealed Blind Replay Drill and resolve active Replay cursor date (`HIGH-03`)
    let resolved_as_of = resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;

    let tf = interval
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1D")
        .to_owned();

    // Export full KT01 verdict into Sumi's own `<SUMI_DATA_DIR>/kt01_verdicts/` directory (0 cross-app write)
    let verdict_receipt = yumeko_export_kt01_verdict(
        state.clone(),
        ticker.clone(),
        resolved_as_of.clone(),
        Some(false),
    )
    .await
    .ok();

    let eff_sym = verdict_receipt
        .as_ref()
        .map(|r| r.verdict.symbol.clone())
        .unwrap_or_else(|| normalize_plain_symbol(&ticker));
    let eff_as_of = verdict_receipt
        .as_ref()
        .map(|r| r.verdict.as_of.clone())
        .or(resolved_as_of);
    let evidence_path = verdict_receipt.as_ref().and_then(|r| {
        r.yumeko_dropzone_path
            .clone()
            .or_else(|| Some(r.json_path.clone()))
    });

    let launch = tokio::task::spawn_blocking(move || {
        launch_or_focus_yumeko(
            &eff_sym,
            &tf,
            eff_as_of.as_deref(),
            evidence_path.as_deref(),
            None,
        )
        .map_err(DesktopError::Internal)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    Ok(AskYumekoResponseDto {
        launch,
        verdict_receipt,
    })
}

/// Evaluates Point-in-Time Corporate Safety Gate (`"Không được chết"` 5 criteria + `Beneish M-Score`).
#[tauri::command]
pub async fn yumeko_get_corporate_safety(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<CorporateSafetyAuditDto> {
    let eff_as_of = resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;
    let store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        sumi_yumeko_bridge::evaluate_market_store_corporate_safety(
            &store,
            &ticker,
            eff_as_of.as_deref(),
        )
        .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Reads Yumeko's full `division_current` (`qmv_division_daily`, `> 1,000` symbols) map read-only.
#[tauri::command]
pub async fn yumeko_get_division_map(
    as_of: Option<String>,
) -> DesktopResult<std::collections::HashMap<String, DivisionSymbolEntryDto>> {
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .read_division_daily_map(as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Runs empirical parameter calibration between Yumeko's `qmv_real` Blackbox series and Sumi's OHLCV Proxy.
#[tauri::command]
pub async fn yumeko_calibrate_blackbox_proxy(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<BlackboxCalibrationReportDto> {
    let eff_as_of = resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;
    let sym_key = SymbolKey::parse(&ticker)?;
    let store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        let d1_key = SeriesKey::new(&sym_key, Interval::D1, Adjustment::Splits);
        let local_bars = store
            .query_bars(&d1_key, BarQueryMode::Init, 500)
            .map(|r| r.bars)
            .unwrap_or_default();
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .calibrate_blackbox_proxy(&ticker, &local_bars, eff_as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn p0_09_warm_yumeko_get_qmv_series_with_state_and_json_vec_completes_under_0_80ms() {
        let dir = tempfile::tempdir().unwrap();
        let mkt_path = dir.path().join("mkt_p009.db");
        let ws_path = dir.path().join("ws_p009.db");

        let day_ms = 86_400_000_i64;
        let t0 = 1_640_995_200_000_i64; // 2022-01-01
        let fpt_bars: Vec<sumi_data::OhlcvBar> = (0..1_000_i64)
            .map(|i| {
                let c = 60_000.0 + (i as f64) * 65.0 + ((i % 9) as f64) * 180.0;
                sumi_data::OhlcvBar::new(
                    t0 + i * day_ms,
                    c - 200.0,
                    c + 450.0,
                    c - 380.0,
                    c,
                    2_200_000.0,
                )
            })
            .collect();
        let vni_bars: Vec<sumi_data::OhlcvBar> = (0..1_000_i64)
            .map(|i| {
                let c = 1_100.0 + (i as f64) * 0.25;
                sumi_data::OhlcvBar::new(t0 + i * day_ms, c - 4.0, c + 6.0, c - 5.0, c, 4.5e8)
            })
            .collect();

        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let vni = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        {
            let pre_store = sumi_data::SqliteMarketStore::open(&mkt_path).unwrap();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                pre_store
                    .upsert_bars(
                        &SeriesKey::new(&fpt, Interval::D1, adj),
                        &fpt_bars,
                        "test",
                        Some(true),
                    )
                    .unwrap();
            }
            pre_store
                .upsert_bars(
                    &SeriesKey::new(&vni, Interval::D1, Adjustment::Splits),
                    &vni_bars,
                    "test",
                    Some(true),
                )
                .unwrap();
        }

        let state = AppState::initialize_isolated_for_test(mkt_path, ws_path).unwrap();
        state.set_offline(true);

        clear_hydrated_yumeko_lrus();
        sumi_yumeko_bridge::clear_bridge_runtime_caches();

        // 1. Cold hydration + initial IPC serialization primes `hydrated_qmv_series_lru`'s `OnceLock<Box<RawValue>>`
        //    and populates `cached_vni_gearbox_lru` so subsequent cold symbols reuse `HOSE:VNINDEX`!
        let cold = yumeko_get_qmv_series_with_state(&state, "HOSE:FPT".to_owned(), None)
            .await
            .unwrap();
        assert_eq!(cold.native_bb_v41.len(), 1_000);
        assert_eq!(cold.sumi_v4_signature.len(), 1_000);
        let cold_bytes = serde_json::to_vec(&cold).unwrap();
        let cold_json = std::str::from_utf8(&cold_bytes).unwrap();
        assert!(
            !cold_json.contains("\"recommendedTargetHvn\":null")
                && !cold_json.contains("\"causalRrToHvn\":null"),
            "Compact SumiV4Signature serializer must omit null optional keys, got len={}",
            cold_bytes.len()
        );
        assert!(
            !cached_vni_gearbox_lru().lock().unwrap().is_empty(),
            "Cold hydration must cache HOSE:VNINDEX + MarketSlotGearboxSnapshot for 20-symbol batches"
        );

        // 2. Measure average warm `yumeko_get_qmv_series_with_state` + `serde_json::to_vec` latency
        let iters = 25_u32;
        let t_start = std::time::Instant::now();
        let mut last_bytes = Vec::new();
        for _ in 0..iters {
            let hit = yumeko_get_qmv_series_with_state(&state, "HOSE:FPT".to_owned(), None)
                .await
                .unwrap();
            last_bytes = serde_json::to_vec(&hit).unwrap();
        }
        let avg_ms = (t_start.elapsed().as_secs_f64() * 1_000.0) / f64::from(iters);
        let max_warm_unit_ms = if cfg!(debug_assertions) { 2.50 } else { 0.80 };
        assert!(
            avg_ms < max_warm_unit_ms,
            "Warm yumeko_get_qmv_series_with_state + serde_json::to_vec took {avg_ms:.3} ms (must be < {max_warm_unit_ms:.2} ms)"
        );

        let decoded: QmvRealChartSeriesDto = serde_json::from_slice(&last_bytes).unwrap();
        assert_eq!(decoded.native_bb_v41.len(), 1_000);
        assert_eq!(decoded.sumi_v4_signature.len(), 1_000);
    }

    #[tokio::test]
    async fn p0_09_cow_first_boot_cold_20_symbol_batch_under_18ms_and_warm_under_0_50ms() {
        if std::env::var("SUMI_QA_COW_DIR").is_err() {
            return;
        }
        let Ok(raw_mkt) = std::env::var("SUMI_QA_COW_MARKET_DB") else {
            return;
        };
        let mkt_path = std::path::PathBuf::from(raw_mkt.trim());
        if !mkt_path.is_file() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let ws_path = tmp.path().join("ws_cow_p009.db");
        let state = AppState::initialize_isolated_for_test(mkt_path, ws_path).unwrap();
        state.set_offline(true);

        clear_hydrated_yumeko_lrus();
        sumi_yumeko_bridge::clear_bridge_runtime_caches();

        let symbols = [
            "HOSE:FPT", "HOSE:VCB", "HOSE:HPG", "HOSE:SSI", "HOSE:MBB", "HOSE:ACB", "HOSE:MWG",
            "HOSE:TCB", "HOSE:DGC", "HOSE:VNM", "HOSE:CTG", "HOSE:BID", "HOSE:VPB", "HOSE:STB",
            "HOSE:GAS", "HOSE:MSN", "HOSE:VHM", "HOSE:VIC", "HOSE:GMD", "HOSE:PNJ",
        ];
        let t_cold = std::time::Instant::now();
        let mut total_bytes = 0_usize;
        let mut sum_fetch_ms = 0.0_f64;
        let mut sum_ser_ms = 0.0_f64;
        let mut cold_per_sym_ms = Vec::with_capacity(symbols.len());
        let mut sample_lens = (0usize, 0usize, 0usize, 0usize, 0usize);
        for (idx, &tk) in symbols.iter().enumerate() {
            let t0 = std::time::Instant::now();
            let dto = yumeko_get_qmv_series_with_state(&state, tk.to_owned(), None)
                .await
                .unwrap();
            let f_ms = t0.elapsed().as_secs_f64() * 1_000.0;
            sum_fetch_ms += f_ms;
            if idx == 0 {
                sample_lens = (
                    dto.stock_bb.len(),
                    dto.active_money.len(),
                    dto.foreign_flow.len(),
                    dto.native_bb_v41.len(),
                    dto.sumi_v4_signature.len(),
                );
            }
            let t1 = std::time::Instant::now();
            let raw_json = dto.raw_json_str();
            let s_ms = t1.elapsed().as_secs_f64() * 1_000.0;
            sum_ser_ms += s_ms;
            total_bytes += raw_json.len();
            cold_per_sym_ms.push(f_ms + s_ms);
        }
        let cold_avg_ms = (t_cold.elapsed().as_secs_f64() * 1_000.0) / (symbols.len() as f64);
        cold_per_sym_ms.sort_by(f64::total_cmp);
        let cold_p50_ms = 0.5 * (cold_per_sym_ms[9] + cold_per_sym_ms[10]);
        let avg_kb = (total_bytes as f64) / (symbols.len() as f64 * 1024.0);
        eprintln!(
            "[P0-09 Breakdown] fetch_avg={:.2} ms | ser_avg={:.2} ms | lens(sbb,am,ff,nb,sig)={:?}",
            sum_fetch_ms / 20.0,
            sum_ser_ms / 20.0,
            sample_lens
        );

        let mut warm_per_sym_ms = Vec::with_capacity(symbols.len());
        let t_warm = std::time::Instant::now();
        for &tk in &symbols {
            let tw = std::time::Instant::now();
            let dto = yumeko_get_qmv_series_with_state(&state, tk.to_owned(), None)
                .await
                .unwrap();
            let raw = dto.raw_json_str();
            assert!(!raw.is_empty());
            warm_per_sym_ms.push(tw.elapsed().as_secs_f64() * 1_000.0);
        }
        let warm_avg_ms = (t_warm.elapsed().as_secs_f64() * 1_000.0) / (symbols.len() as f64);
        warm_per_sym_ms.sort_by(f64::total_cmp);
        let warm_p50_ms = 0.5 * (warm_per_sym_ms[9] + warm_per_sym_ms[10]);
        eprintln!(
            "[P0-09 CoW Bench] cold_20_avg={cold_avg_ms:.2} ms (P50={cold_p50_ms:.2} ms, avg_json={avg_kb:.1} KB) | warm_20_avg={warm_avg_ms:.3} ms (P50={warm_p50_ms:.3} ms)"
        );
        let max_cold_ms = if cfg!(debug_assertions) { 120.0 } else { 15.0 };
        let max_warm_ms = if cfg!(debug_assertions) { 2.0 } else { 0.20 };
        assert!(
            cold_avg_ms < max_cold_ms,
            "First-boot cold 20-symbol batch averaged {cold_avg_ms:.2} ms (must be < {max_cold_ms:.1} ms, SLA < 20.0 ms)"
        );
        assert!(
            warm_avg_ms < max_warm_ms,
            "Warm 20-symbol batch averaged {warm_avg_ms:.3} ms (must be < {max_warm_ms:.2} ms, SLA < 1.0 ms)"
        );
    }
}
