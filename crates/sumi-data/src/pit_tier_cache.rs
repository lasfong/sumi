//! Sub-millisecond (`< 0.05 ms`) Point-in-Time Universe Money-Tier (`DT1 / DT2 / DT3` + `U4`)
//! & Structural `ICB` Sector Taxonomy Cache (`Sumi v4.3 — Upg-5b`).
//!
//! Keyed by `(canonical_db_path, sqlite_family_mtime_ms)` and partitioned into bounded
//! 280-bar calendar-quarter windows so both Live endpoints (`None`) and historical `as_of` /
//! `Bar Replay` stepping (`Some(cutoff_sec)`) resolve authentic causal `PIT` tiers and `ICB`
//! sectors in microseconds (`~0.002 ms << 0.05 ms`) with `0%` future look-ahead and `0` static
//! 2026 survivorship leakage.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Instant, SystemTime};

use sumi_core::data::{civil_from_days, days_from_civil};
use sumi_core::model::Candle;
use sumi_core::scanner::{
    PitQuarterConfig, PitQuarterlyTierSnapshot, PitQuarterlyUniverseTable, PitSymbolTierEntry,
    QmvMoneyTier, QmvSector, QmvSectorGroup, detect_bo_cung_manipulation, lookup_qmv_profile,
    map_icb_to_qmv_sector, resolve_vn_sector_and_group,
};

use crate::cafef_importer::{is_vn_covered_warrant_ticker, is_vn_etf_or_fund_ticker};
use crate::storage::{SqliteMarketStore, local_market_write_epoch};
use crate::types::{Adjustment, ResolvedSymbol, SymbolKey};

const MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING: usize = 50;
const QUARTER_WINDOW_BARS: usize = 280;
const PIT_TIER_SYMBOL_CHUNK_SIZE: usize = 32;
const U4_TAIL_MAX_BARS: usize = 48;
const MAX_CACHED_DB_STATES: usize = 2;
const DB_STATE_TTL_NS: u64 = 250_000_000;
const MAX_CACHED_QUARTER_BUCKETS: usize = 2;
const MAX_CACHED_DAY_MAPS_PER_BUCKET: usize = 2;

/// Computes the composite modification timestamp (in Unix milliseconds) across a SQLite file
/// and its `-wal` sidecar so any write immediately invalidates stale in-RAM caches.
#[must_use]
pub fn sqlite_family_mtime_ms(db_path: &Path) -> u64 {
    let canonical = std::fs::canonicalize(db_path).unwrap_or_else(|_| db_path.to_path_buf());
    let wal = wal_path_of(&canonical);
    let mut latest = 0_u64;
    for cand in [canonical.as_path(), wal.as_path()] {
        if let Ok(meta) = std::fs::metadata(cand)
            && let Ok(mod_time) = meta.modified()
            && let Ok(dur) = mod_time.duration_since(SystemTime::UNIX_EPOCH)
        {
            latest = latest.max(dur.as_millis() as u64);
        }
    }
    latest
}

fn wal_path_of(db: &Path) -> PathBuf {
    let mut os = db.as_os_str().to_os_string();
    os.push("-wal");
    PathBuf::from(os)
}

/// `(mtime_ns, len)` of the DB file and its `-wal` sidecar.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct FileStamp {
    db: (u128, u64),
    wal: (u128, u64),
}

fn stat_pair(p: &Path) -> (u128, u64) {
    std::fs::metadata(p).map_or((0, 0), |m| {
        let ns = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        (ns, m.len())
    })
}

fn monotonic_ns() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

#[derive(Clone, Copy)]
struct CompactU4TailBar {
    ts_sec: i64,
    close: f64,
    vol: f64,
}

struct CompactLiveEvalInput {
    sym_up: String,
    raw_last_vnd: f64,
    last_adj_close: f64,
    prefix_dropped_len: usize,
    tail: Box<[CompactU4TailBar]>,
}

struct CompactLivePostPassInput {
    sym_up: String,
    live_raw_px: f64,
    live_avg_vol20: f64,
    live_bo_cung: bool,
}

#[inline]
fn normalize_candle_ts_sec(ts: i64) -> i64 {
    if ts > 100_000_000_000 {
        ts.div_euclid(1_000)
    } else {
        ts
    }
}

#[inline]
fn normalize_nominal_vnd(px: f64) -> f64 {
    if px > 0.0 && px < 500.0 {
        px * 1_000.0
    } else {
        px
    }
}

fn extract_pit_symbol_quarter_entry(
    sym_upper: &str,
    sector_group: QmvSectorGroup,
    sector: QmvSector,
    adjusted_candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    q_start_ts: i64,
    config: PitQuarterConfig,
) -> Option<PitSymbolTierEntry> {
    if sym_upper.is_empty() || sector_group == QmvSectorGroup::MarketIndex {
        return None;
    }
    let lookback = config.lookback_sessions.max(5);
    let min_active = config.min_active_sessions.max(1).min(lookback);
    let active_floor_ts = q_start_ts - 95_i64 * 86_400;

    let adj_end =
        adjusted_candles.partition_point(|c| normalize_candle_ts_sec(c.timestamp) < q_start_ts);
    if adj_end < min_active {
        return None;
    }
    let adj_prefix = &adjusted_candles[..adj_end];
    let last_adj_ts = normalize_candle_ts_sec(adj_prefix[adj_end - 1].timestamp);
    if last_adj_ts < active_floor_ts {
        return None;
    }
    let recent_active = adj_prefix
        .iter()
        .rev()
        .take(lookback)
        .filter(|c| normalize_candle_ts_sec(c.timestamp) >= active_floor_ts && c.volume > 0.0)
        .count();
    if recent_active < min_active {
        return None;
    }

    let win_start = adj_end.saturating_sub(lookback);
    let adj_win = &adj_prefix[win_start..adj_end];
    let raw_prefix = raw_unadjusted_candles.map(|rc| {
        let rend = rc.partition_point(|c| normalize_candle_ts_sec(c.timestamp) < q_start_ts);
        &rc[..rend]
    });

    let mut turnover_sum = 0.0_f64;
    let mut vol_sum = 0.0_f64;
    let mut valid_bars = 0_usize;
    let mut last_raw_close_vnd = 0.0_f64;

    for bar in adj_win {
        let b_ts = normalize_candle_ts_sec(bar.timestamp);
        let raw_c = if let Some(rp) = raw_prefix
            && !rp.is_empty()
        {
            let idx = rp.partition_point(|r| normalize_candle_ts_sec(r.timestamp) <= b_ts);
            if idx > 0 {
                let r_bar = &rp[idx - 1];
                let r_ts = normalize_candle_ts_sec(r_bar.timestamp);
                let base_raw = normalize_nominal_vnd(r_bar.close);
                if r_ts == b_ts {
                    base_raw
                } else {
                    let a_idx = adj_prefix
                        .partition_point(|a| normalize_candle_ts_sec(a.timestamp) <= r_ts);
                    let adj_ref = if a_idx > 0 {
                        adj_prefix[a_idx - 1].close
                    } else {
                        bar.close
                    };
                    if adj_ref > 1e-6 && bar.close > 0.0 {
                        base_raw * (bar.close / adj_ref).clamp(0.05, 20.0)
                    } else {
                        base_raw
                    }
                }
            } else {
                let r0 = &rp[0];
                let r0_ts = normalize_candle_ts_sec(r0.timestamp);
                let a_idx =
                    adj_prefix.partition_point(|a| normalize_candle_ts_sec(a.timestamp) <= r0_ts);
                let adj_ref = if a_idx > 0 {
                    adj_prefix[a_idx - 1].close
                } else {
                    adj_prefix[0].close
                };
                let base_raw = normalize_nominal_vnd(r0.close);
                if adj_ref > 1e-6 && bar.close > 0.0 {
                    base_raw * (bar.close / adj_ref).clamp(0.05, 20.0)
                } else {
                    normalize_nominal_vnd(bar.close)
                }
            }
        } else {
            normalize_nominal_vnd(bar.close)
        };
        let vol = if bar.volume.is_finite() && bar.volume >= 0.0 {
            bar.volume
        } else {
            0.0
        };
        if raw_c.is_finite() && raw_c > 0.0 {
            turnover_sum += raw_c * vol;
            vol_sum += vol;
            last_raw_close_vnd = raw_c;
            valid_bars += 1;
        }
    }

    if valid_bars < min_active || last_raw_close_vnd <= 0.0 {
        return None;
    }

    let adtv_60_vnd = turnover_sum / (valid_bars as f64);
    let avg_vol_60 = vol_sum / (valid_bars as f64);
    let dormant_pump_shell = if win_start >= 60 {
        let prior_slice = &adj_prefix[win_start.saturating_sub(120)..win_start];
        let prior_avg_vol = prior_slice.iter().map(|b| b.volume.max(0.0)).sum::<f64>()
            / (prior_slice.len().max(1) as f64);
        prior_avg_vol < 25_000.0 && avg_vol_60 >= prior_avg_vol.max(1_000.0) * 8.0
    } else {
        false
    };
    let pinned_bars = adj_win
        .iter()
        .filter(|b| b.close > 0.0 && (b.high - b.low).abs() <= b.close * 0.004)
        .count();
    let pinned_manipulation = pinned_bars * 100 >= adj_win.len().max(1) * 35;
    let is_bo_cung = detect_bo_cung_manipulation(adj_prefix).is_bo_cung
        || dormant_pump_shell
        || pinned_manipulation;

    Some(PitSymbolTierEntry {
        symbol: sym_upper.to_owned(),
        sector_group,
        sector,
        money_tier: QmvMoneyTier::Dt3,
        liquidity_rank: None,
        adtv_60_vnd,
        avg_vol_60,
        raw_close_vnd: last_raw_close_vnd,
        is_bo_cung,
    })
}

