//! Sub-millisecond (`< 0.05 ms`) Point-in-Time Universe Money-Tier (`DT1 / DT2 / DT3` + `U4`)
//! & Structural `ICB` Sector Taxonomy Cache (`Sumi v4.3 — Upg-5b`).
//!
//! Keyed by `(canonical_db_path, sqlite_family_mtime_ms)` and partitioned into bounded
//! 280-bar calendar-quarter windows so both Live endpoints (`None`) and historical `as_of` /
//! `Bar Replay` stepping (`Some(cutoff_sec)`) resolve authentic causal `PIT` tiers and `ICB`
//! sectors in microseconds (`~0.002 ms << 0.05 ms`) with `0%` future look-ahead and `0` static
//! 2026 survivorship leakage.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Instant, SystemTime};

use sumi_core::data::{civil_from_days, days_from_civil};
use sumi_core::model::Candle;
use sumi_core::scanner::{
    PitQuarterConfig, PitQuarterlyUniverseTable, PitUniverseFeedInput, QmvMoneyTier, QmvSector,
    QmvSectorGroup, detect_bo_cung_manipulation, lookup_qmv_profile, map_icb_to_qmv_sector,
    resolve_live_pit_dt1_dt2_tiers, resolve_vn_sector_and_group,
};

use crate::cafef_importer::{is_vn_covered_warrant_ticker, is_vn_etf_or_fund_ticker};
use crate::storage::{SqliteMarketStore, local_market_write_epoch};
use crate::types::{Adjustment, BarQueryMode, Interval, ResolvedSymbol, SeriesKey, SymbolKey};

const MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING: usize = 50;
const QUARTER_WINDOW_BARS: usize = 280;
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

struct CachedEquitySeries {
    symbol: String,
    candles: Vec<Candle>,
    raw_candles: Vec<Candle>,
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

impl PitUniverseTierCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            by_db: RwLock::new(HashMap::new()),
            by_mem: RwLock::new(HashMap::new()),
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

    fn load_quarter_equity_series(
        store: &SqliteMarketStore,
        q_key: Option<(i32, u8)>,
    ) -> Vec<CachedEquitySeries> {
        let qmode = match q_key {
            Some((yr, q)) => BarQueryMode::Forward {
                before_ms: Self::quarter_end_before_ms(yr, q),
            },
            None => BarQueryMode::Init,
        };
        let cutoff_ms_opt = match qmode {
            BarQueryMode::Forward { before_ms } => Some(before_ms.saturating_sub(1)),
            _ => None,
        };
        let unadj_close_map = store
            .load_vn_unadjusted_close_map(cutoff_ms_opt)
            .unwrap_or_default();

        let anchor_ms = store
            .d1_candles_watermark_as_of(cutoff_ms_opt)
            .ok()
            .and_then(|wm| wm.split(':').next().and_then(|s| s.parse::<i64>().ok()))
            .unwrap_or(0);
        let eff_anchor_ms = match (cutoff_ms_opt, (anchor_ms > 0).then_some(anchor_ms)) {
            (Some(c), Some(a)) => c.min(a),
            (Some(c), None) => c,
            (None, Some(a)) => a,
            (None, None) => 0,
        };
        let min_batch_ts_ms = if eff_anchor_ms > 0 {
            eff_anchor_ms.saturating_sub(560 * 86_400_000)
        } else {
            0
        };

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

        // Load & drop `splits_batch` BEFORE loading `unadj_batch` so both full-universe OHLCV maps
        // never overlap on the heap (`[P0-08]`).
        let mut splits_batch = store
            .load_vn_d1_recent_bars_batch(min_batch_ts_ms, cutoff_ms_opt)
            .unwrap_or_default();
        let mut staged_splits: Vec<(SymbolKey, String, String, Vec<Candle>)> =
            Vec::with_capacity(eligible_keys.len());
        for (key, ticker, symbol) in eligible_keys {
            let tk_key = key.ticker();
            let splits_bars = match splits_batch.remove(&tk_key) {
                Some(b) if b.len() >= QUARTER_WINDOW_BARS || min_batch_ts_ms == 0 => b,
                Some(b)
                    if store
                        .series_meta(&SeriesKey::new(&key, Interval::D1, Adjustment::Splits))
                        .ok()
                        .flatten()
                        .is_some_and(|m| m.earliest_ms >= min_batch_ts_ms) =>
                {
                    b
                }
                _ => match store.query_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    qmode,
                    QUARTER_WINDOW_BARS,
                ) {
                    Ok(p) => p.bars,
                    Err(_) => continue,
                },
            };
            let splits_slice = if splits_bars.len() > QUARTER_WINDOW_BARS {
                &splits_bars[splits_bars.len() - QUARTER_WINDOW_BARS..]
            } else {
                splits_bars.as_slice()
            };
            if splits_slice.len() < 20 {
                continue;
            }
            let candles: Vec<Candle> = splits_slice
                .iter()
                .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                .collect();
            staged_splits.push((key, ticker, symbol, candles));
        }
        drop(splits_batch);