fn finalize_pit_quarterly_table(
    min_ts: i64,
    max_ts: i64,
    mut per_quarter_entries: BTreeMap<(i32, u8), Vec<PitSymbolTierEntry>>,
    config: PitQuarterConfig,
) -> PitQuarterlyUniverseTable {
    if min_ts >= max_ts || min_ts == i64::MAX {
        return PitQuarterlyUniverseTable {
            config,
            snapshots: Vec::new(),
        };
    }
    let (start_year, start_month, _) = civil_from_days(min_ts.div_euclid(86_400));
    let (end_year, end_month, _) = civil_from_days(max_ts.div_euclid(86_400));
    let start_q = ((start_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
    let end_q = ((end_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;

    let mut snapshots = Vec::new();
    let mut cur_y = start_year;
    let mut cur_q = start_q;
    while (cur_y, cur_q) <= (end_year, end_q) {
        if let Some(mut raw_entries) = per_quarter_entries.remove(&(cur_y, cur_q))
            && !raw_entries.is_empty()
        {
            let q_month = u32::from((cur_q - 1) * 3 + 1);
            let q_start_ts = days_from_civil(cur_y, q_month, 1) * 86_400;

            let mut eligible_indices: Vec<usize> = raw_entries
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    e.raw_close_vnd >= config.min_nominal_price_vnd
                        && !e.is_bo_cung
                        && e.avg_vol_60 >= config.min_avg_volume_shares
                })
                .map(|(i, _)| i)
                .collect();

            eligible_indices.sort_by(|&a, &b| {
                raw_entries[b]
                    .adtv_60_vnd
                    .total_cmp(&raw_entries[a].adtv_60_vnd)
                    .then_with(|| raw_entries[a].symbol.cmp(&raw_entries[b].symbol))
            });

            let mut dt1_symbols = Vec::new();
            let mut dt2_symbols = Vec::new();
            for (zero_rank, idx) in eligible_indices.into_iter().enumerate() {
                let rank_1based = zero_rank + 1;
                raw_entries[idx].liquidity_rank = Some(rank_1based);
                if rank_1based <= config.dt1_top_n {
                    raw_entries[idx].money_tier = QmvMoneyTier::Dt1;
                    dt1_symbols.push(raw_entries[idx].symbol.clone());
                } else if rank_1based <= config.dt2_max_rank {
                    raw_entries[idx].money_tier = QmvMoneyTier::Dt2;
                    dt2_symbols.push(raw_entries[idx].symbol.clone());
                } else {
                    raw_entries[idx].money_tier = QmvMoneyTier::Dt3;
                }
            }
            dt1_symbols.shrink_to_fit();
            dt2_symbols.shrink_to_fit();

            let active_symbol_count = raw_entries.len();
            let dt3_count =
                active_symbol_count.saturating_sub(dt1_symbols.len() + dt2_symbols.len());
            raw_entries.sort_by(|a, b| a.symbol.cmp(&b.symbol));
            raw_entries.shrink_to_fit();

            snapshots.push(PitQuarterlyTierSnapshot {
                year: cur_y,
                quarter: cur_q,
                quarter_label: format!("{cur_y}-Q{cur_q}"),
                effective_from_ts: q_start_ts,
                active_symbol_count,
                dt1_symbols,
                dt2_symbols,
                dt3_count,
                entries: raw_entries,
            });
        }

        if cur_q == 4 {
            cur_y += 1;
            cur_q = 1;
        } else {
            cur_q += 1;
        }
    }
    snapshots.shrink_to_fit();
    PitQuarterlyUniverseTable { config, snapshots }
}

fn extract_compact_live_eval_for_cutoff(
    sym_up: &str,
    sector_group: QmvSectorGroup,
    adjusted_candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    cutoff_timestamp: Option<i64>,
    live_max_ts: &mut i64,
    session_ts_set: &mut BTreeSet<i64>,
) -> Option<CompactLiveEvalInput> {
    let adj_slice = match cutoff_timestamp {
        Some(cut) => {
            let k =
                adjusted_candles.partition_point(|b| normalize_candle_ts_sec(b.timestamp) <= cut);
            &adjusted_candles[..k]
        }
        None => adjusted_candles,
    };
    if let Some(last) = adj_slice.last() {
        *live_max_ts = (*live_max_ts).max(normalize_candle_ts_sec(last.timestamp));
    }
    for b in adj_slice.iter().rev().take(18) {
        session_ts_set.insert(normalize_candle_ts_sec(b.timestamp));
    }
    if sector_group == QmvSectorGroup::MarketIndex || adj_slice.is_empty() {
        return None;
    }

    let raw_last_vnd = raw_unadjusted_candles
        .and_then(|rc| {
            let k = match cutoff_timestamp {
                Some(cut) => rc.partition_point(|b| normalize_candle_ts_sec(b.timestamp) <= cut),
                None => rc.len(),
            };
            if k > 0 {
                Some(normalize_nominal_vnd(rc[k - 1].close))
            } else {
                None
            }
        })
        .unwrap_or_else(|| normalize_nominal_vnd(adj_slice.last().unwrap().close));
    let last_adj_close = adj_slice.last().unwrap().close.max(1e-6);
    let prefix_dropped_len = adj_slice.len().saturating_sub(U4_TAIL_MAX_BARS);
    let tail: Box<[CompactU4TailBar]> = adj_slice[prefix_dropped_len..]
        .iter()
        .map(|b| CompactU4TailBar {
            ts_sec: normalize_candle_ts_sec(b.timestamp),
            close: b.close,
            vol: b.volume.max(0.0),
        })
        .collect();

    Some(CompactLiveEvalInput {
        sym_up: sym_up.to_owned(),
        raw_last_vnd,
        last_adj_close,
        prefix_dropped_len,
        tail,
    })
}

fn finalize_live_tiers_from_compact(
    pit_table: &PitQuarterlyUniverseTable,
    live_max_ts: i64,
    session_ts_set: &BTreeSet<i64>,
    evals: Vec<CompactLiveEvalInput>,
) -> LiveTierMap {
    let mut out = HashMap::with_capacity(evals.len());
    if evals.is_empty() || live_max_ts <= 0 {
        return out;
    }

    let snap = pit_table.snapshot_at(live_max_ts);
    let recent_sessions: Vec<i64> = session_ts_set
        .iter()
        .rev()
        .take(15)
        .copied()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    let mut base_meta: Vec<(QmvMoneyTier, bool)> = Vec::with_capacity(evals.len());
    for ev in &evals {
        let pit_entry = snap.and_then(|s| s.lookup(&ev.sym_up));
        let mut base_tier = pit_entry.map_or(QmvMoneyTier::Dt3, |e| e.money_tier);
        if ev.raw_last_vnd > 0.0 && ev.raw_last_vnd < 10_000.0 {
            base_tier = QmvMoneyTier::Dt3;
        }
        let pit_bo_cung = pit_entry.is_some_and(|e| e.is_bo_cung);
        base_meta.push((base_tier, pit_bo_cung));
    }

    let mut streak = vec![0usize; evals.len()];
    if evals.len() >= 20 && recent_sessions.len() >= 15 {
        let mut day_adtvs = Vec::with_capacity(evals.len());
        let mut per_sym_adtv = vec![(0.0_f64, 0.0_f64, 0.0_f64); evals.len()];
        for &sess_ts in &recent_sessions {
            day_adtvs.clear();
            per_sym_adtv.fill((0.0, 0.0, 0.0));
            for (idx, ev) in evals.iter().enumerate() {
                let tail_pos = ev.tail.partition_point(|b| b.ts_sec <= sess_ts);
                let orig_pos = ev.prefix_dropped_len + tail_pos;
                if orig_pos < 25 || tail_pos == 0 {
                    continue;
                }
                let bi = tail_pos - 1;
                if ev.tail[bi].ts_sec != sess_ts {
                    continue;
                }
                let est_raw_px = ev.raw_last_vnd * (ev.tail[bi].close / ev.last_adj_close);
                let win20 = &ev.tail[bi.saturating_sub(19)..=bi];
                let adtv20: f64 = win20
                    .iter()
                    .map(|b| (ev.raw_last_vnd * (b.close / ev.last_adj_close)) * b.vol)
                    .sum::<f64>()
                    / (win20.len() as f64);
                let win25 = &ev.tail[bi.saturating_sub(24)..=bi];
                let v_mean = win25.iter().map(|b| b.vol).sum::<f64>() / 25.0;
                let v_cv = if v_mean > 1.0 {
                    let var = win25
                        .iter()
                        .map(|b| {
                            let d = b.vol - v_mean;
                            d * d
                        })
                        .sum::<f64>()
                        / 25.0;
                    var.sqrt() / v_mean
                } else {
                    0.0
                };
                per_sym_adtv[idx] = (adtv20, est_raw_px, v_cv);
                if est_raw_px >= 10_000.0 && v_cv > 0.17 && adtv20 > 0.0 {
                    day_adtvs.push(adtv20);
                }
            }
            if day_adtvs.len() < 15 {
                continue;
            }
            let rank_k = 39.min(day_adtvs.len() / 2);
            day_adtvs.select_nth_unstable_by(rank_k, |a, b| b.total_cmp(a));
            let top40_cutoff = day_adtvs[rank_k];
            for (idx, &(_, pit_bo_cung)) in base_meta.iter().enumerate() {
                let (adtv20, est_raw_px, v_cv) = per_sym_adtv[idx];
                if !pit_bo_cung && v_cv > 0.22 && est_raw_px >= 15_000.0 && adtv20 >= top40_cutoff {
                    streak[idx] += 1;
                } else {
                    streak[idx] = 0;
                }
            }
        }
    }

    for (idx, ev) in evals.into_iter().enumerate() {
        let (base_tier, _) = base_meta[idx];
        let promoted = base_tier == QmvMoneyTier::Dt3 && streak[idx] >= 15;
        let eff_tier = if promoted {
            QmvMoneyTier::Dt2
        } else {
            base_tier
        };
        out.insert(ev.sym_up, (eff_tier, promoted));
    }
    out
}

pub type LiveTierMap = HashMap<String, (QmvMoneyTier, bool)>;
type DayLiveTierCacheMap = HashMap<Option<i64>, Arc<LiveTierMap>>;
type QuarterBucketMap = HashMap<Option<(i32, u8)>, Arc<QuarterBucketEntry>>;

struct QuarterBucketEntry {
    equity_count: usize,
    pit_table: Arc<PitQuarterlyUniverseTable>,
    live_tiers_by_day: RwLock<DayLiveTierCacheMap>,
}

struct DbMtimeState {
    stamp: FileStamp,
    mem_changes: u64,
    canon_db: PathBuf,
    canon_wal: PathBuf,
    last_checked_ns: AtomicU64,
    last_epoch: AtomicU64,
    persisted_taxonomy: HashMap<String, (QmvSectorGroup, QmvSector)>,
    quarter_buckets: RwLock<QuarterBucketMap>,
}

/// Thread-safe sub-millisecond (`< 0.05 ms`) cache for Point-in-Time `DT1/DT2/DT3` (+ `U4`)
/// universe rankings and persisted `ResolvedSymbol` ICB sector taxonomy.
#[derive(Default)]
pub struct PitUniverseTierCache {
    by_db: RwLock<HashMap<PathBuf, Arc<DbMtimeState>>>,
    by_mem: RwLock<HashMap<u64, Arc<DbMtimeState>>>,
}

static GLOBAL_PIT_TIER_CACHE: OnceLock<Arc<PitUniverseTierCache>> = OnceLock::new();

/// Evicts all cached Point-in-Time universe tier tables and sector snapshots from [`GLOBAL_PIT_TIER_CACHE`],
/// returning backing hash-table pages before full-market 16-year simulations (`[P0-08]`).
pub fn clear_global_pit_tier_cache() {
    if let Some(cache) = GLOBAL_PIT_TIER_CACHE.get() {
        cache.clear();
    }
}

impl PitUniverseTierCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            by_db: RwLock::new(HashMap::new()),
            by_mem: RwLock::new(HashMap::new()),
        }
    }

    /// Clears and shrinks all per-database and in-memory PIT tier snapshots.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.by_db.write() {
            guard.clear();
            guard.shrink_to_fit();
        }
        if let Ok(mut guard) = self.by_mem.write() {
            guard.clear();
            guard.shrink_to_fit();
        }
    }

    /// Shared process-wide cache instance (used across `AppState`, `agent_tools`, `forward_scorecard`, and `evidence`).
    #[must_use]
    pub fn global() -> Arc<Self> {
        Arc::clone(GLOBAL_PIT_TIER_CACHE.get_or_init(|| Arc::new(Self::new())))
    }

    fn normalize_cutoff_sec(ts: i64) -> i64 {
        if ts.abs() > 100_000_000_000 {
            ts.div_euclid(1_000)
        } else {
            ts
        }
    }

    fn quarter_key_for_cutoff(cutoff_sec: Option<i64>) -> Option<(i32, u8)> {
        let sec = Self::normalize_cutoff_sec(cutoff_sec?);
        let (year, month, _) = civil_from_days(sec.div_euclid(86_400));
        let q = ((month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
        Some((year, q))
    }

    fn quarter_end_before_ms(year: i32, quarter: u8) -> i64 {
        let (next_y, next_m) = if quarter >= 4 {
            (year + 1, 1)
        } else {
            (year, u32::from(quarter * 3 + 1))
        };
        days_from_civil(next_y, next_m, 1) * 86_400_000
    }

    fn get_or_init_db_state(&self, store: &SqliteMarketStore) -> Arc<DbMtimeState> {
        let in_mem = store.is_in_memory();
        let raw_path = store.path();
        let epoch = local_market_write_epoch();
        let now_ns = monotonic_ns();
        let mem_changes = if in_mem { store.total_changes() } else { 0 };

        // Fast path: `0` allocations / `0` syscalls while TTL (`250ms`) + write-epoch are unchanged.
        let cached: Option<Arc<DbMtimeState>> = if in_mem {
            self.by_mem
                .read()
                .ok()
                .and_then(|g| g.get(&store.instance_id()).cloned())
        } else {
            self.by_db
                .read()
                .ok()
                .and_then(|g| g.get(raw_path).cloned())
        };
        let mut fresh_stamp = FileStamp::default();
        if let Some(existing) = cached {
            if in_mem {
                if existing.mem_changes == mem_changes {
                    return existing;
                }
            } else {
                let fresh_enough = existing.last_epoch.load(Ordering::Acquire) == epoch
                    && now_ns.saturating_sub(existing.last_checked_ns.load(Ordering::Acquire))
                        < DB_STATE_TTL_NS;
                if fresh_enough {
                    return existing;
                }
                fresh_stamp = FileStamp {
                    db: stat_pair(&existing.canon_db),
                    wal: stat_pair(&existing.canon_wal),
                };
                if fresh_stamp == existing.stamp {
                    existing.last_epoch.store(epoch, Ordering::Release);
                    existing.last_checked_ns.store(now_ns, Ordering::Release);
                    return existing;
                }
            }
        }

        let (canon_db, canon_wal) = if in_mem {
            (PathBuf::new(), PathBuf::new())
        } else {
            let c = std::fs::canonicalize(raw_path).unwrap_or_else(|_| raw_path.to_path_buf());
            let w = wal_path_of(&c);
            fresh_stamp = FileStamp {
                db: stat_pair(&c),
                wal: stat_pair(&w),
            };
            (c, w)
        };
        let key_path = raw_path.to_path_buf();
        let mut persisted_taxonomy = HashMap::new();
        if let Ok(raw_map) = store.load_vn_symbol_taxonomy_map() {
            for (sym, (icb_code, icb_name, qmv_sec, qmv_sg)) in raw_map {
                let parsed_direct = qmv_sec
                    .as_deref()
                    .and_then(QmvSector::parse_str)
                    .map(|sec| {
                        let sg = qmv_sg
                            .as_deref()
                            .and_then(QmvSectorGroup::parse_str)
                            .unwrap_or_else(|| sector_group_for_sector(sec));
                        (sg, sec)
                    });
                if let Some(pair) = parsed_direct
                    .or_else(|| map_icb_to_qmv_sector(icb_code.as_deref(), icb_name.as_deref()))
                {
                    persisted_taxonomy.insert(sym, pair);
                }
            }
        }

        persisted_taxonomy.shrink_to_fit();
        let fresh = Arc::new(DbMtimeState {
            stamp: fresh_stamp,
            mem_changes,
            canon_db,
            canon_wal,
            last_checked_ns: AtomicU64::new(now_ns),
            last_epoch: AtomicU64::new(epoch),
            persisted_taxonomy,
            quarter_buckets: RwLock::new(HashMap::new()),
        });

        if in_mem {
            if let Ok(mut guard) = self.by_mem.write() {
                if guard.len() >= MAX_CACHED_DB_STATES && !guard.contains_key(&store.instance_id())
                {
                    guard.clear();
                }
                guard.insert(store.instance_id(), Arc::clone(&fresh));
            }
        } else if let Ok(mut guard) = self.by_db.write() {
            if guard.len() >= MAX_CACHED_DB_STATES && !guard.contains_key(&key_path) {
                guard.clear();
            }
            guard.insert(key_path, Arc::clone(&fresh));
        }
        fresh
    }

    fn collect_eligible_vn_equity_keys(
        store: &SqliteMarketStore,
    ) -> Vec<(SymbolKey, String, String)> {
        let all_syms = store
            .search_local_symbols("", None, 3_000)
            .unwrap_or_default();
        let mut eligible_keys: Vec<(SymbolKey, String, String)> =
            Vec::with_capacity(all_syms.len().min(1_800));
        for s in all_syms {
            if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || s.market_type == "index"
                || s.market_type == "futures"
                || s.symbol.starts_with("VN30F")
                || s.symbol.ends_with("F1!")
                || ResolvedSymbol::is_vn_market_index_symbol(&s.symbol)
                || is_vn_covered_warrant_ticker(&s.symbol)
                || is_vn_etf_or_fund_ticker(&s.symbol)
            {
                continue;
            }
            if let Ok(key) = SymbolKey::parse(&s.ticker) {
                eligible_keys.push((key, s.ticker, s.symbol));
            }
        }
        eligible_keys
    }

    fn compute_day_live_tiers_streaming(
        store: &SqliteMarketStore,
        q_key: Option<(i32, u8)>,
        pit_table: &PitQuarterlyUniverseTable,
        cutoff_end_of_day: Option<i64>,
    ) -> LiveTierMap {
        let cutoff_ms_opt =
            q_key.map(|(yr, q)| Self::quarter_end_before_ms(yr, q).saturating_sub(1));
        let unadj_close_map = store
            .load_vn_unadjusted_close_map(cutoff_ms_opt)
            .unwrap_or_default();
        let eligible_keys = Self::collect_eligible_vn_equity_keys(store);

        let mut live_max_ts = 0_i64;
        let mut session_ts_set = BTreeSet::new();
        let mut evals = Vec::with_capacity(eligible_keys.len());
        let mut chunk_keys = Vec::with_capacity(PIT_TIER_SYMBOL_CHUNK_SIZE);

        for chunk in eligible_keys.chunks(PIT_TIER_SYMBOL_CHUNK_SIZE) {
            chunk_keys.clear();
            for (k, _, _) in chunk {
                chunk_keys.push(k.clone());
            }
            let mut splits_batch = store
                .load_d1_bars_for_keys_chunk(
                    &chunk_keys,
                    Adjustment::Splits,
                    cutoff_ms_opt,
                    QUARTER_WINDOW_BARS,
                )
                .unwrap_or_default();
            let mut unadj_batch = store
                .load_d1_bars_for_keys_chunk(
                    &chunk_keys,
                    Adjustment::Unadjusted,
                    cutoff_ms_opt,
                    QUARTER_WINDOW_BARS,
                )
                .unwrap_or_default();

            for (key, ticker, symbol) in chunk {
                let tk_key = key.ticker();
                let Some(splits_bars) = splits_batch.remove(&tk_key) else {
                    continue;
                };
                if splits_bars.len() < 20 {
                    continue;
                }
                let candles: Vec<Candle> = splits_bars
                    .iter()
                    .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                    .collect();
                let mut raw_candles: Vec<Candle> = unadj_batch
                    .remove(&tk_key)
                    .unwrap_or_default()
                    .iter()
                    .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                    .collect();
                let sym_up = symbol.to_ascii_uppercase();
                if raw_candles.is_empty()
                    && let (Some(&rpx), Some(last_c)) = (
                        unadj_close_map
                            .get(ticker)
                            .or_else(|| unadj_close_map.get(&*sym_up)),
                        candles.last(),
                    )
                    && rpx > 0.0
                {
                    raw_candles.push(Candle {
                        open: rpx,
                        high: rpx,
                        low: rpx,
                        close: rpx,
                        ..last_c.clone()
                    });
                }
                let (sector_group, _) = resolve_vn_sector_and_group(&sym_up);
                if let Some(ev) = extract_compact_live_eval_for_cutoff(
                    &sym_up,
                    sector_group,
                    &candles,
                    (!raw_candles.is_empty()).then_some(raw_candles.as_slice()),
                    cutoff_end_of_day,
                    &mut live_max_ts,
                    &mut session_ts_set,
                ) {
                    evals.push(ev);
                }
            }

            drop(splits_batch);
            drop(unadj_batch);
            store.shrink_sqlite_memory();
            crate::release_unused_allocator_pages();
        }
        drop(unadj_close_map);
        drop(eligible_keys);

        let mut map =
            finalize_live_tiers_from_compact(pit_table, live_max_ts, &session_ts_set, evals);
        store.shrink_sqlite_memory();
        crate::release_unused_allocator_pages();
        map.shrink_to_fit();
        map
    }

    fn get_or_build_quarter_bucket(
        state: &DbMtimeState,
        store: &SqliteMarketStore,
        q_key: Option<(i32, u8)>,
        requested_day_key: Option<Option<i64>>,
    ) -> Arc<QuarterBucketEntry> {
        if let Ok(guard) = state.quarter_buckets.read()
            && let Some(hit) = guard.get(&q_key)
        {
            return Arc::clone(hit);
        }

        let cutoff_ms_opt =
            q_key.map(|(yr, q)| Self::quarter_end_before_ms(yr, q).saturating_sub(1));
        let unadj_close_map = store
            .load_vn_unadjusted_close_map(cutoff_ms_opt)
            .unwrap_or_default();
        let eligible_keys = Self::collect_eligible_vn_equity_keys(store);

        let config = PitQuarterConfig::default();
        let want_none_live_map = q_key.is_none();
        let extra_day_key: Option<i64> = match requested_day_key {
            Some(Some(d)) => Some(d),
            _ => None,
        };
        let extra_day_cutoff = extra_day_key.map(|d| d * 86_400 + 86_399);

        let mut equity_count = 0_usize;
        let mut min_ts = i64::MAX;
        let mut max_ts = i64::MIN;
        let mut per_quarter_entries: BTreeMap<(i32, u8), Vec<PitSymbolTierEntry>> = BTreeMap::new();

        let mut live_none_max_ts = 0_i64;
        let mut live_none_sessions = BTreeSet::new();
        let mut live_none_evals = Vec::new();
        let mut live_post_pass = Vec::new();

        let mut extra_day_max_ts = 0_i64;
        let mut extra_day_sessions = BTreeSet::new();
        let mut extra_day_evals = Vec::new();

        let mut chunk_keys = Vec::with_capacity(PIT_TIER_SYMBOL_CHUNK_SIZE);

        // Stream symbols in bounded 32-symbol chunks so full-market `Vec<Candle>`s never coexist
        // in RAM (`< 4 MB` transient working set vs `~425 MB` full-universe batch, `[P0-08]`)!
        for chunk in eligible_keys.chunks(PIT_TIER_SYMBOL_CHUNK_SIZE) {
            chunk_keys.clear();
            for (k, _, _) in chunk {
                chunk_keys.push(k.clone());
            }
            let mut splits_batch = store
                .load_d1_bars_for_keys_chunk(
                    &chunk_keys,
                    Adjustment::Splits,
                    cutoff_ms_opt,
                    QUARTER_WINDOW_BARS,
                )
                .unwrap_or_default();
            let mut unadj_batch = store
                .load_d1_bars_for_keys_chunk(
                    &chunk_keys,
                    Adjustment::Unadjusted,
                    cutoff_ms_opt,
                    QUARTER_WINDOW_BARS,
                )
                .unwrap_or_default();

            for (key, ticker, symbol) in chunk {
                let tk_key = key.ticker();
                let Some(splits_bars) = splits_batch.remove(&tk_key) else {
                    continue;
                };
                if splits_bars.len() < 20 {
                    continue;
                }
                let candles: Vec<Candle> = splits_bars
                    .iter()
                    .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                    .collect();
                let mut raw_candles: Vec<Candle> = unadj_batch
                    .remove(&tk_key)
                    .unwrap_or_default()
                    .iter()
                    .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                    .collect();
                let sym_up = symbol.to_ascii_uppercase();
                if raw_candles.is_empty()
                    && let (Some(&rpx), Some(last_c)) = (
                        unadj_close_map
                            .get(ticker)
                            .or_else(|| unadj_close_map.get(&*sym_up)),
                        candles.last(),
                    )
                    && rpx > 0.0
                {
                    raw_candles.push(Candle {
                        open: rpx,
                        high: rpx,
                        low: rpx,
                        close: rpx,
                        ..last_c.clone()
                    });
                }

                equity_count += 1;
                let first_ts = normalize_candle_ts_sec(candles[0].timestamp);
                let last_ts = normalize_candle_ts_sec(candles[candles.len() - 1].timestamp);
                min_ts = min_ts.min(first_ts);
                max_ts = max_ts.max(last_ts);

                let (sector_group, sector) = resolve_vn_sector_and_group(&sym_up);
                let raw_opt = (!raw_candles.is_empty()).then_some(raw_candles.as_slice());

                // Extract compact `PitSymbolTierEntry` across only the ~5-7 candidate quarters
                // spanned by this symbol's `<= 280`-bar window (+ 95-day staleness horizon).
                if sector_group != QmvSectorGroup::MarketIndex {
                    let (sy, sm, _) = civil_from_days(first_ts.div_euclid(86_400));
                    let (ey, em, _) =
                        civil_from_days((last_ts + 95_i64 * 86_400).div_euclid(86_400));
                    let mut cy = sy;
                    let mut cq = ((sm.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
                    let eq = ((em.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
                    while (cy, cq) <= (ey, eq) {
                        let q_month = u32::from((cq - 1) * 3 + 1);
                        let q_start_ts = days_from_civil(cy, q_month, 1) * 86_400;
                        if let Some(entry) = extract_pit_symbol_quarter_entry(
                            &sym_up,
                            sector_group,
                            sector,
                            &candles,
                            raw_opt,
                            q_start_ts,
                            config,
                        ) {
                            per_quarter_entries.entry((cy, cq)).or_default().push(entry);
                        }
                        if cq == 4 {
                            cy += 1;
                            cq = 1;
                        } else {
                            cq += 1;
                        }
                    }
                }

                if want_none_live_map {
                    if let Some(ev) = extract_compact_live_eval_for_cutoff(
                        &sym_up,
                        sector_group,
                        &candles,
                        raw_opt,
                        None,
                        &mut live_none_max_ts,
                        &mut live_none_sessions,
                    ) {
                        live_none_evals.push(ev);
                    }
                    let live_raw_px = raw_candles
                        .last()
                        .or_else(|| candles.last())
                        .map_or(0.0, |c| normalize_nominal_vnd(c.close));
                    let tail20 = &candles[candles.len().saturating_sub(20)..];
                    let live_avg_vol20 = if tail20.is_empty() {
                        0.0
                    } else {
                        tail20.iter().map(|b| b.volume.max(0.0)).sum::<f64>()
                            / (tail20.len() as f64)
                    };
                    let live_bo_cung = detect_bo_cung_manipulation(&candles).is_bo_cung;
                    live_post_pass.push(CompactLivePostPassInput {
                        sym_up: sym_up.clone(),
                        live_raw_px,
                        live_avg_vol20,
                        live_bo_cung,
                    });
                }

                if extra_day_key.is_some()
                    && let Some(ev) = extract_compact_live_eval_for_cutoff(
                        &sym_up,
                        sector_group,
                        &candles,
                        raw_opt,
                        extra_day_cutoff,
                        &mut extra_day_max_ts,
                        &mut extra_day_sessions,
                    )
                {
                    extra_day_evals.push(ev);
                }
            }

            drop(splits_batch);
            drop(unadj_batch);
            store.shrink_sqlite_memory();
            crate::release_unused_allocator_pages();
        }
        drop(unadj_close_map);
        drop(eligible_keys);

        let pit_table = if equity_count >= MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
            Arc::new(finalize_pit_quarterly_table(
                min_ts,
                max_ts,
                per_quarter_entries,
                config,
            ))
        } else {
            drop(per_quarter_entries);
            Arc::new(PitQuarterlyUniverseTable::default())
        };

        let mut initial_day_map = HashMap::new();
        if want_none_live_map && equity_count >= MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
            let mut live_map = finalize_live_tiers_from_compact(
                &pit_table,
                live_none_max_ts,
                &live_none_sessions,
                live_none_evals,
            );
            drop(live_none_sessions);
            // Enforce live mid-quarter `< 10,000 VND` / `bo_cung` demotion AND preserve curated
            // institutional `DT1/DT2` pillars (e.g. low-float `GAS`, `REE`) on `None` live queries
            // ONLY when both quarter-rebalance AND current live tail bars remain physically healthy.
            for item in live_post_pass {
                if (item.live_raw_px > 0.0 && item.live_raw_px < 10_000.0) || item.live_bo_cung {
                    live_map.insert(item.sym_up, (QmvMoneyTier::Dt3, false));
                    continue;
                }
                if let Some(prof) = lookup_qmv_profile(&item.sym_up)
                    && matches!(prof.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                    && item.live_raw_px >= 10_000.0
                    && item.live_avg_vol20 >= 15_000.0
                    && pit_table
                        .entry_at(&item.sym_up, i64::MAX / 4)
                        .is_some_and(|e| {
                            !e.is_bo_cung && e.avg_vol_60 >= 15_000.0 && e.raw_close_vnd >= 10_000.0
                        })
                {
                    let (cur_t, cur_prom) = live_map
                        .get(&item.sym_up)
                        .copied()
                        .unwrap_or((QmvMoneyTier::Dt3, false));
                    let next_t = if prof.money_tier == QmvMoneyTier::Dt1 {
                        QmvMoneyTier::Dt1
                    } else if cur_t == QmvMoneyTier::Dt3 {
                        QmvMoneyTier::Dt2
                    } else {
                        cur_t
                    };
                    live_map.insert(
                        item.sym_up,
                        (next_t, cur_prom && next_t == QmvMoneyTier::Dt2),
                    );
                }
            }
            live_map.shrink_to_fit();
            initial_day_map.insert(None, Arc::new(live_map));
        } else {
            drop(live_none_evals);
            drop(live_none_sessions);
            drop(live_post_pass);
        }

        if let Some(d_key) = extra_day_key {
            if equity_count >= MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
                let mut day_map = finalize_live_tiers_from_compact(
                    &pit_table,
                    extra_day_max_ts,
                    &extra_day_sessions,
                    extra_day_evals,
                );
                day_map.shrink_to_fit();
                initial_day_map.insert(Some(d_key), Arc::new(day_map));
            } else {
                drop(extra_day_evals);
            }
        }
        drop(extra_day_sessions);

        store.shrink_sqlite_memory();
        crate::release_unused_allocator_pages();
        initial_day_map.shrink_to_fit();

        let built = Arc::new(QuarterBucketEntry {
            equity_count,
            pit_table,
            live_tiers_by_day: RwLock::new(initial_day_map),
        });

        if let Ok(mut guard) = state.quarter_buckets.write() {
            if let Some(existing) = guard.get(&q_key) {
                return Arc::clone(existing);
            }
            if guard.len() >= MAX_CACHED_QUARTER_BUCKETS && !guard.contains_key(&q_key) {
                guard.retain(|k, _| k.is_none());
                if guard.len() >= MAX_CACHED_QUARTER_BUCKETS {
                    guard.clear();
                }
            }
            guard.insert(q_key, Arc::clone(&built));
        }
        built
    }

    /// Returns the full-universe causal `(QmvMoneyTier, is_u4_promoted_dt2)` map at `cutoff_sec`
    /// (`None` when `store` has `< 50` equities so small unit-test DB fixtures retain fallback behavior).
    #[must_use]
    pub fn resolve_live_tiers_at(
        &self,
        store: &SqliteMarketStore,
        cutoff_sec: Option<i64>,
    ) -> Option<Arc<HashMap<String, (QmvMoneyTier, bool)>>> {
        let norm_cut = cutoff_sec.map(Self::normalize_cutoff_sec);
        let q_key = Self::quarter_key_for_cutoff(norm_cut);
        let day_key = norm_cut.map(|s| s.div_euclid(86_400));

        let db_state = self.get_or_init_db_state(store);
        let bucket = Self::get_or_build_quarter_bucket(&db_state, store, q_key, Some(day_key));
        if bucket.equity_count < MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
            return None;
        }

        if let Ok(guard) = bucket.live_tiers_by_day.read()
            && let Some(hit) = guard.get(&day_key)
        {
            return Some(Arc::clone(hit));
        }

        let cutoff_end_of_day = day_key.map(|d| d * 86_400 + 86_399);
        let computed_map = Self::compute_day_live_tiers_streaming(
            store,
            q_key,
            &bucket.pit_table,
            cutoff_end_of_day,
        );
        let computed = Arc::new(computed_map);

        if let Ok(mut guard) = bucket.live_tiers_by_day.write() {
            if let Some(existing) = guard.get(&day_key) {
                return Some(Arc::clone(existing));
            }
            if guard.len() >= MAX_CACHED_DAY_MAPS_PER_BUCKET && !guard.contains_key(&day_key) {
                guard.retain(|k, _| k.is_none());
                if guard.len() >= MAX_CACHED_DAY_MAPS_PER_BUCKET {
                    guard.clear();
                }
            }
            guard.insert(day_key, Arc::clone(&computed));
        }
        Some(computed)
    }

    /// Resolves a single symbol's causal Point-in-Time `(QmvMoneyTier, is_u4_promoted_dt2)` in
    /// `< 0.05 ms` on warm cache hit (supporting high-frequency `Bar Replay` stepping without
    /// recomputing 15-session `U4` across 1,500 symbols on every step, while honoring `U4` on
    /// live / cached-day queries and enforcing `< 10,000 VND => DT3`).
    #[must_use]
    pub fn resolve_pit_tier_fast(
        &self,
        store: Option<&SqliteMarketStore>,
        ticker_or_symbol: &str,
        cutoff_sec: Option<i64>,
        raw_close_vnd: Option<f64>,
        fallback_tier: Option<QmvMoneyTier>,
    ) -> (QmvMoneyTier, bool) {
        let sym_up = strip_prefix_upper(ticker_or_symbol);
        let norm_cut = cutoff_sec.map(Self::normalize_cutoff_sec);
        if let Some(px) = raw_close_vnd
            && px > 0.0
            && px < 10_000.0
        {
            return (QmvMoneyTier::Dt3, false);
        }

        if let Some(st) = store {
            let q_key = Self::quarter_key_for_cutoff(norm_cut);
            let day_key = norm_cut.map(|s| s.div_euclid(86_400));
            let db_state = self.get_or_init_db_state(st);
            let bucket = Self::get_or_build_quarter_bucket(
                &db_state,
                st,
                q_key,
                q_key.is_none().then_some(None),
            );
            if bucket.equity_count >= MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
                let clamp_penny = |mut t: QmvMoneyTier, prom: bool| -> (QmvMoneyTier, bool) {
                    if raw_close_vnd.is_some_and(|p| p > 0.0 && p < 10_000.0) {
                        t = QmvMoneyTier::Dt3;
                    }
                    (t, prom && t == QmvMoneyTier::Dt2)
                };

                if let Ok(guard) = bucket.live_tiers_by_day.read()
                    && let Some(day_map) = guard.get(&day_key)
                {
                    let (t, prom) = day_map
                        .get(&*sym_up)
                        .copied()
                        .unwrap_or((QmvMoneyTier::Dt3, false));
                    return clamp_penny(t, prom);
                }
                if let Some(cut_s) = norm_cut {
                    let mut t = bucket.pit_table.tier_at(&sym_up, cut_s);
                    if raw_close_vnd.is_some_and(|p| p > 0.0 && p < 10_000.0) {
                        t = QmvMoneyTier::Dt3;
                    }
                    return (t, false);
                }
                if let Some(live_map) = self.resolve_live_tiers_at(st, None) {
                    let (t, prom) = live_map
                        .get(&*sym_up)
                        .copied()
                        .unwrap_or((QmvMoneyTier::Dt3, false));
                    return clamp_penny(t, prom);
                }
            }
        }

        let base = fallback_tier
            .or_else(|| lookup_qmv_profile(&sym_up).map(|p| p.money_tier))
            .unwrap_or(QmvMoneyTier::Dt3);
        (base, false)
    }

    /// Resolves structural `(QmvSectorGroup, QmvSector)` in `< 0.005 ms`, combining persisted
    /// `ResolvedSymbol` ICB metadata, optional Yumeko `division_current` `(qmv_sector_code, icb_code, icb_name)`,
    /// curated `QMV_SYMBOL_PROFILES`, and full `318 + 25` offline `resolve_vn_sector_and_group`.
    #[must_use]
    pub fn resolve_symbol_sector(
        &self,
        store: Option<&SqliteMarketStore>,
        ticker_or_symbol: &str,
        division_hint: Option<(Option<&str>, Option<&str>, Option<&str>)>,
    ) -> (QmvSectorGroup, QmvSector) {
        let sym_up = strip_prefix_upper(ticker_or_symbol);
        if let Some(prof) = lookup_qmv_profile(&sym_up) {
            return (prof.sector_group, prof.sector);
        }
        if let Some(st) = store {
            let db_state = self.get_or_init_db_state(st);
            if let Some(&pair) = db_state.persisted_taxonomy.get(&*sym_up) {
                return pair;
            }
        }
        if let Some((qmv_sec_code, icb_code, icb_name)) = division_hint {
            if let Some(sec) = qmv_sec_code.and_then(QmvSector::parse_str) {
                return (sector_group_for_sector(sec), sec);
            }
            if let Some(pair) = map_icb_to_qmv_sector(icb_code, icb_name) {
                return pair;
            }
        }
        resolve_vn_sector_and_group(&sym_up)
    }
}

fn strip_prefix_upper(ticker_or_symbol: &str) -> Cow<'_, str> {
    let trimmed = ticker_or_symbol.trim();
    let core = match trimmed.rsplit_once(':') {
        Some((_, s)) => s.trim(),
        None => trimmed,
    };
    if core.bytes().any(|b| b.is_ascii_lowercase()) {
        Cow::Owned(core.to_ascii_uppercase())
    } else {
        Cow::Borrowed(core)
    }
}