        let mut unadj_batch = store
            .load_vn_d1_recent_bars_batch_for_adjustment(
                min_batch_ts_ms,
                cutoff_ms_opt,
                Adjustment::Unadjusted,
            )
            .unwrap_or_default();
        let mut series = Vec::with_capacity(staged_splits.len());
        for (key, ticker, symbol, candles) in staged_splits {
            let tk_key = key.ticker();
            let unadj_bars = match unadj_batch.remove(&tk_key) {
                Some(b) if b.len() >= QUARTER_WINDOW_BARS || min_batch_ts_ms == 0 => b,
                Some(b)
                    if store
                        .series_meta(&SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted))
                        .ok()
                        .flatten()
                        .is_some_and(|m| m.earliest_ms >= min_batch_ts_ms) =>
                {
                    b
                }
                _ => store
                    .query_bars(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                        qmode,
                        QUARTER_WINDOW_BARS,
                    )
                    .map(|p| p.bars)
                    .unwrap_or_default(),
            };
            let unadj_slice = if unadj_bars.len() > QUARTER_WINDOW_BARS {
                &unadj_bars[unadj_bars.len() - QUARTER_WINDOW_BARS..]
            } else {
                unadj_bars.as_slice()
            };
            let mut raw_candles: Vec<Candle> = unadj_slice
                .iter()
                .map(crate::types::OhlcvBar::to_core_candle_unlabeled)
                .collect();
            let sym_up = symbol.to_ascii_uppercase();
            if raw_candles.is_empty()
                && let (Some(&rpx), Some(last_c)) = (
                    unadj_close_map
                        .get(&ticker)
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
            series.push(CachedEquitySeries {
                symbol: sym_up,
                candles,
                raw_candles,
            });
        }
        drop(unadj_batch);
        drop(unadj_close_map);
        series
    }

    fn get_or_build_quarter_bucket(
        state: &DbMtimeState,
        store: &SqliteMarketStore,
        q_key: Option<(i32, u8)>,
    ) -> Arc<QuarterBucketEntry> {
        if let Ok(guard) = state.quarter_buckets.read()
            && let Some(hit) = guard.get(&q_key)
        {
            return Arc::clone(hit);
        }

        let series = Self::load_quarter_equity_series(store, q_key);
        let equity_count = series.len();
        let pit_table = if equity_count >= MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
            let feeds: Vec<PitUniverseFeedInput<'_>> = series
                .iter()
                .map(|item| PitUniverseFeedInput {
                    symbol: item.symbol.as_str(),
                    adjusted_candles: item.candles.as_slice(),
                    raw_unadjusted_candles: (!item.raw_candles.is_empty())
                        .then_some(item.raw_candles.as_slice()),
                })
                .collect();
            Arc::new(PitQuarterlyUniverseTable::build(
                &feeds,
                PitQuarterConfig::default(),
            ))
        } else {
            Arc::new(PitQuarterlyUniverseTable::default())
        };

        let mut initial_day_map = HashMap::new();
        if q_key.is_none() && equity_count >= MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
            let feeds: Vec<PitUniverseFeedInput<'_>> = series
                .iter()
                .map(|item| PitUniverseFeedInput {
                    symbol: item.symbol.as_str(),
                    adjusted_candles: item.candles.as_slice(),
                    raw_unadjusted_candles: (!item.raw_candles.is_empty())
                        .then_some(item.raw_candles.as_slice()),
                })
                .collect();
            let mut live_map = resolve_live_pit_dt1_dt2_tiers(&feeds, None);
            drop(feeds);
            // Enforce live mid-quarter `< 10,000 VND` / `bo_cung` demotion AND preserve curated
            // institutional `DT1/DT2` pillars (e.g. low-float `GAS`, `REE`) on `None` live queries
            // ONLY when both quarter-rebalance AND current live tail bars remain physically healthy.
            for item in &series {
                let live_raw_px = item
                    .raw_candles
                    .last()
                    .or_else(|| item.candles.last())
                    .map_or(0.0, |c| {
                        if c.close > 0.0 && c.close < 500.0 {
                            c.close * 1_000.0
                        } else {
                            c.close
                        }
                    });
                let tail20 = &item.candles[item.candles.len().saturating_sub(20)..];
                let live_avg_vol20 = if tail20.is_empty() {
                    0.0
                } else {
                    tail20.iter().map(|b| b.volume.max(0.0)).sum::<f64>() / (tail20.len() as f64)
                };
                let live_bo_cung = detect_bo_cung_manipulation(&item.candles).is_bo_cung;
                if (live_raw_px > 0.0 && live_raw_px < 10_000.0) || live_bo_cung {
                    live_map.insert(item.symbol.clone(), (QmvMoneyTier::Dt3, false));
                    continue;
                }
                if let Some(prof) = lookup_qmv_profile(&item.symbol)
                    && matches!(prof.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                    && live_raw_px >= 10_000.0
                    && live_avg_vol20 >= 15_000.0
                    && pit_table
                        .entry_at(&item.symbol, i64::MAX / 4)
                        .is_some_and(|e| {
                            !e.is_bo_cung && e.avg_vol_60 >= 15_000.0 && e.raw_close_vnd >= 10_000.0
                        })
                {
                    let (cur_t, cur_prom) = live_map
                        .get(&item.symbol)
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
                        item.symbol.clone(),
                        (next_t, cur_prom && next_t == QmvMoneyTier::Dt2),
                    );
                }
            }
            live_map.shrink_to_fit();
            initial_day_map.insert(None, Arc::new(live_map));
        }
        // Explicitly release all `1,500 × 280 × 2` intermediate Candle vectors BEFORE caching DTOs (`[P0-08]`)!
        drop(series);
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
        let bucket = Self::get_or_build_quarter_bucket(&db_state, store, q_key);
        if bucket.equity_count < MIN_UNIVERSE_EQUITIES_FOR_PIT_RANKING {
            return None;
        }

        if let Ok(guard) = bucket.live_tiers_by_day.read()
            && let Some(hit) = guard.get(&day_key)
        {
            return Some(Arc::clone(hit));
        }

        let cutoff_end_of_day = day_key.map(|d| d * 86_400 + 86_399);
        let series = Self::load_quarter_equity_series(store, q_key);
        let mut computed_map = {
            let feeds: Vec<PitUniverseFeedInput<'_>> = series
                .iter()
                .map(|item| PitUniverseFeedInput {
                    symbol: item.symbol.as_str(),
                    adjusted_candles: item.candles.as_slice(),
                    raw_unadjusted_candles: (!item.raw_candles.is_empty())
                        .then_some(item.raw_candles.as_slice()),
                })
                .collect();
            resolve_live_pit_dt1_dt2_tiers(&feeds, cutoff_end_of_day)
        };
        drop(series);
        computed_map.shrink_to_fit();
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
            let bucket = Self::get_or_build_quarter_bucket(&db_state, st, q_key);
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

    use super::*;
    use crate::types::OhlcvBar;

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