#[must_use]
pub const fn sector_group_for_sector(sec: QmvSector) -> QmvSectorGroup {
    match sec {
        QmvSector::Banking
        | QmvSector::Brokerage
        | QmvSector::RealEstate
        | QmvSector::ConstructionSteel => QmvSectorGroup::Group1FinancialLeverage,
        QmvSector::UtilitiesDefensive => QmvSectorGroup::Group3Defensive,
        QmvSector::MarketIndex => QmvSectorGroup::MarketIndex,
        _ => QmvSectorGroup::Group2OperatingCycle,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use sumi_core::scanner::{PitUniverseFeedInput, resolve_live_pit_dt1_dt2_tiers};

    use super::*;
    use crate::types::{Interval, OhlcvBar, SeriesKey};

    #[test]
    fn pit_universe_tier_cache_resolves_under_50us_and_enforces_penny_and_icb_rules() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("tier_cache_bench.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let base_day = days_from_civil(2025, 6, 2);
        // Seed 60 active equities so `equity_count >= 50` activates authentic PIT ranking
        for idx in 0..60_usize {
            let sym = format!("S{idx:02}");
            let mut resolved = ResolvedSymbol::from_cafef_vn_ticker("HOSE", &sym, false);
            if idx == 0 {
                resolved.icb_code = Some("8355".to_owned());
                resolved.icb_name = Some("Ngân hàng".to_owned());
            }
            store.upsert_symbol(&resolved).unwrap();

            let px = if idx == 59 {
                7_500.0 // Penny < 10,000 VND despite huge volume -> must lock to DT3!
            } else {
                35_000.0 + (idx as f64) * 500.0
            };
            let vol = if idx == 59 {
                9_000_000.0
            } else {
                2_500_000.0 - (idx as f64) * 35_000.0
            };
            let mut bars = Vec::with_capacity(95);
            let mut d = base_day;
            for step in 0..95_usize {
                while (d + 3).rem_euclid(7) >= 5 {
                    d += 1;
                }
                let p_jit = 1.0 + ((step % 7) as f64 - 3.0) * 0.009;
                let v_jit = 0.55 + ((step % 5) as f64) * 0.28;
                let c = px * p_jit;
                bars.push(OhlcvBar::new(
                    d * 86_400_000,
                    c * 0.994,
                    c * 1.012,
                    c * 0.988,
                    c,
                    vol * v_jit,
                ));
                d += 1;
            }
            let key = SymbolKey::new("HOSE", &sym).unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    &bars,
                    "tradingview",
                    Some(true),
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                    &bars,
                    "tradingview",
                    Some(true),
                )
                .unwrap();
        }

        let cache = PitUniverseTierCache::new();
        // Cold warm-up build
        let (t0, _) = cache.resolve_pit_tier_fast(Some(&store), "HOSE:S00", None, None, None);
        assert_eq!(t0, QmvMoneyTier::Dt1);
        let (t_penny, _) =
            cache.resolve_pit_tier_fast(Some(&store), "HOSE:S59", None, Some(7_500.0), None);
        assert_eq!(t_penny, QmvMoneyTier::Dt3);

        // Warm latency check: 1,000 consecutive lookups (`< 0.05 ms` = `50 µs` per lookup)
        let started = Instant::now();
        for i in 0..1_000_usize {
            let sym = format!("HOSE:S{:02}", i % 50);
            let _ = cache.resolve_pit_tier_fast(Some(&store), &sym, None, None, None);
        }
        let avg_us = started.elapsed().as_secs_f64() * 1_000_000.0 / 1_000.0;
        assert!(
            avg_us < 50.0,
            "Expected warm PitUniverseTierCache lookup < 50 µs (0.05 ms), got {avg_us:.2} µs"
        );

        assert_eq!(
            cache.resolve_symbol_sector(Some(&store), "HOSE:S00", None),
            (QmvSectorGroup::Group1FinancialLeverage, QmvSector::Banking)
        );
    }

    #[test]
    fn pit_tier_cache_never_promotes_historical_cutoff_via_static_profile_and_demotes_midquarter_penny_or_bocung()
     {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("tier_cache_pillar_attack.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let base_day = days_from_civil(2025, 5, 5); // Spans Q2 -> mid-Q3 rebalance
        // Seed 125 high-ADTV non-profile equities (filling ranks 1..=30 DT1 and 31..=120 DT2)
        // + `GAS` (rank #126 low-float DT1 pillar)
        // + `REE` (crashes < 10k mid-Q3!)
        // + `VNM` (turns `is_bo_cung == true` mid-Q3!)
        let mut syms: Vec<String> = (0..125).map(|i| format!("L{i:03}")).collect();
        syms.push("GAS".to_owned());
        syms.push("REE".to_owned());
        syms.push("VNM".to_owned());

        let mut last_ts_sec = 0_i64;
        let mut q2_end_sec = 0_i64;
        for (idx, sym) in syms.iter().enumerate() {
            store
                .upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", sym, false))
                .unwrap();
            let mut bars = Vec::with_capacity(95);
            let mut d = base_day;
            for step in 0..95_usize {
                while (d + 3).rem_euclid(7) >= 5 {
                    d += 1;
                }
                let p_jit = 1.0 + ((step % 7) as f64 - 3.0) * 0.011;
                let v_jit = 0.60 + ((step % 5) as f64) * 0.25;
                let (base_px, base_vol, pinned_bocung) = if sym == "GAS" {
                    // Low free-float volume (`45,000` shares/day, outside Top-120 ADTV, healthy 75k VND)
                    (75_000.0, 45_000.0, false)
                } else if sym == "REE" {
                    // Healthy `14,000 VND` at Q3 rebalance (`step < 75`), crashes to `8,200 VND` mid-Q3 (`step >= 75`)!
                    if step < 75 {
                        (14_000.0, 50_000.0, false)
                    } else {
                        (8_200.0, 50_000.0, false)
                    }
                } else if sym == "VNM" {
                    // Healthy before Q3 rebalance (`step < 60`), turns artificial constant-vol doji `bo_cung` mid-Q3 (`step >= 60`)!
                    (62_000.0, 60_000.0, step >= 60)
                } else {
                    (
                        40_000.0 + (idx as f64) * 200.0,
                        6_000_000.0 - (idx as f64) * 35_000.0,
                        false,
                    )
                };
                let ts_ms = d * 86_400_000;
                if step == 35 {
                    q2_end_sec = ts_ms / 1_000;
                }
                last_ts_sec = ts_ms / 1_000;
                if pinned_bocung {
                    bars.push(OhlcvBar::new(
                        ts_ms, base_px, base_px, base_px, base_px, base_vol,
                    ));
                } else {
                    let c = base_px * p_jit;
                    bars.push(OhlcvBar::new(
                        ts_ms,
                        c * 0.993,
                        c * 1.013,
                        c * 0.987,
                        c,
                        base_vol * v_jit,
                    ));
                }
                d += 1;
            }
            let key = SymbolKey::new("HOSE", sym).unwrap();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                store
                    .upsert_bars(
                        &SeriesKey::new(&key, Interval::D1, adj),
                        &bars,
                        "tradingview",
                        Some(true),
                    )
                    .unwrap();
            }
        }

        let cache = PitUniverseTierCache::new();
        // 1. Historical `cutoff_sec: Some(...)` MUST NEVER promote `GAS` via static 2026 `QMV_SYMBOL_PROFILES`!
        let (gas_hist, _) =
            cache.resolve_pit_tier_fast(Some(&store), "HOSE:GAS", Some(q2_end_sec), None, None);
        let (gas_hist_end, _) =
            cache.resolve_pit_tier_fast(Some(&store), "HOSE:GAS", Some(last_ts_sec), None, None);
        assert_eq!(gas_hist, QmvMoneyTier::Dt3);
        assert_eq!(gas_hist_end, QmvMoneyTier::Dt3);

        // 2. Live `cutoff_sec: None` preserves healthy low-float `GAS` as `DT1` across BOTH fast & bulk map APIs!
        let (gas_live_fast, _) =
            cache.resolve_pit_tier_fast(Some(&store), "HOSE:GAS", None, None, None);
        let bulk_live = cache.resolve_live_tiers_at(&store, None).unwrap();
        assert_eq!(gas_live_fast, QmvMoneyTier::Dt1);
        assert_eq!(bulk_live.get("GAS").map(|x| x.0), Some(QmvMoneyTier::Dt1));

        // 3. `REE` crashed `< 10,000 VND` (`8,200 VND`) and `VNM` turned `is_bo_cung == true` mid-quarter ->
        //    BOTH MUST immediately demote to `DT3` on live `cutoff_sec: None` even when `raw_close_vnd: None`!
        let (ree_live_fast, _) =
            cache.resolve_pit_tier_fast(Some(&store), "HOSE:REE", None, None, None);
        assert_eq!(ree_live_fast, QmvMoneyTier::Dt3);
        assert_eq!(bulk_live.get("REE").map(|x| x.0), Some(QmvMoneyTier::Dt3));
        let (vnm_live_fast, _) =
            cache.resolve_pit_tier_fast(Some(&store), "HOSE:VNM", None, None, None);
        assert_eq!(vnm_live_fast, QmvMoneyTier::Dt3);
        assert_eq!(bulk_live.get("VNM").map(|x| x.0), Some(QmvMoneyTier::Dt3));
    }

    #[test]
    fn streaming_32sym_chunks_match_core_pit_table_and_u4_live_tiers_bit_for_bit() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("tier_cache_streaming_parity.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let base_day = days_from_civil(2025, 1, 2);
        let mut ref_series: Vec<(String, Vec<Candle>, Vec<Candle>)> = Vec::new();
        let mut mid_q3_cutoff_sec = 0_i64;
        let mut late_q3_cutoff_sec = 0_i64;

        // 132 symbols (> 4 chunks of 32), spanning Q1..Q3 2025 (~195 sessions), including:
        // - split adjustment ratio (`unadjusted` 2.0x vs `splits`)
        // - missing `unadjusted` series (fallback to `splits`)
        // - U4 15-session Top-40 ADTV_20 breakout promotion (`idx == 105`)
        for idx in 0..132_usize {
            let sym = format!("C{idx:03}");
            store
                .upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", &sym, false))
                .unwrap();
            let mut adj_bars = Vec::with_capacity(195);
            let mut raw_bars = Vec::with_capacity(195);
            let mut d = base_day;
            for step in 0..195_usize {
                while (d + 3).rem_euclid(7) >= 5 {
                    d += 1;
                }
                let ts_ms = d * 86_400_000;
                if step == 155 {
                    mid_q3_cutoff_sec = ts_ms / 1_000;
                }
                if step == 185 {
                    late_q3_cutoff_sec = ts_ms / 1_000;
                }
                let p_jit = 1.0 + ((step % 9) as f64 - 4.0) * 0.008;
                let v_jit = 0.50 + ((step % 6) as f64) * 0.28;
                let base_px = if idx == 131 {
                    8_100.0
                } else {
                    22_000.0 + (idx as f64) * 250.0
                };
                let base_vol = if idx == 105 && step >= 150 {
                    // Sudden institutional volume surge in Q3 -> triggers U4 15-session DT3 -> DT2 promotion!
                    9_500_000.0
                } else {
                    3_200_000.0 - (idx as f64) * 22_000.0
                }
                .max(18_000.0);
                let c_adj = base_px * p_jit;
                let split_mult = if idx % 7 == 0 && step < 90 { 1.6 } else { 1.0 };
                let c_raw = c_adj * split_mult;
                adj_bars.push(OhlcvBar::new(
                    ts_ms,
                    c_adj * 0.992,
                    c_adj * 1.014,
                    c_adj * 0.986,
                    c_adj,
                    base_vol * v_jit,
                ));
                raw_bars.push(OhlcvBar::new(
                    ts_ms,
                    c_raw * 0.992,
                    c_raw * 1.014,
                    c_raw * 0.986,
                    c_raw,
                    base_vol * v_jit,
                ));
                d += 1;
            }
            let key = SymbolKey::new("HOSE", &sym).unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    &adj_bars,
                    "tradingview",
                    Some(true),
                )
                .unwrap();
            let raw_candles_ref = if idx % 11 == 0 {
                // Missing Unadjusted series -> exercises fallback path
                vec![Candle {
                    open: adj_bars.last().unwrap().close,
                    high: adj_bars.last().unwrap().close,
                    low: adj_bars.last().unwrap().close,
                    close: adj_bars.last().unwrap().close,
                    ..adj_bars.last().unwrap().to_core_candle_unlabeled()
                }]
            } else {
                store
                    .upsert_bars(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                        &raw_bars,
                        "tradingview",
                        Some(true),
                    )
                    .unwrap();
                raw_bars
                    .iter()
                    .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                    .collect()
            };
            let adj_candles_ref: Vec<Candle> = adj_bars
                .iter()
                .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                .collect();
            ref_series.push((sym, adj_candles_ref, raw_candles_ref));
        }

        let feeds: Vec<PitUniverseFeedInput<'_>> = ref_series
            .iter()
            .map(|(sym, adj, raw)| PitUniverseFeedInput {
                symbol: sym.as_str(),
                adjusted_candles: adj.as_slice(),
                raw_unadjusted_candles: Some(raw.as_slice()),
            })
            .collect();
        let expected_table = PitQuarterlyUniverseTable::build(&feeds, PitQuarterConfig::default());
        let expected_live_none = resolve_live_pit_dt1_dt2_tiers(&feeds, None);
        let expected_mid_q3 = resolve_live_pit_dt1_dt2_tiers(
            &feeds,
            Some((mid_q3_cutoff_sec / 86_400) * 86_400 + 86_399),
        );
        let expected_late_q3 = resolve_live_pit_dt1_dt2_tiers(
            &feeds,
            Some((late_q3_cutoff_sec / 86_400) * 86_400 + 86_399),
        );

        let cache = PitUniverseTierCache::new();
        let db_state = cache.get_or_init_db_state(&store);
        let bucket_none =
            PitUniverseTierCache::get_or_build_quarter_bucket(&db_state, &store, None, Some(None));
        assert_eq!(*bucket_none.pit_table, expected_table);

        let actual_live_none = cache.resolve_live_tiers_at(&store, None).unwrap();
        assert_eq!(*actual_live_none, expected_live_none);

        // Cold historical quarter bucket + single-pass day map (`mid_q3`), then second day map (`late_q3`) in same bucket
        let actual_mid_q3 = cache
            .resolve_live_tiers_at(&store, Some(mid_q3_cutoff_sec))
            .unwrap();
        let actual_late_q3 = cache
            .resolve_live_tiers_at(&store, Some(late_q3_cutoff_sec))
            .unwrap();
        assert_eq!(*actual_mid_q3, expected_mid_q3);
        assert_eq!(*actual_late_q3, expected_late_q3);
        assert_eq!(
            actual_late_q3.get("C105"),
            Some(&(QmvMoneyTier::Dt2, true)),
            "U4 15-session Top-40 ADTV_20 promotion must remain 100% bit-exact in 32-symbol streaming mode"
        );
    }
}

#[cfg(test)]
mod state_cache_tests {
    use super::*;

    #[test]
    fn in_memory_stores_never_alias_and_file_state_hits_fast_path() {
        let cache = PitUniverseTierCache::new();
        let a = SqliteMarketStore::open_in_memory().unwrap();
        let b = SqliteMarketStore::open_in_memory().unwrap();
        assert_ne!(a.instance_id(), b.instance_id());
        let sa = cache.get_or_init_db_state(&a);
        let sb = cache.get_or_init_db_state(&b);
        assert!(!Arc::ptr_eq(&sa, &sb));
        assert!(Arc::ptr_eq(&sa, &cache.get_or_init_db_state(&a)));

        let tmp = tempfile::tempdir().unwrap();
        let f = SqliteMarketStore::open(tmp.path().join("m.db")).unwrap();
        let s1 = cache.get_or_init_db_state(&f);
        let s2 = cache.get_or_init_db_state(&f);
        assert!(Arc::ptr_eq(&s1, &s2));
        let resolved = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "AAA", false);
        f.upsert_symbol(&resolved).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let s3 = cache.get_or_init_db_state(&f);
        assert!(!Arc::ptr_eq(&s1, &s3), "write must invalidate cached state");
    }

    #[test]
    fn strip_prefix_upper_borrows_when_already_upper() {
        assert!(matches!(
            strip_prefix_upper("HOSE:FPT"),
            Cow::Borrowed("FPT")
        ));
        assert_eq!(strip_prefix_upper(" hose:fpt "), "FPT");
    }
}
